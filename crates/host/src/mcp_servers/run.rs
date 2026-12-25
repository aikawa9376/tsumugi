//! `tsumugi mcp-server run <name>`: what an agent starts for a server the user
//! keeps. The agent's launch names the server and nothing else, so no secret
//! is in a launch, an environment or a log: this program reads the definition
//! from the work host's files when the agent starts it, and refuses what is no
//! longer enabled, confirmed and valid.
//!
//! A command is run with its environment and ends with this program; a remote
//! server is reached through the proxy that carries the agent's messages to
//! it, with the headers the user set.

use std::ffi::OsString;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::Duration;

use super::{Key, ResolvedTransport};
use crate::connectors::approval::{self, Approver};
use crate::connectors::proxy::{self, Proxy};

/// How long a command is given to end by itself once the agent closed its
/// input, before it and what it started are killed.
const GRACE: Duration = Duration::from_secs(3);

/// How long an approval waits for the user when the agent's launch does not
/// say.
const DEFAULT_PATIENCE: Duration = Duration::from_secs(120);

/// What the agent is told when a remote server refuses the headers.
const REFUSED: &str =
    "The server refused the headers (HTTP 401 or 403): check them in Tsumugi's MCP servers";

pub(crate) const USAGE: &str =
    "usage: tsumugi mcp-server run <name> [--root <dir>] [--patience <seconds>]";

/// The arguments of `tsumugi` that run the server `name` kept in `dir`, for
/// an agent that approvals can wait on for `patience` seconds.
pub(crate) fn args(name: &str, dir: &Path, patience: Option<u64>) -> Vec<String> {
    let mut args = vec![
        "mcp-server".to_owned(),
        "run".to_owned(),
        name.to_owned(),
        "--root".to_owned(),
        dir.to_string_lossy().into_owned(),
    ];
    if let Some(patience) = patience {
        args.extend(["--patience".to_owned(), patience.to_string()]);
    }
    args
}

struct Asked<'a> {
    name: &'a str,
    root: Option<PathBuf>,
    patience: Option<Duration>,
}

fn parse(args: &[String]) -> Option<Asked<'_>> {
    let [verb, name, rest @ ..] = args else {
        return None;
    };
    if verb != "run" {
        return None;
    }
    let (mut root, mut patience) = (None, None);
    let mut rest = rest.iter();
    while let Some(option) = rest.next() {
        let value = rest.next()?;
        match option.as_str() {
            "--root" => root = Some(PathBuf::from(value)),
            "--patience" => patience = Some(Duration::from_secs(value.parse().ok()?)),
            _ => return None,
        }
    }
    Some(Asked {
        name,
        root,
        patience,
    })
}

/// `tsumugi mcp-server <args>`. Returns the process exit code.
pub fn cli(args: &[String]) -> i32 {
    let Some(asked) = parse(args) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let host = approval::Host::of_session();
    let scope = host.as_ref().and_then(approval::Host::mcp_scope);
    let confined =
        std::env::var_os(crate::triggers::CONFINED_ENV).is_some_and(|value| value == "1");
    let answered = match &scope {
        Some(Ok(scope)) => Some(scope.clone()),
        _ => None,
    };
    guarded(scope, confined, || {
        // A server for selected bots waits for the host's word, which the
        // short wait of an ordinary launch may have cut off.
        let granted = || {
            answered
                .or_else(|| host.as_ref().and_then(|host| host.scope().ok()))
                .map(|scope| scope.mcp_servers)
                .unwrap_or_default()
        };
        run(asked, host.as_ref(), granted)
    })
}

fn guarded(
    scope: Option<crate::delegation::Result<crate::delegation::protocol::Scope>>,
    confined: bool,
    start: impl FnOnce() -> i32,
) -> i32 {
    use crate::delegation::{Code, protocol::UNKNOWN_CREDENTIAL};
    // ConnectorScope is refused for every session bound to a trigger run.
    // Missing credentials and unavailable hosts leave only the launch marker.
    let refused = match scope {
        Some(Ok(_)) => false,
        Some(Err(error)) if error.code == Code::Refused && error.message != UNKNOWN_CREDENTIAL => {
            true
        }
        _ => confined,
    };
    if refused {
        eprintln!("tsumugi: event trigger runs cannot start managed MCP servers.");
        return 1;
    }
    start()
}

fn run(
    asked: Asked<'_>,
    host: Option<&approval::Host>,
    granted: impl FnOnce() -> Vec<String>,
) -> i32 {
    let dir = asked.root.unwrap_or_else(super::root);
    let server = match super::resolved_in(&dir, Key::Name(asked.name), &|name| {
        std::env::var(name).ok()
    }) {
        Ok(server) => server,
        Err(why) => {
            eprintln!(
                "tsumugi: the MCP server {} is not started: {why}",
                asked.name
            );
            return 1;
        }
    };
    // No answer grants nothing: a launch by hand, outside Tsumugi or of a
    // session of no bot is refused.
    if server.bots_only && !granted().contains(&server.id) {
        eprintln!(
            "tsumugi: the MCP server {} is not started: it is for selected bots, and it is not turned on for the bot of this session",
            asked.name
        );
        return 1;
    }
    match server.transport {
        ResolvedTransport::Stdio { command, args, env } => {
            let mut command = command_for(&command, &args, &env, std::env::vars_os());
            command.stdout(Stdio::inherit()).stderr(Stdio::inherit());
            #[cfg(unix)]
            for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                // SAFETY: the handler only signals a group and ends the process.
                unsafe {
                    libc::signal(signal, terminated as *const () as libc::sighandler_t);
                }
            }
            match run_command(command, std::io::stdin(), GRACE) {
                Ok(code) => code,
                Err(error) => {
                    eprintln!(
                        "tsumugi: the MCP server {} cannot start: {error}",
                        asked.name
                    );
                    1
                }
            }
        }
        ResolvedTransport::Remote { url, headers } => {
            let approver: &dyn Approver = match host {
                Some(host) => host,
                None => &approval::Nobody,
            };
            serve_remote(
                &url,
                crate::connectors::remote::headers(&dir, &server.id, &url, headers),
                asked.name,
                approver,
                asked.patience.unwrap_or(DEFAULT_PATIENCE),
                std::io::stdin().lock(),
                std::io::stdout(),
            );
            0
        }
    }
}

