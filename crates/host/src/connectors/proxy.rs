//! A local MCP server that stands between an agent and a remote one, for
//! every agent: it speaks MCP over its standard input and output, and sends
//! each message on to the remote server with the headers as they are at that
//! moment: a connector's access token, renewed when it is about to end, or the
//! headers of a server the user keeps.
//!
//! It carries what a client of one request and one reply needs of Streamable
//! HTTP: the session the server opens, the protocol version it agrees to, and
//! replies sent as one JSON message or as a stream of them. It listens for
//! nothing the server says unasked.
//!
//! A tool call declares that the proxy can answer a form, so a service that
//! needs the user's approval asks for it; the proxy asks the user, sends the
//! call again with the answer and gives the agent one result for its call.
use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::approval::{self, Answer, Approver, Cancel, Needed};

/// How long a request may take, a tool's work included, in seconds.
const MAX_SECONDS: u32 = 300;

/// How many times a service may ask for approval in one call before the call
/// is given up.
const MOST_ASKS: usize = 3;

/// The ids of the calls sent again after an approval, which no agent's own
/// ids can be mistaken for.
static RETRIES: AtomicU64 = AtomicU64::new(1);

/// The headers to send with a request, as they are at that moment.
pub(crate) type Headers<'a> = Box<dyn Fn() -> Result<Vec<(String, String)>, String> + Sync + 'a>;

/// What a proxy needs besides the messages.
pub(crate) struct Proxy<'a> {
    pub url: &'a str,
    /// The headers to send now, such as the access token that is current.
    pub headers: Headers<'a>,
    /// What an approval's question says it is for, such as the service.
    pub source: &'a str,
    pub approver: &'a dyn Approver,
    /// How long an approval waits for the user at most.
    pub patience: Duration,
    /// What the agent is told when the service refuses the headers.
    pub refused: &'a str,
    /// How long one request may take, in seconds.
    pub seconds: u32,
    /// The most a reply may hold; none is no limit.
    pub reply_limit: Option<usize>,
}

impl<'a> Proxy<'a> {
    /// A proxy of the usual limits.
    pub(crate) fn new(
        url: &'a str,
        headers: Headers<'a>,
        source: &'a str,
        approver: &'a dyn Approver,
        patience: Duration,
        refused: &'a str,
    ) -> Self {
        Self {
            url,
            headers,
            source,
            approver,
            patience,
            refused,
            seconds: MAX_SECONDS,
            reply_limit: None,
        }
    }
}

/// Why a request got no reply to read.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failed {
    /// The service answered 401 or 403.
    Refused(u16),
    /// The service no longer knows the session.
    Ended,
    Status(u16, String),
    TimedOut,
    TooLarge,
    /// The request could not be made, or the answer was not understood.
    Other(String),
}

impl Failed {
    fn text(&self, refused: &str) -> String {
        match self {
            Self::Refused(_) => refused.to_owned(),
            Self::Ended => "The service ended this session: restart the agent".into(),
            Self::Status(status, detail) => format!("The service answered HTTP {status}{detail}"),
            Self::TimedOut => "The service did not answer in time".into(),
            Self::TooLarge => "The service's answer is too large".into(),
            Self::Other(text) => text.clone(),
        }
    }
}

impl From<String> for Failed {
    fn from(text: String) -> Self {
        Self::Other(text)
    }
}

impl From<&str> for Failed {
    fn from(text: &str) -> Self {
        Self::Other(text.to_owned())
    }
}

/// A call in flight, which the agent may cancel and whose approval is
/// withdrawn when the agent goes.
#[derive(Default)]
struct Call {
    withdrawn: Cancel,
    /// The agent cancelled it: no reply is wanted.
    abandoned: AtomicBool,
}

/// What the server has set up with this client so far.
#[derive(Default)]
pub(crate) struct Link {
    session: Option<String>,
    version: Option<String>,
    agreed_only: bool,
}

/// What the server answered to one message.
struct Reply {
    status: u16,
    session: Option<String>,
    streamed: bool,
    body: String,
}

/// Carry the messages read from `input`, one JSON message to a line, to the
/// server of `proxy`, and write what it answers to `output`, a line to a
/// message. Returns when `input` ends and every message has been answered; an
/// approval still waiting for the user when `input` ends is withdrawn.
pub(crate) fn pump(proxy: &Proxy, input: impl BufRead, output: impl Write + Send) {
    let output = Mutex::new(output);
    let link = Mutex::new(Link::default());
    let calls = Mutex::new(HashMap::<String, Arc<Call>>::new());
    let (output, link, calls) = (&output, &link, &calls);
    std::thread::scope(|scope| {
        for line in input.lines().map_while(Result::ok) {
            if line.trim().is_empty() {
                continue;
            }
            let message = serde_json::from_str::<Value>(&line).ok();
            if let Some(message) = &message
                && message["method"] == "notifications/cancelled"
            {
                let calls = calls.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(call) = calls.get(&message["params"]["requestId"].to_string()) {
                    call.abandoned.store(true, Ordering::SeqCst);
                    call.withdrawn.cancel();
                }
                continue;
            }
            let call = Arc::new(Call::default());
            let key = message
                .as_ref()
                .and_then(|message| message.get("id"))
                .filter(|id| !id.is_null())
                .map(Value::to_string);
            if let Some(key) = &key {
                // Known before the next line is read, so a cancellation that
                // follows at once finds it.
                let mut calls = calls.lock().unwrap_or_else(|e| e.into_inner());
                calls.insert(key.clone(), call.clone());
            }
            // Messages go on together, so a tool that takes long does not
            // hold back the cancellation of another.
            scope.spawn(move || {
                let lines = relay(proxy, link, &line, &call.withdrawn);
                if let Some(key) = &key {
                    calls.lock().unwrap_or_else(|e| e.into_inner()).remove(key);
                }
                if call.abandoned.load(Ordering::SeqCst) {
                    return;
                }
                let mut out = output.lock().unwrap_or_else(|e| e.into_inner());
                for line in lines {
                    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                        break;
                    }
                }
            });
        }
        // The agent is gone: nobody is left to answer what waits on the user.
        for call in calls.lock().unwrap_or_else(|e| e.into_inner()).values() {
            call.withdrawn.cancel();
        }
    });
}

