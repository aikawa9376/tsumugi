//! What the `tsumugi` command was asked to do.

pub(crate) mod help;
use crate::paths::{DEFAULT_INSTANCE, INSTANCE_ENV, WORK_INSTANCE_ENV, is_instance};
pub use help::help;
use std::path::PathBuf;

/// What `tsumugi` does, by its arguments.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// Open a window of the instance named, or of the one the environment
    /// names: a new one beside those open when `new`, or else the one open
    /// brought to the front.
    Window {
        instance: Option<String>,
        new: bool,
        /// How a developer measures it; it then opens beside those open.
        measure: Vec<String>,
    },
    Version,
    Connect,
    /// Pair this client with the work machine at `address`, shown to its
    /// operator as `name`.
    Pair {
        address: String,
        name: Option<String>,
    },
    /// Reach the work machine at `host` through `ssh -L` and pair with its
    /// gateway there.
    Ssh {
        host: String,
        /// The port on this computer the tunnel ends in.
        port: Option<u16>,
        /// The port the gateway listens on, on the work machine.
        remote_port: Option<u16>,
        /// Have the work machine serve its gateway on its loopback first.
        start: bool,
        /// Send this computer's tsumugi to the work machine when it has none
        /// of this version.
        install: bool,
        name: Option<String>,
    },
    /// List the work machines announcing themselves on the local network.
    Discover,
    /// A subcommand, and the arguments that follow it.
    Terminal(Vec<String>),
    /// List the TCP ports the sessions and terminals of a worktree listen on.
    Ports(Vec<String>),
    /// Drive the browser pages of the session's worktree.
    Browser(Vec<String>),
    /// Serve a session's `tsumugi` MCP server on standard input and output.
    Mcp(Vec<String>),
    Editor(Vec<String>),
    Session(Vec<String>),
    /// List, read, install and update the skills tsumugi ships; it acts on
    /// files alone, so it needs no host.
    Skills(Vec<String>),
    /// Save, read and change local issues.
    Issue(Vec<String>),
    /// Compare local desktop response times.
    Metrics(Vec<String>),
    /// Name projects and the repositories they are made of.
    Project(Vec<String>),
    /// Keep the bots of a project and open their Home Chats.
    Bot(Vec<String>),
    /// Keep, read and change schedules.
    Schedule(Vec<String>),
    /// Have the work host check the latest commit with the repository's gate.
    Gate(Vec<String>),
    /// List, and clear away, the worktrees that are done with.
    Cleanup(Vec<String>),
    /// Merge a finished branch into the main checkout, or read how that stands.
    Worktree(Vec<String>),
    /// Start an agent's program in a login of its own, as the last step
    /// of its launch; never typed by hand, so left out of the usage.
    InOwnLogin(Vec<String>),
    /// What an agent starts for an MCP server the user keeps: run it with its
    /// secrets, which the agent's launch never holds. Never typed by hand, so
    /// left out of the usage.
    McpServer(Vec<String>),
    Daemon(DaemonCommand),
    Host(HostCommand),
    Remote {
        operation: RemoteCommand,
        instance: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteCommand {
    Host,
    Daemon,
    Info,
    /// Let paired clients reach the hosts over the network.
    Gateway {
        listen: Option<String>,
        /// Whether it announces itself on the local network.
        advertise: bool,
    },
    /// Serve the gateway over Tailcat.
    Tailcat {
        pair: bool,
    },
    TailcatService(TailcatService),
    /// Approve a client's pairing request with the code it shows.
    Pair,
    Devices,
    /// Forget the paired client whose fingerprint starts with this.
    Revoke(String),
    PublishApk {
        apk: PathBuf,
        build_tools: PathBuf,
    },
    /// Run the hosts and the gateway as the user's services.
    Enable {
        listen: Option<String>,
        advertise: bool,
    },
    Disable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TailcatService {
    Enable,
    Disable,
    Status,
}

/// `connect ssh <host>` and its options.
fn ssh(host: &str, mut rest: &[String]) -> Option<Command> {
    let (mut port, mut remote_port, mut start, mut install, mut name) =
        (None, None, false, false, None);
    while let [option, after @ ..] = rest {
        rest = after;
        match option.as_str() {
            "--start" if !start => start = true,
            "--install" if !install => install = true,
            "--port" | "--remote-port" | "--name" => {
                let (value, after) = rest.split_first()?;
                rest = after;
                match option.as_str() {
                    "--port" if port.is_none() => {
                        port = Some(value.parse::<u16>().ok().filter(|p| *p > 0)?)
                    }
                    "--remote-port" if remote_port.is_none() => {
                        remote_port = Some(value.parse::<u16>().ok().filter(|p| *p > 0)?)
                    }
                    "--name" if name.is_none() => name = Some(value.clone()),
                    _ => return None,
                }
            }
            _ => return None,
        }
    }
    Some(Command::Ssh {
        host: host.to_string(),
        port,
        remote_port,
        start,
        install,
        name,
    })
}

fn remote(args: &[String]) -> Option<Command> {
    let (name, mut rest) = args.split_first()?;
    let mut operation = match name.as_str() {
        "host" => RemoteCommand::Host,
        "daemon" => RemoteCommand::Daemon,
        "info" => RemoteCommand::Info,
        "gateway" => RemoteCommand::Gateway {
            listen: None,
            advertise: true,
        },
        "tailcat" => {
            let service = match rest.first().map(String::as_str) {
                Some("enable") => Some(TailcatService::Enable),
                Some("disable") => Some(TailcatService::Disable),
                Some("status") => Some(TailcatService::Status),
                _ => None,
            };
            if let Some(service) = service {
                rest = &rest[1..];
                RemoteCommand::TailcatService(service)
            } else {
                RemoteCommand::Tailcat { pair: false }
            }
        }
        "pair" => RemoteCommand::Pair,
        "devices" => RemoteCommand::Devices,
        "enable" => RemoteCommand::Enable {
            listen: None,
            advertise: true,
        },
        "disable" => RemoteCommand::Disable,
        "publish-apk" => {
            let [apk, build_tools, after @ ..] = rest else {
                return None;
            };
            rest = after;
            RemoteCommand::PublishApk {
                apk: apk.into(),
                build_tools: build_tools.into(),
            }
        }
        "revoke" => {
            let (prefix, after) = rest.split_first()?;
            rest = after;
            RemoteCommand::Revoke(prefix.clone())
        }
        _ => return None,
    };
    let mut instance = None;
    while let [option, after @ ..] = rest {
        rest = after;
        match (option.as_str(), &mut operation) {
            ("--pair", RemoteCommand::Tailcat { pair }) if !*pair => *pair = true,
            (
                "--no-advertise",
                RemoteCommand::Gateway { advertise, .. } | RemoteCommand::Enable { advertise, .. },
            ) if *advertise => *advertise = false,
            ("--instance", _) if instance.is_none() => {
                let (value, after) = rest.split_first().filter(|(v, _)| is_instance(v))?;
                instance = Some(value.clone());
                rest = after;
            }
            (
                "--listen",
                RemoteCommand::Gateway { listen, .. } | RemoteCommand::Enable { listen, .. },
            ) if listen.is_none() => {
                let (value, after) = rest.split_first()?;
                value.parse::<std::net::SocketAddr>().ok()?;
                *listen = Some(value.clone());
                rest = after;
            }
            _ => return None,
        }
    }
    Some(Command::Remote {
        operation,
        instance,
    })
}

/// What `tsumugi daemon` is asked to do with the daemon of the instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonCommand {
    Serve,
    Stop { force: bool },
    Restart { force: bool },
}

/// A window opened as `args`, its options in any order, each once.
fn window(args: &[String]) -> Option<Command> {
    let (mut instance, mut new, mut measure) = (None, false, Vec::new());
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--instance" if instance.is_none() => {
                let name = words.next().filter(|n| is_instance(n))?;
                instance = Some(name.clone());
            }
            "--new-window" if !new => new = true,
            "--measure" => {
                new = true;
                measure = words.by_ref().cloned().collect();
            }
            _ => return None,
        }
    }
    Some(Command::Window {
        instance,
        new,
        measure,
    })
}

