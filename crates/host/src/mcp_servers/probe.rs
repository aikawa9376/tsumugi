//! Whether a kept server answers, found out when the user asks: the server
//! is started or reached as an agent would, initialized, asked for its tools
//! and ended. What comes back is what the server calls itself and how many
//! tools it lists; no value of its entries is in any text of the answer.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tsumugi_protocol::{McpProbeFailure, McpProbeStatus};

use super::{Key, ResolvedServer, ResolvedTransport, Unrunnable, run};
use crate::connectors::approval::Nobody;
use crate::connectors::proxy::{self, Failed, Link, Proxy};

/// The protocol version a probe says it speaks; a server answers the one it
/// does.
const PROTOCOL: &str = "2025-06-18";

/// The most pages of tools a probe reads.
const MOST_PAGES: usize = 5;

/// What a probe may spend.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Budget {
    /// How long all of it may take.
    pub within: Duration,
    /// The most any one reply may hold, in bytes.
    pub reply_limit: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            within: Duration::from_secs(10),
            reply_limit: 1024 * 1024,
        }
    }
}

/// Why a conversation with a server stopped.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// A remote server answered 401 or 403.
    Refused(u16),
    Unreachable(String),
    TimedOut,
    /// It answered something that is not an MCP server's answer.
    Protocol(String),
    /// The command could not be started or ended before it answered.
    Start(String),
    TooLarge,
}

/// The messages of a probe with one server, which a test replaces.
pub(crate) trait Conversation {
    /// Send `message`, a request of id `id`, and return the reply of that id.
    fn request(&mut self, message: &Value, id: u64, until: Instant) -> Result<Value, Trouble>;
    /// Send `message`, which wants no reply.
    fn notify(&mut self, message: &Value, until: Instant) -> Result<(), Trouble>;
}

/// What a server said of itself and how many tools it lists.
#[derive(Debug, PartialEq, Eq)]
struct Found {
    name: Option<String>,
    version: Option<String>,
    tools: u32,
}

fn limited(text: &str, most: usize) -> Option<String> {
    let text: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect();
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Initialize, ask for the tools and count them.
fn converse(talk: &mut dyn Conversation, until: Instant) -> Result<Found, Trouble> {
    let answer = |reply: &Value| -> Result<Value, Trouble> {
        if reply.get("error").is_some() {
            return Err(Trouble::Protocol(format!(
                "The server answered with the error {}",
                reply["error"]["code"]
            )));
        }
        reply
            .get("result")
            .cloned()
            .filter(Value::is_object)
            .ok_or_else(|| Trouble::Protocol("The server's answer has no result".into()))
    };
    let initialize = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": PROTOCOL,
            "capabilities": {},
            "clientInfo": {"name": "tsumugi-probe", "version": env!("CARGO_PKG_VERSION")},
        },
    });
    let hello = answer(&talk.request(&initialize, 1, until)?)?;
    let info = &hello["serverInfo"];
    let name = info["name"].as_str().and_then(|name| limited(name, 100));
    let version = info["version"]
        .as_str()
        .and_then(|version| limited(version, 50));
    talk.notify(
        &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        until,
    )?;
    let (mut tools, mut cursor) = (0u32, None::<String>);
    for page in 0..MOST_PAGES {
        let id = 2 + page as u64;
        let mut message = json!({"jsonrpc": "2.0", "id": id, "method": "tools/list"});
        if let Some(cursor) = &cursor {
            message["params"] = json!({"cursor": cursor});
        }
        let listed = answer(&talk.request(&message, id, until)?)?;
        let tools_here = listed["tools"]
            .as_array()
            .ok_or_else(|| Trouble::Protocol("The server lists no tools".into()))?;
        tools = tools.saturating_add(tools_here.len().min(100_000) as u32);
        cursor = listed["nextCursor"]
            .as_str()
            .filter(|cursor| !cursor.is_empty())
            .map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    Ok(Found {
        name,
        version,
        tools,
    })
}

/// A remote server, spoken to as the proxy speaks to one.
struct Http {
    url: String,
    headers: Vec<(String, String)>,
    link: Mutex<Link>,
    reply_limit: usize,
}