/// The lines to write for one message of the client. A message that wants
/// an answer gets one even when the server cannot give it, an error saying
/// why; one that does not is let go. `withdrawn` is set when the user is no
/// longer to be asked.
fn relay(proxy: &Proxy, link: &Mutex<Link>, line: &str, withdrawn: &Cancel) -> Vec<String> {
    let Ok(mut message) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    let id = message.get("id").filter(|id| !id.is_null()).cloned();
    let fail = |why: Failed| {
        id.iter()
            .map(|id| error_reply(id, &why.text(proxy.refused)))
            .collect()
    };
    let calls = message["method"] == "tools/call";
    let sent = if calls {
        approval::declare(&mut message);
        message.to_string()
    } else {
        line.to_owned()
    };
    let (initialize, mut messages) = match exchange(proxy, link, &sent) {
        Ok(found) => found,
        Err(why) => return fail(why),
    };
    if initialize
        && let Some(version) = messages
            .iter()
            .find_map(|m| m["result"]["protocolVersion"].as_str().map(str::to_owned))
    {
        link.lock().unwrap_or_else(|e| e.into_inner()).version = Some(version);
    }
    if calls && let Some(id) = &id {
        messages = approved(proxy, link, &message, id, messages, withdrawn);
    }
    messages.iter().map(Value::to_string).collect()
}

/// Send `body` to the server and read its answer as messages, with whether
/// it was an `initialize`.
pub(crate) fn exchange(
    proxy: &Proxy,
    link: &Mutex<Link>,
    body: &str,
) -> Result<(bool, Vec<Value>), Failed> {
    let headers = (proxy.headers)()?;
    let (session, version, agreed_only) = {
        let link = link.lock().unwrap_or_else(|e| e.into_inner());
        (link.session.clone(), link.version.clone(), link.agreed_only)
    };
    let send = |body: &str| {
        post(
            proxy,
            &headers,
            session.as_deref(),
            version.as_deref(),
            body,
        )
    };
    let fallback = || version.as_ref().and_then(|_| without_own_version(body));
    let reply = if agreed_only {
        send(fallback().as_deref().unwrap_or(body))?
    } else {
        let reply = send(body)?;
        // Only an explicit version rejection tells us the tool did not run.
        if reply.status == 400
            && serde_json::from_str::<Value>(&reply.body)
                .is_ok_and(|answer| answer["error"]["code"] == -32022)
            && let Some(plain) = fallback()
        {
            link.lock().unwrap_or_else(|e| e.into_inner()).agreed_only = true;
            send(&plain)?
        } else {
            reply
        }
    };
    if let Some(session) = reply.session.clone() {
        link.lock().unwrap_or_else(|e| e.into_inner()).session = Some(session);
    }
    if !(200..300).contains(&reply.status) {
        return Err(match reply.status {
            status @ (401 | 403) => Failed::Refused(status),
            404 if session.is_some() => Failed::Ended,
            status => {
                let detail = error_detail(&reply.body, &headers, session.as_deref());
                Failed::Status(status, detail)
            }
        });
    }
    let initialize = serde_json::from_str::<Value>(body).is_ok_and(|m| m["method"] == "initialize");
    Ok((initialize, messages_of(&reply)))
}