/// What `tsumugi host` is asked to do with the work host of the instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostCommand {
    Serve,
    Stop { force: bool },
    Restart { force: bool },
}

/// The variables through which a command run inside a session reaches the
/// hosts of its instance's environment.
pub const ROUTING: [&str; 4] = [
    "TSUMUGI_HOST",
    "TSUMUGI_DAEMON",
    "TSUMUGI_ENVIRONMENT",
    "TSUMUGI_WORK_INSTANCE",
];

/// The instance an `issue` command's `--instance` names, as a command that
/// acts in another instance than the one it is typed in says it.
pub fn named_instance(args: &[String]) -> Option<String> {
    let at = args.iter().position(|word| word == "--instance")?;
    args.get(at + 1)
        .filter(|name| !name.starts_with("--"))
        .cloned()
}

/// The variables a command run inside a session carries to reach its hosts
/// and to act as it: the routing and the credential.
pub fn routing_and_credential() -> impl Iterator<Item = &'static str> {
    ROUTING.into_iter().chain([
        crate::delegation::launch::ROOT_ENV,
        crate::delegation::launch::TOKEN_ENV,
    ])
}

/// The inherited variables to set aside before anything reads them: the
/// routing of a session, and the credential it acts with, when `var`'s
/// `$TSUMUGI_INSTANCE` names another instance than the routing does. The
/// instance named then wins, and the command reaches its own hosts rather
/// than those of the session it was typed in.
pub fn set_aside(var: impl Fn(&str) -> Option<String>) -> Vec<&'static str> {
    let named = |name| var(name).filter(|value| !value.is_empty());
    match (named(INSTANCE_ENV), named(WORK_INSTANCE_ENV)) {
        (Some(instance), Some(work)) if instance != work => routing_and_credential().collect(),
        _ => Vec::new(),
    }
}