/// Carry the agent's messages from `input` to the remote server at `url` with
/// `headers` on each request, and its replies to `output`, until the agent
/// closes its end.
pub(crate) fn serve_remote(
    url: &str,
    headers: proxy::Headers<'_>,
    name: &str,
    approver: &dyn Approver,
    patience: Duration,
    input: impl BufRead,
    output: impl Write + Send,
) {
    let source = format!("MCP server {name}");
    proxy::pump(
        &Proxy::new(url, headers, &source, approver, patience, REFUSED),
        input,
        output,
    );
}

pub(super) fn can_inherit(name: &str) -> bool {
    #[cfg(windows)]
    let name = &name.to_ascii_uppercase();
    !crate::env::reserved_delegation(name)
}

/// What a command is run with: this process's environment without the
/// credential of the session it runs in, and then the server's own entries.
pub(crate) fn command_for(
    program: &str,
    args: &[String],
    env: &[(String, String)],
    inherited: impl IntoIterator<Item = (OsString, OsString)>,
) -> Command {
    let mut command = Command::new(program);
    command.args(args).env_clear().stdin(Stdio::piped());
    command.envs(
        inherited
            .into_iter()
            .filter(|(name, _)| name.to_str().is_none_or(can_inherit)),
    );
    // Explicit inheritance resolves into the server entries before launch.
    command.envs(
        env.iter()
            .filter(|(name, _)| can_inherit(name))
            .map(|(name, value)| (name, value)),
    );
    #[cfg(unix)]
    in_a_group_of_its_own(&mut command);
    command
}

#[cfg(unix)]
fn in_a_group_of_its_own(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // What the command starts goes with it when the group is killed.
    command.process_group(0);
    #[cfg(target_os = "linux")]
    {
        let parent = std::process::id();
        // SAFETY: the callback uses only async-signal-safe Linux syscalls
        // before exec.
        unsafe {
            command.pre_exec(move || {
                // It does not outlive this program, however that ends.
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    return Err(std::io::ErrorKind::BrokenPipe.into());
                }
                Ok(())
            });
        }
    }
}

/// The process group of the command being run, which a signal to this
/// program ends with it.
static GROUP: AtomicI32 = AtomicI32::new(0);

/// End `child` and whatever it started.
pub(crate) fn kill(child: &mut Child) {
    #[cfg(unix)]
    // SAFETY: killpg only signals the group the child leads.
    unsafe {
        libc::killpg(child.id() as i32, libc::SIGKILL);
    }
    let _ = child.kill();
}

#[cfg(unix)]
extern "C" fn terminated(signal: libc::c_int) {
    let group = GROUP.load(Ordering::SeqCst);
    // SAFETY: both calls are async-signal-safe.
    unsafe {
        if group > 0 {
            libc::killpg(group, libc::SIGKILL);
        }
        libc::_exit(128 + signal);
    }
}

/// Run `command`, giving it `input` as its input, and answer with how it
/// ended; `command`'s output is whatever the caller set. It ends with this
/// program: when `input` ends it has `grace` to end by itself, and then it
/// and what it started are killed.
pub(crate) fn run_command(
    mut command: Command,
    mut input: impl Read + Send + 'static,
    grace: Duration,
) -> std::io::Result<i32> {
    let mut child = command.spawn()?;
    GROUP.store(child.id() as i32, Ordering::SeqCst);
    let group = child.id();
    let ended = std::sync::Arc::new(AtomicBool::new(false));
    if let Some(mut stdin) = child.stdin.take() {
        let ended = ended.clone();
        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            loop {
                match input.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if stdin.write_all(&buffer[..read]).is_err() {
                            break;
                        }
                        let _ = stdin.flush();
                    }
                }
            }
            drop(stdin);
            std::thread::sleep(grace);
            if ended.load(Ordering::SeqCst) {
                return;
            }
            #[cfg(unix)]
            // SAFETY: killpg only signals the group the command leads; a
            // command that ended meanwhile has none, and nothing is signalled.
            unsafe {
                libc::killpg(group as i32, libc::SIGKILL);
            }
            #[cfg(not(unix))]
            let _ = group;
        });
    }
    let status = child.wait();
    ended.store(true, Ordering::SeqCst);
    let status = status?;
    // Whatever it started and left running goes with it.
    #[cfg(unix)]
    // SAFETY: as above.
    unsafe {
        libc::killpg(group as i32, libc::SIGKILL);
    }
    GROUP.store(0, Ordering::SeqCst);
    Ok(exit_code(status))
}

#[cfg(unix)]
fn exit_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal))
        .unwrap_or(1)
}

#[cfg(not(unix))]
fn exit_code(status: std::process::ExitStatus) -> i32 {
    status.code().unwrap_or(1)
}

#[cfg(test)]
mod tests;