fn error_detail(body: &str, headers: &[(String, String)], session: Option<&str>) -> String {
    let json = serde_json::from_str::<Value>(body).unwrap_or_default();
    let message = [
        &json["error"]["message"],
        &json["error_description"],
        &json["message"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .map(str::trim)
    .find(|text| !text.is_empty());
    let text = message.unwrap_or_else(|| body.trim());
    // A server can echo a credential without its authorization scheme.
    let echoed = |value: &str| !value.is_empty() && text.contains(value);
    if text.is_empty()
        || session.is_some_and(echoed)
        || headers.iter().any(|(_, value)| {
            echoed(value)
                || value
                    .split_once(' ')
                    .is_some_and(|(_, token)| echoed(token.trim()))
        })
    {
        return String::new();
    }
    let limit = if message.is_some() { text.len() } else { 256 };
    format!(": {}", &text[..text.floor_char_boundary(limit)])
}

/// What the agent is given for its call `call` of id `id`, whose first
/// answer was `messages`: the service's answer, unless it asked for the
/// user's approval, in which case the user is asked, the call is sent again
/// with the answer and its result is given under `id`, the approval itself
/// never.
fn approved(
    proxy: &Proxy,
    link: &Mutex<Link>,
    call: &Value,
    id: &Value,
    mut messages: Vec<Value>,
    withdrawn: &Cancel,
) -> Vec<Value> {
    let mut sent = id.clone();
    for asks in 0..=MOST_ASKS {
        let Some(at) = messages
            .iter()
            .position(|m| m["id"] == sent && approval::needed(&m["result"]).is_some())
        else {
            break;
        };
        let required = messages.remove(at);
        if asks == MOST_ASKS {
            messages.push(approval::cancelled(
                id,
                "The service kept asking for approval.",
            ));
            return messages;
        }
        let responses = match approval::needed(&required["result"]) {
            Some(Needed::Form(form)) => {
                let question = form.question(proxy.source);
                match proxy.approver.ask(&question, proxy.patience, withdrawn) {
                    Answer::Picked(at) => form
                        .accept(at)
                        .unwrap_or_else(|| approval::decline(std::slice::from_ref(&form.key))),
                    // The agent or the call went: no reply is wanted.
                    Answer::Withdrawn => return messages,
                    Answer::TimedOut => {
                        messages.push(approval::cancelled(id, "No answer was given in time."));
                        return messages;
                    }
                    Answer::Unavailable(_) => approval::decline(std::slice::from_ref(&form.key)),
                }
            }
            Some(Needed::Other(keys)) => approval::decline(&keys),
            None => break,
        };
        sent = json!(format!(
            "tsumugi-approval-{}",
            RETRIES.fetch_add(1, Ordering::Relaxed)
        ));
        let again = approval::retry(
            call,
            sent.clone(),
            required["result"].get("requestState"),
            responses,
        );
        match exchange(proxy, link, &again.to_string()) {
            Ok((_, found)) => messages.extend(found),
            Err(why) => {
                messages.push(error_reply_value(id, &why.text(proxy.refused)));
                return messages;
            }
        }
    }
    for message in &mut messages {
        if message["id"] == sent {
            message["id"] = id.clone();
        }
    }
    messages
}

/// A server that has no tools, for a session that a proxy declared for every
/// session of its agent is not to serve: it answers what an agent asks of a
/// server while it starts, and lists nothing.
pub(crate) fn inert(input: impl BufRead, mut output: impl Write) {
    for line in input.lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = message.get("id").filter(|id| !id.is_null()) else {
            continue;
        };
        let result = match message["method"].as_str() {
            Some("initialize") => json!({
                "protocolVersion": message["params"]["protocolVersion"]
                    .as_str()
                    .unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "tsumugi-connector", "version": env!("CARGO_PKG_VERSION")},
            }),
            Some("tools/list") => json!({"tools": []}),
            Some("resources/list") => json!({"resources": []}),
            Some("prompts/list") => json!({"prompts": []}),
            Some("ping") => json!({}),
            _ => {
                let reply = json!({"jsonrpc": "2.0", "id": id,
                    "error": {"code": -32601, "message": "Method not found"}});
                if writeln!(output, "{reply}")
                    .and_then(|()| output.flush())
                    .is_err()
                {
                    return;
                }
                continue;
            }
        };
        let reply = json!({"jsonrpc": "2.0", "id": id, "result": result});
        if writeln!(output, "{reply}")
            .and_then(|()| output.flush())
            .is_err()
        {
            return;
        }
    }
}

fn error_reply(id: &Value, why: &str) -> String {
    error_reply_value(id, why).to_string()
}

fn error_reply_value(id: &Value, why: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": why}})
}

/// The JSON messages a reply carries.
fn messages_of(reply: &Reply) -> Vec<Value> {
    if !reply.streamed {
        return serde_json::from_str(&reply.body).into_iter().collect();
    }
    let (mut messages, mut data) = (Vec::new(), Vec::<&str>::new());
    let mut flush = |data: &mut Vec<&str>| {
        if let Ok(message) = serde_json::from_str(&data.join("\n")) {
            messages.push(message);
        }
        data.clear();
    };
    for line in reply.body.lines() {
        if let Some(value) = line.strip_prefix("data:") {
            data.push(value.strip_prefix(' ').unwrap_or(value));
        } else if line.is_empty() && !data.is_empty() {
            flush(&mut data);
        }
    }
    if !data.is_empty() {
        flush(&mut data);
    }
    messages
}

/// A value of curl's configuration file, which it reads from standard input
/// so that the token is in no command line.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

const PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";

fn without_own_version(body: &str) -> Option<String> {
    let mut message: Value = serde_json::from_str(body).ok()?;
    let meta = message.pointer_mut("/params/_meta")?.as_object_mut()?;
    meta.remove(PROTOCOL_VERSION)?.as_str()?;
    Some(message.to_string())
}

/// The headers that say which protocol version `body` is sent under and, for
/// a message that names its own version in `_meta` (as a call that answers
/// forms does), which method and tool it is: a server of that version refuses
/// a call whose headers do not repeat them. Other messages go under the
/// version the server agreed to, `agreed`.
fn routing(body: &str, agreed: Option<&str>) -> Vec<String> {
    let message: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let own = message["params"]["_meta"][PROTOCOL_VERSION].as_str();
    let mut headers: Vec<String> = own
        .or(agreed)
        .map(|version| format!("MCP-Protocol-Version: {version}"))
        .into_iter()
        .collect();
    if own.is_some() {
        if let Some(method) = message["method"].as_str() {
            headers.push(format!("Mcp-Method: {method}"));
        }
        if let Some(name) = message["params"]["name"].as_str() {
            headers.push(format!("Mcp-Name: {name}"));
        }
    }
    headers
}