/// Whether a caller whose session names `caller` as its terminal host's
/// socket runs in the terminal host listening at `terminal`.
pub fn lives_in(caller: Option<&std::ffi::OsStr>, terminal: &std::path::Path) -> bool {
    let Some(caller) = caller.map(std::path::Path::new) else {
        return false;
    };
    let terminal = tsumugi_sys::local::address(terminal);
    caller == terminal
        || matches!(
            (std::fs::canonicalize(caller), std::fs::canonicalize(&terminal)),
            (Ok(a), Ok(b)) if a == b
        )
}

/// Where felis names, to each program it runs, the socket of the terminal
/// host it runs in.
pub const TERMINAL_SOCKET_ENV: &str = "FELIS_SOCKET";

/// `work` run to its end on a runtime of this thread alone, as a command
/// that asks something and ends runs it.
pub(crate) fn block_on<F: std::future::Future>(work: F) -> std::io::Result<F::Output> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(work))
}

/// A runtime of several threads, for a command that serves until stopped.
pub(crate) fn serving_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
}

/// The exit code `code` of a command that failed, with `error` said on
/// standard error.
pub(crate) fn failed(error: impl std::fmt::Display, code: i32) -> i32 {
    eprintln!("tsumugi: {error}");
    code
}

/// Why stopping or restarting a host of the instance whose terminal host
/// holds the session the command runs in is refused unless forced, with
/// what it would do to that session as `effect`; `None` when the command
/// runs in no session of it.
pub fn refusal(effect: &str) -> Option<String> {
    let caller = std::env::var_os(TERMINAL_SOCKET_ENV);
    lives_in(caller.as_deref(), &crate::paths::terminal_host_socket()).then(|| {
        format!(
            "this runs in a session of the instance it acts on, and {effect}; \
             name another instance with TSUMUGI_INSTANCE, or pass --force"
        )
    })
}

/// Whether the words after a host's verb force it: `None` for any word but a
/// single `--force`.
fn forced(rest: &[String]) -> Option<bool> {
    match rest {
        [] => Some(false),
        [word] if word == "--force" => Some(true),
        _ => None,
    }
}

impl Command {
    /// Whether the command reaches the hosts of its instance's environment
    /// through [`ROUTING`], as one run inside a session does. A window
    /// reaches each environment it shows by a route of its own, and the
    /// hosts are given theirs by whoever starts them.
    pub fn routed(&self) -> bool {
        matches!(
            self,
            Command::Session(_)
                | Command::Issue(_)
                | Command::Project(_)
                | Command::Bot(_)
                | Command::Schedule(_)
                | Command::Gate(_)
                | Command::Cleanup(_)
                | Command::Worktree(_)
                | Command::Terminal(_)
                | Command::Ports(_)
                | Command::Browser(_)
                | Command::Mcp(_)
                | Command::Editor(_)
                | Command::Connect
        )
    }
}

pub const USAGE: &str =
    "usage: tsumugi [--instance <name>] [--new-window] | --version | <command> [arguments]

Commands
  browser   terminal   ports      editor    session   skills
  issue     project    bot        schedule  gate      cleanup   worktree
  connect   remote     daemon     host      metrics   mcp       mcp-server

Run tsumugi <command> --help for usage. Editor arguments go to Neovim.";