impl Http {
    fn send(&self, message: &Value, until: Instant) -> Result<Vec<Value>, Trouble> {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Trouble::TimedOut);
        }
        let headers = self.headers.clone();
        let mut proxy = Proxy::new(
            &self.url,
            Box::new(move || Ok(headers.clone())),
            "probe",
            &Nobody,
            Duration::ZERO,
            "",
        );
        proxy.seconds = left.as_secs().max(1) as u32;
        proxy.reply_limit = Some(self.reply_limit);
        match proxy::exchange(&proxy, &self.link, &message.to_string()) {
            Ok((_, messages)) => Ok(messages),
            Err(Failed::Refused(status)) => Err(Trouble::Refused(status)),
            Err(Failed::TimedOut) => Err(Trouble::TimedOut),
            Err(Failed::TooLarge) => Err(Trouble::TooLarge),
            Err(Failed::Ended) => Err(Trouble::Protocol("The server ended the session".into())),
            Err(Failed::Status(status, detail)) => Err(Trouble::Protocol(format!(
                "The server answered HTTP {status}{detail}"
            ))),
            Err(Failed::Other(text)) => Err(Trouble::Unreachable(text)),
        }
    }
}

impl Conversation for Http {
    fn request(&mut self, message: &Value, id: u64, until: Instant) -> Result<Value, Trouble> {
        self.send(message, until)?
            .into_iter()
            .find(|reply| reply["id"] == id)
            .ok_or_else(|| Trouble::Protocol("The server did not answer the request".into()))
    }

    fn notify(&mut self, message: &Value, until: Instant) -> Result<(), Trouble> {
        self.send(message, until).map(drop)
    }
}

/// A command, spoken to on its standard input and output.
struct Process {
    child: Child,
    input: Option<std::process::ChildStdin>,
    lines: Receiver<Result<String, ()>>,
    errors: Arc<Mutex<String>>,
}

impl Process {
    fn start(
        command: &str,
        args: &[String],
        env: &[(String, String)],
        reply_limit: usize,
    ) -> Result<Self, Trouble> {
        let mut command = run::command_for(command, args, env, std::env::vars_os());
        command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .current_dir(std::env::temp_dir());
        tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Other);
        let mut child = command
            .spawn()
            .map_err(|error| Trouble::Start(format!("It could not be started: {error}")))?;
        let input = child.stdin.take();
        let (send, lines) = channel();
        if let Some(stdout) = child.stdout.take() {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut total = 0usize;
                loop {
                    let mut line = String::new();
                    // A line without an end is read no further than the limit.
                    let read = (&mut reader)
                        .take((reply_limit + 1) as u64)
                        .read_line(&mut line);
                    match read {
                        Ok(0) | Err(_) => break,
                        Ok(read) => {
                            total += read;
                            if total > reply_limit {
                                let _ = send.send(Err(()));
                                break;
                            }
                            if send.send(Ok(line)).is_err() {
                                break;
                            }
                        }
                    }
                }
            });
        }
        let errors = Arc::new(Mutex::new(String::new()));
        if let Some(stderr) = child.stderr.take() {
            let kept = errors.clone();
            std::thread::spawn(move || {
                let mut text = String::new();
                let _ = stderr.take(4096).read_to_string(&mut text);
                *kept.lock().unwrap_or_else(|e| e.into_inner()) = text;
            });
        }
        Ok(Self {
            child,
            input,
            lines,
            errors,
        })
    }

    fn write(&mut self, message: &Value) -> Result<(), Trouble> {
        let sent = self.input.as_mut().is_some_and(|input| {
            writeln!(input, "{message}")
                .and_then(|()| input.flush())
                .is_ok()
        });
        if sent { Ok(()) } else { Err(self.ended()) }
    }

    /// What is said when the command is gone: how it ended and the last line
    /// it wrote of its own complaint.
    fn ended(&self) -> Trouble {
        // The error output is read as the command ends.
        std::thread::sleep(Duration::from_millis(50));
        let said = self
            .errors
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let last = said
            .lines()
            .rev()
            .find_map(|line| limited(line, 200))
            .map(|line| format!(": {line}"))
            .unwrap_or_default();
        Trouble::Start(format!("The command ended before it answered{last}"))
    }
}

impl Conversation for Process {
    fn request(&mut self, message: &Value, id: u64, until: Instant) -> Result<Value, Trouble> {
        self.write(message)?;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(Ok(line)) => {
                    // Anything else a server says on its own is let go.
                    if let Ok(reply) = serde_json::from_str::<Value>(line.trim())
                        && reply["id"] == id
                        && (reply.get("result").is_some() || reply.get("error").is_some())
                    {
                        return Ok(reply);
                    }
                }
                Ok(Err(())) => return Err(Trouble::TooLarge),
                Err(RecvTimeoutError::Timeout) => return Err(Trouble::TimedOut),
                Err(RecvTimeoutError::Disconnected) => return Err(self.ended()),
            }
        }
    }

    fn notify(&mut self, message: &Value, _: Instant) -> Result<(), Trouble> {
        self.write(message)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.input.take();
        run::kill(&mut self.child);
        let _ = self.child.wait();
    }
}