/// Whether `url` may be sent headers: over https, or over http to this
/// machine.
fn reachable(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return url.starts_with("https://");
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = match authority.strip_prefix('[') {
        Some(inner) => inner.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    };
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

/// Send `body` to the server of `proxy` with `curl`, and answer with what
/// came back.
fn post(
    proxy: &Proxy,
    headers: &[(String, String)],
    session: Option<&str>,
    version: Option<&str>,
    body: &str,
) -> Result<Reply, Failed> {
    let url = proxy.url;
    if !reachable(url) {
        return Err("A service is reached only over https".into());
    }
    if body.contains(['\n', '\r']) {
        return Err("A message is one line".into());
    }
    let mut config = format!(
        "silent\nshow-error\ninclude\nmax-time = {}\nrequest = \"POST\"\nurl = {}\n\
         header = \"Content-Type: application/json\"\nheader = \"Accept: application/json, text/event-stream\"\n",
        proxy.seconds,
        quoted(url),
    );
    for (name, value) in headers {
        if name.contains(['\n', '\r', '\0', ':']) || value.contains(['\n', '\r', '\0']) {
            return Err("A header holds a line break or a NUL".into());
        }
        config.push_str(&format!(
            "header = {}\n",
            quoted(&format!("{name}: {value}"))
        ));
    }
    if let Some(session) = session {
        config.push_str(&format!(
            "header = {}\n",
            quoted(&format!("Mcp-Session-Id: {session}"))
        ));
    }
    for header in routing(body, version) {
        config.push_str(&format!("header = {}\n", quoted(&header)));
    }
    config.push_str(&format!("data-binary = {}\n", quoted(body)));
    let mut child = Command::new("curl")
        .args(["-q", "--globoff", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Cannot run curl, which a service needs: {e}"))?;
    child
        .stdin
        .take()
        .ok_or("curl has no input")?
        .write_all(config.as_bytes())
        .map_err(|e| e.to_string())?;
    let stderr = child.stderr.take();
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(stderr) = stderr {
            let _ = stderr.take(4096).read_to_string(&mut text);
        }
        text
    });
    let stdout = child.stdout.take().ok_or("curl has no output")?;
    let reply = parsed(std::io::BufReader::new(stdout), proxy.reply_limit);
    let capped = reply
        .as_ref()
        .is_ok_and(|reply| !(200..300).contains(&reply.status) && reply.body.len() >= ERROR_LIMIT);
    if capped || matches!(reply, Err(Failed::TooLarge)) {
        let _ = child.kill();
        let _ = child.wait();
        let _ = errors.join();
        return reply;
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let errors = errors.join().unwrap_or_default();
    if !status.success() {
        // curl's exit code for an operation that took too long.
        if status.code() == Some(28) {
            return Err(Failed::TimedOut);
        }
        return Err(format!("curl failed: {}", errors.trim()).into());
    }
    reply
}

const ERROR_LIMIT: usize = 2048;

/// Read the final head before choosing how much of curl's output to keep.
fn parsed(input: impl BufRead, limit: Option<usize>) -> Result<Reply, Failed> {
    let mut input = input.take(limit.map_or(u64::MAX, |n| n.saturating_add(1) as u64));
    loop {
        let mut head = Vec::new();
        loop {
            let n = input
                .read_until(b'\n', &mut head)
                .map_err(|e| e.to_string())?;
            if input.limit() == 0 {
                return Err(Failed::TooLarge);
            }
            if n == 0 {
                return Err("The service's answer was not understood".into());
            }
            if head.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let head = String::from_utf8_lossy(&head);
        let status = head
            .lines()
            .next()
            .and_then(|status| status.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .ok_or("The service's answer was not understood")?;
        if status / 100 == 1 {
            continue;
        }
        let header = |name: &str| {
            head.lines().skip(1).find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.trim()
                    .eq_ignore_ascii_case(name)
                    .then(|| value.trim().to_owned())
            })
        };
        let mut body = Vec::new();
        let cap = if (200..300).contains(&status) {
            u64::MAX
        } else {
            ERROR_LIMIT as u64
        };
        input
            .by_ref()
            .take(cap)
            .read_to_end(&mut body)
            .map_err(|e| e.to_string())?;
        if input.limit() == 0 {
            return Err(Failed::TooLarge);
        }
        return Ok(Reply {
            status,
            session: header("mcp-session-id"),
            streamed: header("content-type").is_some_and(|kind| kind.contains("text/event-stream")),
            body: String::from_utf8_lossy(&body).into_owned(),
        });
    }
}

/// A server on this machine to talk to, for the tests of whatever uses the
/// proxy.
#[cfg(test)]
pub(crate) mod fake {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use serde_json::Value;

    /// What a request of the proxy looked like to the server.
    pub(crate) struct Seen {
        pub(crate) head: String,
        pub(crate) body: String,
    }

    pub(crate) fn http(status: &str, headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    /// `reply` with the id of the request it answers in place of `"__ID__"`,
    /// as a server answers a call it cannot know the id of beforehand.
    pub(crate) fn echoing(reply: &str, id: &str) -> String {
        let Some((head, body)) = reply.split_once("\r\n\r\n") else {
            return reply.to_owned();
        };
        if !body.contains("\"__ID__\"") {
            return reply.to_owned();
        }
        let body = body.replace("\"__ID__\"", id);
        let head: Vec<String> = head
            .lines()
            .map(|line| match line.starts_with("Content-Length:") {
                true => format!("Content-Length: {}", body.len()),
                false => line.to_owned(),
            })
            .collect();
        format!("{}\r\n\r\n{body}", head.join("\r\n"))
    }

    /// A server that answers each request with the next of `replies`, one
    /// connection each.
    pub(crate) fn server(replies: Vec<String>) -> (String, Arc<Mutex<Vec<Seen>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = seen.clone();
        std::thread::spawn(move || {
            for reply in replies {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    head.push_str(&line);
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let body = String::from_utf8(body).unwrap();
                let id = serde_json::from_str::<Value>(&body)
                    .map(|message| message["id"].to_string())
                    .unwrap_or_default();
                let reply = echoing(&reply, &id);
                kept.lock().unwrap().push(Seen { head, body });
                let mut stream = stream;
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        (url, seen)
    }
}

#[cfg(test)]
mod tests {
    use super::super::approval::Nobody;

    #[test]
    fn a_call_under_its_own_version_names_that_version_its_method_and_its_tool_in_headers() {
        let call = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"trash_file","arguments":{},"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}}}"#;
        assert_eq!(
            super::routing(call, Some("2025-06-18")),
            [
                "MCP-Protocol-Version: 2026-07-28",
                "Mcp-Method: tools/call",
                "Mcp-Name: trash_file"
            ]
        );
        let plain = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;
        assert_eq!(
            super::routing(plain, Some("2025-06-18")),
            ["MCP-Protocol-Version: 2025-06-18"]
        );
        assert!(super::routing(plain, None).is_empty());
    }
    use super::fake::*;
    use super::*;
    use std::io::BufReader;
    use std::sync::atomic::AtomicUsize;
    use tsumugi_protocol::ChoiceQuestion;

    fn proxy<'a>(
        url: &'a str,
        token: &'a (dyn Fn() -> Result<String, String> + Sync),
        approver: &'a dyn Approver,
    ) -> Proxy<'a> {
        Proxy::new(
            url,
            Box::new(move || {
                token().map(|token| vec![("Authorization".into(), format!("Bearer {token}"))])
            }),
            "Google Workspace (google_drive)",
            approver,
            Duration::from_secs(5),
            crate::connectors::REFUSED,
        )
    }

    /// The lines `pump` writes for `lines`, which it is given one at a time
    /// so that each is answered before the next is sent.
    fn pumped(
        url: &str,
        token: &(dyn Fn() -> Result<String, String> + Sync),
        lines: &[&str],
    ) -> Vec<String> {
        let mut written = Vec::new();
        for line in lines {
            let mut out = Vec::new();
            let proxy = proxy(url, token, &Nobody);
            pump(&proxy, format!("{line}\n").as_bytes(), &mut out);
            written.extend(String::from_utf8(out).unwrap().lines().map(str::to_owned));
        }
        written
    }

    #[test]
    fn a_message_goes_to_the_server_with_the_token_of_that_moment_and_its_reply_comes_back() {
        let reply = r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18"}}"#;
        let (url, seen) = server(vec![
            http(
                "200 OK",
                "Content-Type: application/json\r\nMcp-Session-Id: s-1\r\n",
                reply,
            ),
            http("200 OK", "Content-Type: application/json\r\n", reply),
        ]);
        let counted = AtomicUsize::new(0);
        let token = || Ok(format!("t{}", counted.fetch_add(1, Ordering::SeqCst)));
        let input = r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#;
        let out = pumped(&url, &token, &[input, input]);
        let said = |line: &String| serde_json::from_str::<Value>(line).unwrap();
        let expected = said(&reply.into());
        assert_eq!(
            out.iter().map(said).collect::<Vec<_>>(),
            [expected.clone(), expected]
        );
        let seen = seen.lock().unwrap();
        // Each message is sent with the token as it is when it is sent.
        assert!(
            seen[0].head.contains("Authorization: Bearer t0"),
            "{}",
            seen[0].head
        );
        assert!(
            seen[1].head.contains("Authorization: Bearer t1"),
            "{}",
            seen[1].head
        );
        assert!(seen[0].head.contains("application/json, text/event-stream"));
        assert!(!seen[0].head.to_lowercase().contains("mcp-session-id"));
        assert_eq!(seen[0].body, input);
    }

    #[test]
    fn the_session_and_protocol_version_the_server_chose_go_with_the_messages_after() {
        let first = r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18"}}"#;
        let (url, seen) = server(vec![
            http(
                "200 OK",
                "Content-Type: application/json\r\nMcp-Session-Id: s-1\r\n",
                first,
            ),
            http("202 Accepted", "", ""),
            http(
                "200 OK",
                "Content-Type: application/json\r\n",
                r#"{"jsonrpc":"2.0","id":2,"result":{}}"#,
            ),
        ]);
        let token = || Ok("t".to_owned());
        let link = Mutex::new(Link::default());
        for line in [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        ] {
            relay(
                &proxy(&url, &token, &Nobody),
                &link,
                line,
                &Cancel::default(),
            );
        }
        let seen = seen.lock().unwrap();
        for later in &seen[1..] {
            assert!(later.head.contains("Mcp-Session-Id: s-1"), "{}", later.head);
            assert!(
                later.head.contains("MCP-Protocol-Version: 2025-06-18"),
                "{}",
                later.head
            );
        }
    }

    #[test]
    fn a_rejected_own_version_is_retried_and_remembered_on_this_link() {
        let (url, seen) = server(vec![
            json_reply(r#"{"id":1,"result":{"protocolVersion":"2025-06-18"}}"#),
            http(
                "400 Bad Request",
                "",
                r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32022,"message":"Unsupported protocol version"}}"#,
            ),
            json_reply(r#"{"id":2,"result":{}}"#),
            json_reply(r#"{"id":3,"result":{}}"#),
        ]);
        let proxy = proxy(&url, &|| Ok("secret".into()), &Nobody);
        let link = Mutex::new(Link::default());
        let cancel = Cancel::default();
        relay(&proxy, &link, r#"{"id":1,"method":"initialize"}"#, &cancel);
        for id in [2, 3] {
            let call = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"search","_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","keep":true}}});
            let out = relay(&proxy, &link, &call.to_string(), &cancel);
            assert_eq!(
                serde_json::from_str::<Value>(&out[0]).unwrap(),
                json!({"id":id,"result":{}})
            );
        }
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 4);
        assert!(seen[1].head.contains("MCP-Protocol-Version: 2026-07-28"));
        for request in &seen[2..] {
            assert!(request.head.contains("MCP-Protocol-Version: 2025-06-18"));
            assert!(!request.head.contains("Mcp-Method:"));
            assert!(!request.head.contains("Mcp-Name:"));
            let body: Value = serde_json::from_str(&request.body).unwrap();
            let meta = &body["params"]["_meta"];
            assert_eq!(meta["keep"], true);
            assert!(
                meta.get("io.modelcontextprotocol/protocolVersion")
                    .is_none()
            );
        }
    }

    #[test]
    fn a_tool_is_retried_only_once_and_only_for_an_unsupported_version() {
        let call = r#"{"id":2,"method":"tools/call","params":{"name":"search","_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}}}"#;
        for (code, count) in [(-32600, 1), (-32022, 2)] {
            let error = http(
                "400 Bad Request",
                "",
                &json!({"error":{"code":code,"message":"Rejected"}}).to_string(),
            );
            let (url, seen) = server(vec![error; count]);
            let proxy = proxy(&url, &|| Ok("secret".into()), &Nobody);
            let link = Mutex::new(Link {
                version: Some("2025-06-18".into()),
                ..Link::default()
            });
            let out = relay(&proxy, &link, call, &Cancel::default());
            assert!(out[0].contains("HTTP 400: Rejected"));
            assert_eq!(seen.lock().unwrap().len(), count);
        }
    }

    #[test]
    fn a_notification_is_let_go_without_an_answer() {
        let (url, _) = server(vec![http("202 Accepted", "", "")]);
        let out = pumped(
            &url,
            &|| Ok("t".into()),
            &[r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#],
        );
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn a_reply_streamed_as_events_is_written_one_message_to_a_line() {
        let stream = "event: message\r\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\r\n\r\ndata: {\"jsonrpc\":\"2.0\",\r\ndata: \"id\":7,\"result\":{}}\r\n\r\n";
        let (url, _) = server(vec![http(
            "200 OK",
            "Content-Type: text/event-stream\r\n",
            stream,
        )]);
        let out = pumped(
            &url,
            &|| Ok("t".into()),
            &[r#"{"jsonrpc":"2.0","id":7,"method":"tools/call"}"#],
        );
        let messages: Vec<Value> = out
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            messages,
            [
                serde_json::json!({"jsonrpc": "2.0", "method": "notifications/progress"}),
                serde_json::json!({"jsonrpc": "2.0", "id": 7, "result": {}}),
            ]
        );
    }

    #[test]
    fn http_errors_explain_the_failure_without_echoing_credentials() {
        for (body, suffix) in [
            (
                r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Enable the app at https://example.org/app"}} "#,
                ": Enable the app at https://example.org/app",
            ),
            (
                r#"{"error_description":"Invalid scope"}"#,
                ": Invalid scope",
            ),
            (r#"{"message":"Try later"}"#, ": Try later"),
            ("  Offline  ", ": Offline"),
            (" ", ""),
            ("Rejected secret-token", ""),
            (&"x".repeat(10000), &format!(": {}", "x".repeat(256))),
        ] {
            let (url, _) = server(vec![http("400 Bad Request", "", body)]);
            let out = pumped(
                &url,
                &|| Ok("secret-token".into()),
                &[r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#],
            );
            let error: Value = serde_json::from_str(&out[0]).unwrap();
            assert_eq!(
                error["error"]["message"],
                format!("The service answered HTTP 400{suffix}")
            );
        }
    }

    #[test]
    fn a_request_the_server_refuses_or_cannot_be_asked_is_answered_with_an_error_and_never_the_token()
     {
        let (url, _) = server(vec![http("401 Unauthorized", "", "no")]);
        let out = pumped(
            &url,
            &|| Ok("secret-token".into()),
            &[r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#],
        );
        let error: Value = serde_json::from_str(&out[0]).unwrap();
        assert_eq!(error["id"], 3);
        assert!(
            error["error"]["message"]
                .as_str()
                .unwrap()
                .contains("connector login")
        );
        assert!(!out[0].contains("secret-token"));
        let out = pumped(
            &url,
            &|| Err("Slack is not signed in".into()),
            &[
                r#"{"jsonrpc":"2.0","id":"a","method":"tools/list"}"#,
                r#"{"jsonrpc":"2.0","method":"notifications/cancelled"}"#,
            ],
        );
        assert_eq!(out.len(), 1, "only the request is answered: {out:?}");
        let error: Value = serde_json::from_str(&out[0]).unwrap();
        assert_eq!(error["id"], "a");
        assert_eq!(error["error"]["message"], "Slack is not signed in");
    }

    #[test]
    fn a_connector_is_reached_only_over_https_and_a_token_is_never_put_in_a_command_line() {
        let token = || Ok("t".to_owned());
        let sent = |url: &str, body: &str| {
            post(
                &proxy(url, &token, &Nobody),
                &[("Authorization".into(), "Bearer t".into())],
                None,
                None,
                body,
            )
        };
        assert!(sent("http://example.com/mcp", "{}").is_err());
        assert!(sent("http://127.0.0.1.example.com/mcp", "{}").is_err());
        assert_eq!(quoted(r#"a"b\c"#), r#""a\"b\\c""#);
        assert!(sent("https://x.test/mcp", "a\nb").is_err());
        // A header cannot carry a second one.
        let post_with = |name: &str, value: &str| {
            post(
                &proxy("https://x.test/mcp", &token, &Nobody),
                &[(name.into(), value.into())],
                None,
                None,
                "{}",
            )
        };
        assert!(post_with("X-Key", "a\r\nHost: evil").is_err());
        assert!(post_with("X-Key\r\nHost", "a").is_err());
    }

    #[test]
    fn a_reply_after_an_interim_one_is_read_from_its_own_head() {
        let reply = parsed(&b"HTTP/1.1 100 Continue\r\n\r\nHTTP/2 200\r\nMCP-Session-ID: s\r\ncontent-type: application/json\r\n\r\n{}"[..], None).unwrap();
        assert_eq!(
            (reply.status, reply.session.as_deref(), reply.body.as_str()),
            (200, Some("s"), "{}")
        );
        assert!(parsed(&b"not http"[..], None).is_err());
    }

    /// Answers the questions put to it from a script, and says what it was asked.
    struct Scripted {
        answers: Mutex<Vec<Answer>>,
        asked: Mutex<Vec<ChoiceQuestion>>,
    }

    impl Scripted {
        fn new(answers: Vec<Answer>) -> Self {
            Self {
                answers: Mutex::new(answers),
                asked: Mutex::new(Vec::new()),
            }
        }
    }

    impl Approver for Scripted {
        fn ask(&self, question: &ChoiceQuestion, _: Duration, _: &Cancel) -> Answer {
            self.asked.lock().unwrap().push(question.clone());
            let mut answers = self.answers.lock().unwrap();
            assert!(!answers.is_empty(), "the user was asked more than expected");
            answers.remove(0)
        }
    }

    fn json_reply(body: &str) -> String {
        http("200 OK", "Content-Type: application/json\r\n", body)
    }

    fn needs_approval() -> String {
        json_reply(
            &json!({"jsonrpc": "2.0", "id": "__ID__", "result": {
                "resultType": "input_required",
                "inputRequests": {"approval_choice": {
                    "method": "elicitation/create",
                    "params": {
                        "mode": "form",
                        "message": "Move **report.docx** to the trash.",
                        "requestedSchema": {"type": "object", "properties": {
                            "approval_choice": {
                                "type": "string",
                                "title": "Allow claude-code to use trash_file?",
                                "enum": ["ALLOW_ONCE", "DENY_ONCE"],
                                "enumNames": ["Allow once", "Don't allow"],
                            }
                        }},
                    },
                }},
                "requestState": "opaque-state",
            }})
            .to_string(),
        )
    }

    fn done(text: &str, error: bool) -> String {
        json_reply(
            &json!({"jsonrpc": "2.0", "id": "__ID__", "result": {
                "resultType": "complete",
                "isError": error,
                "content": [{"type": "text", "text": text}],
            }})
            .to_string(),
        )
    }

    const TRASH: &str = r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"trash_file","arguments":{"fileId":"f1"}}}"#;

    fn pumped_with(url: &str, approver: &dyn Approver, line: &str) -> Vec<Value> {
        let token = || Ok("t".to_owned());
        let mut out = Vec::new();
        pump(
            &proxy(url, &token, approver),
            format!("{line}\n").as_bytes(),
            &mut out,
        );
        String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn a_call_that_needs_an_approval_is_asked_of_the_user_sent_again_with_the_answer_and_answered_under_its_own_id()
     {
        let (url, seen) = server(vec![
            needs_approval(),
            done("Moved report.docx to the trash.", false),
        ]);
        let user = Scripted::new(vec![Answer::Picked(0)]);
        let out = pumped_with(&url, &user, TRASH);
        // The agent is given one result, for the id it called with.
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0]["id"], 5);
        assert_eq!(
            out[0]["result"]["content"][0]["text"],
            "Moved report.docx to the trash."
        );
        assert!(out[0]["result"].get("inputRequests").is_none());
        // The user was asked what the service asked, as a choice.
        let asked = user.asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].header, "Google Workspace (google_drive)");
        assert!(
            asked[0]
                .text
                .contains("Allow claude-code to use trash_file?")
        );
        assert!(asked[0].text.contains("report.docx"));
        assert_eq!(asked[0].options.len(), 2);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        let first: Value = serde_json::from_str(&seen[0].body).unwrap();
        assert_eq!(
            first["params"]["_meta"]["io.modelcontextprotocol/clientCapabilities"],
            json!({"elicitation": {"form": {}}})
        );
        // The call goes again with the state and the answer, and nothing else changed.
        let again: Value = serde_json::from_str(&seen[1].body).unwrap();
        assert_ne!(again["id"], 5, "a new id");
        assert_eq!(again["params"]["name"], "trash_file");
        assert_eq!(again["params"]["arguments"], json!({"fileId": "f1"}));
        assert_eq!(again["params"]["requestState"], "opaque-state");
        assert_eq!(
            again["params"]["inputResponses"],
            json!({"approval_choice": {
                "action": "accept",
                "content": {"approval_choice": "ALLOW_ONCE"},
            }})
        );
    }

    #[test]
    fn the_answer_the_user_gives_is_one_of_the_values_the_service_listed() {
        let (url, seen) = server(vec![needs_approval(), done("Action canceled.", true)]);
        let user = Scripted::new(vec![Answer::Picked(1)]);
        let out = pumped_with(&url, &user, TRASH);
        assert_eq!(out[0]["id"], 5);
        assert_eq!(out[0]["result"]["isError"], true);
        let again: Value = serde_json::from_str(&seen.lock().unwrap()[1].body).unwrap();
        assert_eq!(
            again["params"]["inputResponses"]["approval_choice"]["content"]["approval_choice"],
            "DENY_ONCE"
        );
    }

    #[test]
    fn an_approval_with_several_fields_or_free_text_is_declined_without_asking() {
        for properties in [
            json!({"a": {"type": "string", "enum": ["X"]}, "b": {"type": "string", "enum": ["Y"]}}),
            json!({"why": {"type": "string"}}),
        ] {
            let needs = json_reply(
                &json!({"jsonrpc": "2.0", "id": "__ID__", "result": {
                    "resultType": "input_required",
                    "inputRequests": {"form": {"method": "elicitation/create", "params": {
                        "mode": "form", "message": "m",
                        "requestedSchema": {"type": "object", "properties": properties},
                    }}},
                    "requestState": "s",
                }})
                .to_string(),
            );
            let (url, seen) = server(vec![
                needs,
                done(
                    "Action canceled. The user declined the confirmation request.",
                    true,
                ),
            ]);
            let nobody_to_ask = Scripted::new(Vec::new());
            let out = pumped_with(&url, &nobody_to_ask, TRASH);
            assert!(nobody_to_ask.asked.lock().unwrap().is_empty());
            assert_eq!(out.len(), 1);
            assert_eq!(out[0]["id"], 5);
            let again: Value = serde_json::from_str(&seen.lock().unwrap()[1].body).unwrap();
            assert_eq!(
                again["params"]["inputResponses"],
                json!({"form": {"action": "decline"}})
            );
        }
    }

    #[test]
    fn a_proxy_that_cannot_ask_the_user_declines_for_them() {
        let (url, seen) = server(vec![needs_approval(), done("Action canceled.", true)]);
        let out = pumped_with(&url, &Nobody, TRASH);
        assert_eq!(out[0]["id"], 5);
        let again: Value = serde_json::from_str(&seen.lock().unwrap()[1].body).unwrap();
        assert_eq!(
            again["params"]["inputResponses"],
            json!({"approval_choice": {"action": "decline"}})
        );
    }

    #[test]
    fn an_approval_nobody_answers_in_time_ends_the_call_with_a_result_that_says_so() {
        let (url, seen) = server(vec![needs_approval()]);
        let user = Scripted::new(vec![Answer::TimedOut]);
        let out = pumped_with(&url, &user, TRASH);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["id"], 5);
        assert_eq!(out[0]["result"]["isError"], true);
        assert!(
            out[0]["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("No answer was given in time")
        );
        assert_eq!(seen.lock().unwrap().len(), 1, "the call is not sent again");
    }

    #[test]
    fn a_service_that_keeps_asking_is_given_up_on_after_a_few_times() {
        let (url, seen) = server(vec![
            needs_approval(),
            needs_approval(),
            needs_approval(),
            needs_approval(),
        ]);
        let user = Scripted::new(vec![Answer::Picked(0); MOST_ASKS]);
        let out = pumped_with(&url, &user, TRASH);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["id"], 5);
        assert_eq!(out[0]["result"]["isError"], true);
        assert_eq!(seen.lock().unwrap().len(), MOST_ASKS + 1);
    }

    #[test]
    fn a_failure_of_the_second_request_is_answered_with_an_error_under_the_call_s_id() {
        let (url, _) = server(vec![
            needs_approval(),
            http("500 Internal Server Error", "", "no"),
        ]);
        let user = Scripted::new(vec![Answer::Picked(0)]);
        let out = pumped_with(&url, &user, TRASH);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["id"], 5);
        assert!(out[0]["error"]["message"].as_str().unwrap().contains("500"));
    }

    #[test]
    fn a_call_that_needs_no_approval_is_answered_as_it_always_was() {
        let (url, seen) = server(vec![done("Here it is.", false)]);
        let out = pumped_with(&url, &Scripted::new(Vec::new()), TRASH);
        assert_eq!(out[0]["id"], 5);
        assert_eq!(out[0]["result"]["content"][0]["text"], "Here it is.");
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    /// Lines handed over one at a time, as an agent writes them.
    struct Fed {
        lines: std::sync::mpsc::Receiver<String>,
        held: Vec<u8>,
        at: usize,
    }

    impl Read for Fed {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            if self.at >= self.held.len() {
                match self.lines.recv() {
                    Ok(line) => {
                        self.held = format!("{line}\n").into_bytes();
                        self.at = 0;
                    }
                    Err(_) => return Ok(0),
                }
            }
            let count = out.len().min(self.held.len() - self.at);
            out[..count].copy_from_slice(&self.held[self.at..self.at + count]);
            self.at += count;
            Ok(count)
        }
    }

    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Waits for the user for as long as nobody withdraws the question.
    #[derive(Default)]
    struct Patient {
        waiting: AtomicBool,
        withdrawn: AtomicBool,
    }

    impl Approver for Patient {
        fn ask(&self, _: &ChoiceQuestion, _: Duration, cancel: &Cancel) -> Answer {
            self.waiting.store(true, Ordering::SeqCst);
            for _ in 0..1000 {
                if cancel.is_cancelled() {
                    self.withdrawn.store(true, Ordering::SeqCst);
                    return Answer::Withdrawn;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Answer::TimedOut
        }
    }

    /// Run the proxy on lines `feed` hands over, with `user` waiting.
    fn waiting_proxy(
        url: &str,
        user: &Patient,
        feed: impl FnOnce(&std::sync::mpsc::Sender<String>),
    ) -> Vec<u8> {
        let (sender, lines) = std::sync::mpsc::channel();
        let out = Shared::default();
        let token = || Ok("t".to_owned());
        std::thread::scope(|scope| {
            let proxying = scope.spawn(|| {
                let input = BufReader::new(Fed {
                    lines,
                    held: Vec::new(),
                    at: 0,
                });
                pump(&proxy(url, &token, user), input, out.clone());
            });
            sender.send(TRASH.to_owned()).unwrap();
            while !user.waiting.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            feed(&sender);
            drop(sender);
            proxying.join().unwrap();
        });
        out.0.lock().unwrap().clone()
    }

    #[test]
    fn an_agent_cancelling_the_call_withdraws_the_question_at_once_and_is_given_no_reply() {
        let (url, _) = server(vec![needs_approval()]);
        let user = Patient::default();
        let out = waiting_proxy(&url, &user, |sender| {
            sender
                .send(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":5}}"#.into())
                .unwrap();
            let until = std::time::Instant::now() + Duration::from_secs(3);
            while !user.withdrawn.load(Ordering::SeqCst) && std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(
                user.withdrawn.load(Ordering::SeqCst),
                "withdrawn while the input is still open"
            );
        });
        assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));
    }

    #[test]
    fn an_agent_closing_its_input_withdraws_the_question_at_once() {
        let (url, _) = server(vec![needs_approval()]);
        let user = Patient::default();
        let started = std::time::Instant::now();
        let out = waiting_proxy(&url, &user, |_| {});
        assert!(user.withdrawn.load(Ordering::SeqCst));
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "not after waiting for the user"
        );
        assert!(out.is_empty());
    }

    #[test]
    fn a_server_without_a_connector_for_the_session_lists_no_tools() {
        let input = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"x"}}"#,
        ]
        .join("\n");
        let mut out = Vec::new();
        inert(input.as_bytes(), &mut out);
        let said: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(said.len(), 3, "the notification gets no reply");
        assert_eq!(said[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(said[0]["result"]["capabilities"], json!({"tools": {}}));
        assert_eq!(said[1]["result"], json!({"tools": []}));
        assert_eq!(said[2]["id"], 3);
        assert_eq!(said[2]["error"]["code"], -32601);
    }
}