/// The command `args` ask for; `None` for one tsumugi does not know, which
/// must not open a window: a program that ran an older tsumugi's subcommand
/// would open one each time.
pub fn command(args: &[String]) -> Option<Command> {
    let rest = || args[1..].to_vec();
    match args.first().map(String::as_str) {
        None => Some(Command::Window {
            instance: None,
            new: false,
            measure: vec![],
        }),
        // What macOS once added when it launched an app from the Finder.
        Some(a) if a.starts_with("-psn_") && args.len() == 1 => Some(Command::Window {
            instance: None,
            new: false,
            measure: vec![],
        }),
        Some("--instance" | "--new-window" | "--measure") => window(args),
        Some("--version") if args.len() == 1 => Some(Command::Version),
        Some("connect") if args.len() == 1 || args == ["connect", "--check"] => {
            Some(Command::Connect)
        }
        Some("connect") => match &args[1..] {
            [verb] if verb == "discover" => Some(Command::Discover),
            [verb, host, options @ ..] if verb == "ssh" => ssh(host, options),
            [verb, address] if verb == "pair" => Some(Command::Pair {
                address: address.clone(),
                name: None,
            }),
            [verb, address, option, name] if verb == "pair" && option == "--name" => {
                Some(Command::Pair {
                    address: address.clone(),
                    name: Some(name.clone()),
                })
            }
            _ => None,
        },
        Some("mcp") => Some(Command::Mcp(rest())),
        Some("terminal") => Some(Command::Terminal(rest())),
        Some("ports") => Some(Command::Ports(rest())),
        Some("browser") => Some(Command::Browser(rest())),
        Some("editor") => Some(Command::Editor(rest())),
        Some("session") => Some(Command::Session(rest())),
        Some("skills") => Some(Command::Skills(rest())),
        Some("issue") => Some(Command::Issue(rest())),
        Some("metrics") => Some(Command::Metrics(rest())),
        Some("project") => Some(Command::Project(rest())),
        Some("bot") => Some(Command::Bot(rest())),
        Some("schedule") => Some(Command::Schedule(rest())),
        Some("gate") => Some(Command::Gate(rest())),
        Some("cleanup") => Some(Command::Cleanup(rest())),
        Some("worktree") => Some(Command::Worktree(rest())),
        Some("remote") => remote(&args[1..]),
        Some(tsumugi_agents::own_login::SUBCOMMAND) => Some(Command::InOwnLogin(rest())),
        Some("mcp-server") => Some(Command::McpServer(rest())),
        Some("daemon") => match &args[1..] {
            [] => Some(Command::Daemon(DaemonCommand::Serve)),
            [verb, rest @ ..] => {
                let force = forced(rest)?;
                match verb.as_str() {
                    "stop" => Some(Command::Daemon(DaemonCommand::Stop { force })),
                    "restart" => Some(Command::Daemon(DaemonCommand::Restart { force })),
                    _ => None,
                }
            }
        },
        Some("host") => match &args[1..] {
            [] => Some(Command::Host(HostCommand::Serve)),
            [verb, rest @ ..] => {
                let force = forced(rest)?;
                match verb.as_str() {
                    "stop" => Some(Command::Host(HostCommand::Stop { force })),
                    "restart" => Some(Command::Host(HostCommand::Restart { force })),
                    _ => None,
                }
            }
        },
        _ => None,
    }
}

/// The instance named `given` on the command line, else the one `env` names,
/// else the default one.
fn chosen(given: Option<String>, env: Option<String>) -> Result<String, String> {
    match given.or(env.filter(|n| !n.is_empty())) {
        None => Ok(DEFAULT_INSTANCE.into()),
        Some(name) if is_instance(&name) => Ok(name),
        Some(name) => Err(format!("{INSTANCE_ENV} names no instance: {name:?}")),
    }
}