/// Replace every value of the server in `text`; one too short to be told
/// from the text around it is not looked for.
fn scrubbed(text: &str, values: &[&str]) -> String {
    let mut text = text.to_owned();
    for value in values.iter().filter(|value| value.chars().count() >= 3) {
        text = text.replace(value, "<hidden>");
    }
    text
}

/// Whether a header's name says it carries a sign-in.
fn carries_sign_in(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["auth", "token", "key", "secret", "bearer", "cookie"]
        .iter()
        .any(|word| name.contains(word))
}

fn failed(reason: McpProbeFailure, detail: impl Into<String>) -> McpProbeStatus {
    McpProbeStatus::Failed {
        reason,
        detail: detail.into(),
    }
}

fn unrunnable(why: &Unrunnable) -> McpProbeStatus {
    let reason = match why {
        Unrunnable::NotFound => McpProbeFailure::NotFound,
        Unrunnable::Disabled => McpProbeFailure::NotEnabled,
        Unrunnable::NotReviewed => McpProbeFailure::NotReviewed,
        Unrunnable::Invalid(_) => McpProbeFailure::Invalid,
        Unrunnable::MissingSecret(_) => McpProbeFailure::MissingSecret,
    };
    failed(reason, why.to_string())
}

/// How a conversation with `server` is begun.
pub(crate) type Begin<'a> =
    &'a dyn Fn(&ResolvedServer, Budget) -> Result<Box<dyn Conversation>, Trouble>;

/// The conversation of a real probe: HTTP to a remote server, a process for a
/// command.
pub(crate) fn begin(
    server: &ResolvedServer,
    budget: Budget,
) -> Result<Box<dyn Conversation>, Trouble> {
    Ok(match &server.transport {
        ResolvedTransport::Remote { url, headers } => Box::new(Http {
            url: url.clone(),
            headers: headers.clone(),
            link: Mutex::new(Link::default()),
            reply_limit: budget.reply_limit,
        }),
        ResolvedTransport::Stdio { command, args, env } => {
            Box::new(Process::start(command, args, env, budget.reply_limit)?)
        }
    })
}

/// Probe the kept server `key` names of the folder `dir`.
pub(crate) fn probe_in(
    dir: &std::path::Path,
    key: Key,
    environment: &dyn Fn(&str) -> Option<String>,
    start: Begin,
    budget: Budget,
) -> McpProbeStatus {
    let mut server = match super::resolved_in(dir, key, environment) {
        Ok(server) => server,
        Err(why) => return unrunnable(&why),
    };
    let until = Instant::now() + budget.within;
    let mut oauth = false;
    if let ResolvedTransport::Remote { url, headers } = &mut server.transport {
        let supply = crate::connectors::remote::headers(dir, &server.id, url, headers.clone());
        let Ok(current) = supply() else {
            return McpProbeStatus::NeedsAuth {
                status: 401,
                auth_header_set: false,
            };
        };
        oauth = *headers != current;
        *headers = current;
    }
    let values = server.transport.values();
    let told = |text: &str| {
        if oauth {
            "Remote server response withheld".to_string()
        } else {
            scrubbed(text, &values)
        }
    };
    let outcome = start(&server, budget).and_then(|mut talk| converse(&mut *talk, until));
    match outcome {
        Ok(found) => McpProbeStatus::Reachable {
            server_name: found.name.filter(|_| !oauth).map(|name| told(&name)),
            server_version: found
                .version
                .filter(|_| !oauth)
                .map(|version| told(&version)),
            tools: found.tools,
        },
        Err(Trouble::Refused(status)) => McpProbeStatus::NeedsAuth {
            status,
            auth_header_set: matches!(
                &server.transport,
                ResolvedTransport::Remote { headers, .. }
                    if headers.iter().any(|(name, _)| carries_sign_in(name))
            ),
        },
        Err(Trouble::Unreachable(text)) => failed(McpProbeFailure::Unreachable, told(&text)),
        Err(Trouble::TimedOut) => failed(
            McpProbeFailure::Timeout,
            format!("No answer in {} seconds", budget.within.as_secs()),
        ),
        Err(Trouble::Protocol(text)) => failed(McpProbeFailure::ProtocolError, told(&text)),
        Err(Trouble::Start(text)) => failed(McpProbeFailure::StartFailed, told(&text)),
        Err(Trouble::TooLarge) => failed(McpProbeFailure::TooLarge, "The answer is too large"),
    }
}

/// Probe the server of `id` this work host keeps.
pub(crate) fn probe(id: &str) -> McpProbeStatus {
    probe_in(
        &super::root(),
        Key::Id(id),
        &|name| std::env::var(name).ok(),
        &begin,
        Budget::default(),
    )
}

#[cfg(test)]
mod tests;