/// Settle which instance this process belongs to, and name it in the
/// environment every process it starts inherits. Call before any other
/// thread exists.
pub fn settle_instance(given: Option<String>) -> Result<(), String> {
    let name = chosen(given, std::env::var(INSTANCE_ENV).ok())?;
    // SAFETY: called before any other thread exists.
    unsafe { std::env::set_var(INSTANCE_ENV, name) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_command_s_work_runs_to_its_end_on_a_runtime_of_its_own() {
        let got = block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            42
        })
        .unwrap();
        assert_eq!(got, 42);
    }

    #[test]
    fn metrics_reads_local_files_without_host_routing() {
        let cmd = asked(&["metrics", "--json"]).unwrap();
        assert!(!cmd.routed());
        assert_eq!(cmd, Command::Metrics(vec!["--json".into()]));
    }

    fn asked(words: &[&str]) -> Option<Command> {
        let args: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        command(&args)
    }

    fn window(instance: Option<&str>, new: bool) -> Option<Command> {
        Some(Command::Window {
            instance: instance.map(String::from),
            new,
            measure: vec![],
        })
    }

    #[test]
    fn a_measured_window_opens_beside_the_others_and_takes_the_rest_of_the_line() {
        assert_eq!(
            asked(&["--instance", "check", "--measure", "--seconds", "30"]),
            Some(Command::Window {
                instance: Some("check".into()),
                new: true,
                measure: vec!["--seconds".into(), "30".into()],
            })
        );
    }

    #[test]
    fn no_arguments_open_the_window() {
        assert_eq!(asked(&[]), window(None, false));
    }

    #[test]
    fn the_process_serial_number_macos_once_passed_opens_the_window() {
        assert_eq!(asked(&["-psn_0_12345"]), window(None, false));
    }

    #[test]
    fn a_new_window_is_asked_for_of_the_instance_named_or_the_one_in_use() {
        assert_eq!(asked(&["--new-window"]), window(None, true));
        assert_eq!(
            asked(&["--instance", "work", "--new-window"]),
            window(Some("work"), true)
        );
        assert_eq!(
            asked(&["--new-window", "--instance", "work"]),
            window(Some("work"), true)
        );
        assert_eq!(asked(&["--new-window", "--new-window"]), None);
        assert_eq!(asked(&["--new-window", "extra"]), None);
    }

    #[test]
    fn a_command_run_inside_a_session_is_routed_by_the_environment_and_a_window_is_not() {
        for words in [
            &["session", "list"][..],
            &["terminal", "screen", "dev"],
            &["mcp"],
            &["editor", "/tmp/p.md"],
            &["issue", "list"],
            &["schedule", "list"],
            &["connect"],
        ] {
            assert!(asked(words).unwrap().routed(), "{words:?}");
        }
        for words in [
            &[][..],
            &["--new-window"],
            &["host"],
            &["daemon"],
            &["--version"],
        ] {
            assert!(!asked(words).unwrap().routed(), "{words:?}");
        }
    }

    #[test]
    fn skills_take_the_arguments_after_them_and_need_no_host() {
        let asked = asked(&["skills", "install", "--all", "--dry-run"]).unwrap();
        assert_eq!(
            asked,
            Command::Skills(vec!["install".into(), "--all".into(), "--dry-run".into()])
        );
        assert!(!asked.routed());
    }

    #[test]
    fn an_issue_command_names_the_instance_it_acts_in_by_its_option() {
        let words = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert_eq!(
            named_instance(&words(&["list", "--instance", "work", "--json"])),
            Some("work".to_string())
        );
        assert_eq!(named_instance(&words(&["list", "--json"])), None);
        assert_eq!(named_instance(&words(&["list", "--instance"])), None);
        assert_eq!(
            named_instance(&words(&["create", "--title", "--instance", "--body", "x"])),
            None,
            "a value is not an option"
        );
    }

    #[test]
    fn a_subcommand_takes_the_arguments_after_it() {
        assert_eq!(
            asked(&["terminal", "screen", "dev"]),
            Some(Command::Terminal(vec!["screen".into(), "dev".into()]))
        );
        assert_eq!(
            asked(&["ports", "--all"]),
            Some(Command::Ports(vec!["--all".into()]))
        );
        assert!(asked(&["ports"]).unwrap().routed());
        assert_eq!(
            asked(&["browser", "tab", "list"]),
            Some(Command::Browser(vec!["tab".into(), "list".into()]))
        );
        assert!(asked(&["browser", "screenshot"]).unwrap().routed());
        assert_eq!(
            asked(&["editor", "/tmp/p.md"]),
            Some(Command::Editor(vec!["/tmp/p.md".into()]))
        );
        assert_eq!(
            asked(&["session", "start"]),
            Some(Command::Session(vec!["start".into()]))
        );
        assert_eq!(
            asked(&["issue", "close", "3"]),
            Some(Command::Issue(vec!["close".into(), "3".into()]))
        );
        assert_eq!(
            asked(&["gate", "--wait", "30"]),
            Some(Command::Gate(vec!["--wait".into(), "30".into()]))
        );
        assert!(asked(&["cleanup", "--remove"]).unwrap().routed());
        assert_eq!(
            asked(&["worktree", "merge", "--check"]),
            Some(Command::Worktree(vec!["merge".into(), "--check".into()]))
        );
        assert!(asked(&["worktree", "merge"]).unwrap().routed());
        assert_eq!(
            asked(&["daemon"]),
            Some(Command::Daemon(DaemonCommand::Serve))
        );
        assert_eq!(
            asked(&["daemon", "stop"]),
            Some(Command::Daemon(DaemonCommand::Stop { force: false }))
        );
        assert_eq!(
            asked(&["daemon", "restart"]),
            Some(Command::Daemon(DaemonCommand::Restart { force: false }))
        );
        assert_eq!(asked(&["host"]), Some(Command::Host(HostCommand::Serve)));
        assert_eq!(
            asked(&["host", "stop"]),
            Some(Command::Host(HostCommand::Stop { force: false }))
        );
        assert_eq!(
            asked(&["host", "restart"]),
            Some(Command::Host(HostCommand::Restart { force: false }))
        );
        assert_eq!(asked(&["--version"]), Some(Command::Version));
        assert_eq!(
            asked(&["in-own-login", "claude", "/w", "claude"]),
            Some(Command::InOwnLogin(vec![
                "claude".into(),
                "/w".into(),
                "claude".into()
            ]))
        );
        assert_eq!(
            asked(&["mcp-server", "run", "files", "--root", "/d"]),
            Some(Command::McpServer(vec![
                "run".into(),
                "files".into(),
                "--root".into(),
                "/d".into()
            ]))
        );
        assert!(!asked(&["mcp-server", "run", "files"]).unwrap().routed());
    }

    #[test]
    fn the_window_of_a_named_instance_is_opened_by_its_name() {
        assert_eq!(asked(&["--instance", "work"]), window(Some("work"), false));
        assert_eq!(asked(&["--instance"]), None);
        assert_eq!(asked(&["--instance", "../up"]), None);
        assert_eq!(asked(&["--instance", "work", "extra"]), None);
    }

    #[test]
    fn the_instance_named_on_the_command_line_wins_over_the_environment() {
        assert_eq!(
            chosen(Some("work".into()), Some("dev".into())),
            Ok("work".into())
        );
        assert_eq!(chosen(None, Some("dev".into())), Ok("dev".into()));
    }

    #[test]
    fn without_a_name_the_instance_is_the_default_one() {
        assert_eq!(chosen(None, None), Ok("default".into()));
        assert_eq!(chosen(None, Some(String::new())), Ok("default".into()));
    }

    #[test]
    fn an_instance_the_environment_names_badly_is_refused() {
        assert!(chosen(None, Some("../up".into())).is_err());
    }

    fn inherited<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn an_instance_named_apart_from_the_inherited_routing_sets_the_routing_and_credential_aside() {
        let session = [
            ("TSUMUGI_INSTANCE", "probe"),
            ("TSUMUGI_WORK_INSTANCE", "default"),
        ];
        let aside = set_aside(inherited(&session));
        for name in ROUTING {
            assert!(aside.contains(&name), "{name} {aside:?}");
        }
        assert!(aside.contains(&"TSUMUGI_DELEGATION_ROOT"), "{aside:?}");
        assert!(aside.contains(&"TSUMUGI_DELEGATION_TOKEN"), "{aside:?}");
    }

    #[test]
    fn the_inherited_routing_stays_when_the_instance_agrees_with_it_or_is_not_named() {
        for env in [
            &[
                ("TSUMUGI_INSTANCE", "work"),
                ("TSUMUGI_WORK_INSTANCE", "work"),
            ][..],
            &[("TSUMUGI_WORK_INSTANCE", "work")],
            &[("TSUMUGI_INSTANCE", ""), ("TSUMUGI_WORK_INSTANCE", "work")],
            &[("TSUMUGI_INSTANCE", "probe")],
            &[],
        ] {
            assert!(set_aside(inherited(env)).is_empty(), "{env:?}");
        }
    }

    #[test]
    fn stopping_or_restarting_a_host_can_be_forced() {
        assert_eq!(
            asked(&["daemon", "stop", "--force"]),
            Some(Command::Daemon(DaemonCommand::Stop { force: true }))
        );
        assert_eq!(
            asked(&["daemon", "restart", "--force"]),
            Some(Command::Daemon(DaemonCommand::Restart { force: true }))
        );
        assert_eq!(
            asked(&["host", "stop", "--force"]),
            Some(Command::Host(HostCommand::Stop { force: true }))
        );
        assert_eq!(
            asked(&["host", "restart", "--force"]),
            Some(Command::Host(HostCommand::Restart { force: true }))
        );
        assert_eq!(asked(&["daemon", "--force"]), None);
        assert_eq!(asked(&["host", "stop", "--force", "--force"]), None);
    }

    #[test]
    fn a_caller_lives_in_the_terminal_host_whose_socket_its_session_names() {
        let socket = Path::new("/s/tsumugi/felis/daemon.sock");
        // felis names the address it listens at, a pipe on Windows.
        let named = |path: &str| tsumugi_sys::local::address(path).into_os_string();
        assert!(lives_in(
            Some(&named("/s/tsumugi/felis/daemon.sock")),
            socket
        ));
        assert!(!lives_in(
            Some(&named("/s/tsumugi/instances/probe/felis/daemon.sock")),
            socket
        ));
        assert!(!lives_in(None, socket));
    }

    #[test]
    fn a_caller_lives_in_the_terminal_host_its_session_names_by_another_path_to_the_same_socket() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join("daemon.sock"), "").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&real, dir.path().join("link")).unwrap();
            assert!(lives_in(
                Some(dir.path().join("link/daemon.sock").as_os_str()),
                &real.join("daemon.sock")
            ));
        }
    }

    #[test]
    fn an_unknown_subcommand_or_option_opens_no_window() {
        assert_eq!(asked(&["hook"]), None);
        assert_eq!(asked(&["--bogus"]), None);
        assert_eq!(asked(&["daemon", "extra"]), None);
        assert_eq!(asked(&["daemon", "stop", "extra"]), None);
    }

    #[test]
    fn remote_services_and_discovery_are_selected_without_opening_a_window() {
        for (name, operation) in [
            ("host", RemoteCommand::Host),
            ("daemon", RemoteCommand::Daemon),
            ("info", RemoteCommand::Info),
        ] {
            assert_eq!(
                asked(&["remote", name]),
                Some(Command::Remote {
                    operation: operation.clone(),
                    instance: None
                })
            );
            assert_eq!(
                asked(&["remote", name, "--instance", "ai"]),
                Some(Command::Remote {
                    operation,
                    instance: Some("ai".into())
                })
            );
        }
        assert_eq!(asked(&["remote", "info", "--instance", "../other"]), None);
        assert_eq!(asked(&["remote", "stop"]), None);
    }

    #[test]
    fn tailcat_can_serve_with_pairing_requested_explicitly() {
        let command = |pair| {
            Some(Command::Remote {
                operation: RemoteCommand::Tailcat { pair },
                instance: None,
            })
        };
        assert_eq!(asked(&["remote", "tailcat"]), command(false));
        assert_eq!(asked(&["remote", "tailcat", "--pair"]), command(true));
        assert_eq!(asked(&["remote", "tailcat", "--pair", "--pair"]), None);
    }

    #[test]
    fn the_tailcat_service_has_its_own_commands() {
        for (action, service) in [
            ("enable", TailcatService::Enable),
            ("disable", TailcatService::Disable),
            ("status", TailcatService::Status),
        ] {
            assert_eq!(
                asked(&["remote", "tailcat", action, "--instance", "ai"]),
                Some(Command::Remote {
                    operation: RemoteCommand::TailcatService(service),
                    instance: Some("ai".into()),
                })
            );
            assert_eq!(asked(&["remote", "tailcat", action, "--pair"]), None);
        }
        assert_eq!(asked(&["remote", "tailcat", "reboot"]), None);
    }

    #[test]
    fn the_gateway_and_its_clients_are_managed_from_remote_subcommands() {
        let remote = |operation| {
            Some(Command::Remote {
                operation,
                instance: None,
            })
        };
        assert_eq!(
            asked(&["remote", "gateway"]),
            remote(RemoteCommand::Gateway {
                listen: None,
                advertise: true
            })
        );
        assert_eq!(
            asked(&["remote", "gateway", "--listen", "192.168.1.5:47130"]),
            remote(RemoteCommand::Gateway {
                listen: Some("192.168.1.5:47130".into()),
                advertise: true,
            })
        );
        assert_eq!(
            asked(&[
                "remote",
                "gateway",
                "--instance",
                "ai",
                "--listen",
                "[::]:1"
            ]),
            Some(Command::Remote {
                operation: RemoteCommand::Gateway {
                    listen: Some("[::]:1".into()),
                    advertise: true,
                },
                instance: Some("ai".into())
            })
        );
        assert_eq!(asked(&["remote", "pair"]), remote(RemoteCommand::Pair));
        assert_eq!(
            asked(&["remote", "devices"]),
            remote(RemoteCommand::Devices)
        );
        assert_eq!(
            asked(&["remote", "revoke", "0123abcd"]),
            remote(RemoteCommand::Revoke("0123abcd".into()))
        );
        assert_eq!(asked(&["remote", "revoke"]), None);
        assert_eq!(
            asked(&["remote", "pair", "123456"]),
            None,
            "no code in argv"
        );
        assert_eq!(asked(&["remote", "gateway", "--listen", "nowhere"]), None);
        assert_eq!(
            asked(&["remote", "enable"]),
            remote(RemoteCommand::Enable {
                listen: None,
                advertise: true
            })
        );
        assert_eq!(
            asked(&["remote", "enable", "--listen", "10.0.0.2:47130"]),
            remote(RemoteCommand::Enable {
                listen: Some("10.0.0.2:47130".into()),
                advertise: true,
            })
        );
        assert_eq!(
            asked(&["remote", "disable"]),
            remote(RemoteCommand::Disable)
        );
        assert_eq!(
            asked(&["remote", "disable", "--listen", "10.0.0.2:1"]),
            None
        );
        assert_eq!(
            asked(&[
                "remote",
                "gateway",
                "--no-advertise",
                "--listen",
                "10.0.0.2:1"
            ]),
            remote(RemoteCommand::Gateway {
                listen: Some("10.0.0.2:1".into()),
                advertise: false
            })
        );
        assert_eq!(
            asked(&["remote", "enable", "--no-advertise"]),
            remote(RemoteCommand::Enable {
                listen: None,
                advertise: false
            })
        );
        assert_eq!(asked(&["remote", "pair", "--no-advertise"]), None);
        assert_eq!(
            asked(&["remote", "gateway", "--no-advertise", "--no-advertise"]),
            None
        );
    }

    #[test]
    fn publishing_an_android_apk_names_its_file_build_tools_and_instance() {
        assert_eq!(
            asked(&[
                "remote",
                "publish-apk",
                "app.apk",
                "/sdk/build-tools/37",
                "--instance",
                "work"
            ]),
            Some(Command::Remote {
                operation: RemoteCommand::PublishApk {
                    apk: "app.apk".into(),
                    build_tools: "/sdk/build-tools/37".into(),
                },
                instance: Some("work".into()),
            }),
        );
        assert_eq!(asked(&["remote", "publish-apk", "app.apk"]), None);
    }

    #[test]
    fn a_client_pairs_with_a_work_machine_by_its_address() {
        assert_eq!(
            asked(&["connect", "pair", "work-box.local:47130"]),
            Some(Command::Pair {
                address: "work-box.local:47130".into(),
                name: None
            })
        );
        assert_eq!(
            asked(&["connect", "pair", "10.0.0.2:47130", "--name", "desk"]),
            Some(Command::Pair {
                address: "10.0.0.2:47130".into(),
                name: Some("desk".into())
            })
        );
        assert_eq!(asked(&["connect", "pair"]), None);
        assert_eq!(asked(&["connect", "pair", "a:1", "--name"]), None);
        assert_eq!(asked(&["connect"]), Some(Command::Connect));
        assert_eq!(asked(&["connect", "discover"]), Some(Command::Discover));
        assert_eq!(asked(&["connect", "discover", "x"]), None);
    }

    #[test]
    fn connecting_over_ssh_takes_a_destination_and_each_option_once() {
        let ssh = |host: &str, port, remote_port, start, install, name: Option<&str>| {
            Some(Command::Ssh {
                host: host.into(),
                port,
                remote_port,
                start,
                install,
                name: name.map(String::from),
            })
        };
        assert_eq!(
            asked(&["connect", "ssh", "ai-box"]),
            ssh("ai-box", None, None, false, false, None)
        );
        assert_eq!(
            asked(&[
                "connect",
                "ssh",
                "me@ai-box",
                "--port",
                "47300",
                "--remote-port",
                "47131",
                "--start",
                "--install",
                "--name",
                "desk"
            ]),
            ssh(
                "me@ai-box",
                Some(47300),
                Some(47131),
                true,
                true,
                Some("desk")
            )
        );
        for refused in [
            &["connect", "ssh"][..],
            &["connect", "ssh", "a", "--port"],
            &["connect", "ssh", "a", "--port", "0"],
            &["connect", "ssh", "a", "--port", "70000"],
            &["connect", "ssh", "a", "--port", "1", "--port", "2"],
            &["connect", "ssh", "a", "--start", "--start"],
            &["connect", "ssh", "a", "--install", "--install"],
            &["connect", "ssh", "a", "--listen", "x"],
            &["connect", "ssh", "a", "b"],
        ] {
            assert_eq!(asked(refused), None, "{refused:?}");
        }
    }
}
