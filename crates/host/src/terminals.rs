//! Terminal resources addressed independently of working directory and window.

use std::path::PathBuf;
use std::time::Duration;

use tsumugi_model::{SessionId, TerminalProgram, TerminalResourceId, TerminalSession};
use tsumugi_protocol::{Answer, Event, LayoutAction, LayoutPane, LayoutPreset, SplitDirection};
use tsumugi_term::{Daemon, Input, Key, RegionSource};

use crate::execution::{TerminalStartRequest, resolve_terminal, spawn_headless};
use crate::sessions::{self, Kept};
use crate::settings::Settings;
use crate::watch::Watched;

pub async fn list(daemon: &Daemon) -> Result<Vec<TerminalSession>, String> {
    Ok(listed(daemon)
        .await?
        .into_iter()
        .map(|row| row.terminal)
        .collect())
}

#[derive(serde::Serialize)]
struct Listed {
    #[serde(flatten)]
    terminal: TerminalSession,
    title: Option<String>,
}

async fn listed(daemon: &Daemon) -> Result<Vec<Listed>, String> {
    Ok(daemon
        .sessions()
        .await
        .map_err(|e| e.to_string())?
        .iter()
        .filter_map(|session| match sessions::read(session) {
            Some(Kept::Terminal(terminal)) => Some(Listed {
                terminal,
                title: session.title.clone(),
            }),
            _ => None,
        })
        .collect())
}

async fn find(daemon: &Daemon, resource: TerminalResourceId) -> Result<TerminalSession, String> {
    list(daemon)
        .await?
        .into_iter()
        .find(|t| t.resource_id == resource)
        .ok_or_else(|| format!("no terminal resource {resource}"))
}

pub async fn screen(daemon: &Daemon, resource: TerminalResourceId) -> Result<Vec<String>, String> {
    let terminal = find(daemon, resource).await?;
    capture(daemon, terminal.id, Capture::Visible, false).await
}

#[derive(Debug, PartialEq, Eq)]
enum Capture {
    Visible,
    Scrollback,
    LastOutput,
}

async fn capture(
    daemon: &Daemon,
    id: u128,
    source: Capture,
    ansi: bool,
) -> Result<Vec<String>, String> {
    let mut lines = match (source, ansi) {
        (Capture::Visible, false) => daemon.visible(id).await,
        (Capture::Visible, true) => daemon.visible_styled(id).await,
        (Capture::Scrollback, false) => daemon.kept(id).await,
        (Capture::Scrollback, true) => daemon.kept_styled(id).await,
        (Capture::LastOutput, _) => {
            let text = daemon
                .region_with_styles(id, RegionSource::CommandOutput, ansi)
                .await
                .map_err(|e| e.to_string())?;
            // A marked command can finish without writing anything.
            if text.is_empty()
                && daemon
                    .region(id, RegionSource::LastCommand)
                    .await
                    .map_err(|e| e.to_string())?
                    .is_empty()
            {
                return Err("the shell has not supplied OSC 133 command marks".into());
            }
            return Ok(text.lines().map(str::to_owned).collect());
        }
    }
    .map_err(|e| e.to_string())?;
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    Ok(lines)
}

pub async fn input(
    daemon: &Daemon,
    resource: TerminalResourceId,
    input: &[Input],
) -> Result<(), String> {
    let terminal = find(daemon, resource).await?;
    daemon
        .input(terminal.id, input)
        .await
        .map_err(|e| e.to_string())
}

/// Ask the Neovim the terminal `id` runs to quit as `:qa` does, which it
/// refuses while a buffer holds an unsaved change. It is typed in, as the
/// user would: Neovims started before tsumugi could listen to them have no
/// socket of tsumugi's, and a configured command may start one that never
/// does.
pub async fn quit_neovim(daemon: &Daemon, id: u128) -> Result<(), String> {
    daemon
        .input(id, &quit_keys())
        .await
        .map_err(|e| e.to_string())
}

/// `Ctrl+\ Ctrl+n` leaves whatever mode Neovim is in for Normal mode, and
/// drops a command line half typed, before `:qa` is typed.
fn quit_keys() -> Vec<Input> {
    vec![
        Input::Key(Key::new("\\").ctrl()),
        Input::Key(Key::new("n").ctrl()),
        Input::Text(":qa".into()),
        Input::Key(Key::new("Enter")),
    ]
}

pub async fn stop(daemon: &Daemon, resource: TerminalResourceId) -> Result<(), String> {
    let terminal = find(daemon, resource).await?;
    daemon.end(terminal.id).await.map_err(|e| e.to_string())
}

pub async fn start(
    daemon: &Daemon,
    settings: &Settings,
    request: TerminalStartRequest,
) -> Result<TerminalSession, String> {
    let palette = crate::themes::palette_in_force(settings)?;
    let mut resolved = resolve_terminal(settings, request, &crate::programs::login_shell());
    crate::execution::prepare_terminal(&resolved.terminal)?;
    resolved.spawn.cols = 120;
    resolved.spawn.rows = 40;
    resolved.terminal.id = spawn_headless(daemon, resolved.spawn, &palette).await?;
    Ok(resolved.terminal)
}

/// What a line of a terminal's output is waited for to hold.
#[derive(Debug)]
pub enum Pattern {
    /// Found anywhere in the line, as it is written.
    Text(String),
    Regex(regex::Regex),
}

impl Pattern {
    pub fn matches(&self, line: &str) -> bool {
        match self {
            Self::Text(text) => line.contains(text.as_str()),
            Self::Regex(regex) => regex.is_match(line),
        }
    }
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => a == b,
            (Self::Regex(a), Self::Regex(b)) => a.as_str() == b.as_str(),
            _ => false,
        }
    }
}

impl Eq for Pattern {}

const WAIT_TIMEOUT: Duration = Duration::from_secs(60);
const WAIT_EVERY: Duration = Duration::from_millis(200);
/// How much of the screen a timed-out wait shows.
const WAIT_TAIL: usize = 10;

#[derive(Debug, PartialEq, Eq)]
struct Wait {
    resource: TerminalResourceId,
    pattern: Pattern,
    timeout: Duration,
    /// Only output that was not there when the wait began counts.
    new: bool,
}

/// The lines of `now` that are not the same at their place in `baseline`,
/// every line when there is none. A line is placed by its index from the
/// oldest line kept, so text that scrolls off keeps its place, an empty row
/// written into is fresh, and a line that grows is fresh as a whole.
fn fresh<'a>(
    baseline: Option<&'a [String]>,
    now: &'a [String],
) -> impl Iterator<Item = &'a str> + 'a {
    now.iter().enumerate().filter_map(move |(at, line)| {
        let was = baseline.map(|b| b.get(at));
        (was != Some(Some(line))).then_some(line.as_str())
    })
}

/// Wait up to `timeout` for a line of the terminal `resource`'s output, in
/// its screen or the lines scrolled off it, to match `pattern`, and say
/// which. With `new`, only lines written after the wait began count.
pub async fn wait(
    daemon: &Daemon,
    resource: TerminalResourceId,
    pattern: &Pattern,
    timeout: Duration,
    new: bool,
) -> Result<String, String> {
    let terminal = find(daemon, resource).await?;
    let read = || async {
        daemon.kept(terminal.id).await.map_err(|_| {
            format!("the terminal {resource} ended before a line of its output matched")
        })
    };
    let baseline = match new {
        true => Some(read().await?),
        false => None,
    };
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let now = read().await?;
        if let Some(line) = fresh(baseline.as_deref(), &now).find(|l| pattern.matches(l)) {
            return Ok(line.to_string());
        }
        if tokio::time::Instant::now() + WAIT_EVERY > deadline {
            let mut tail: Vec<_> = now.iter().map(String::as_str).collect();
            while tail.last().is_some_and(|line| line.is_empty()) {
                tail.pop();
            }
            let tail = &tail[tail.len().saturating_sub(WAIT_TAIL)..];
            return Err(format!(
                "no line of the terminal's output matched in {}s; its screen ends with:\n{}",
                timeout.as_secs(),
                tail.join("\n")
            ));
        }
        tokio::time::sleep(WAIT_EVERY).await;
    }
}

/// How long `tsumugi <args>` may wait for a terminal's output, when it is a
/// wait.
pub fn waits_for(args: &[String]) -> Option<Duration> {
    match args.split_first() {
        Some((terminal, rest)) if terminal == "terminal" => match parse(rest)?.0 {
            Operation::Wait(wait) => Some(wait.timeout),
            _ => None,
        },
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Filter {
    Name(String),
    Title(String),
    Dir(PathBuf),
    Program(TerminalProgram),
    Running(bool),
}

impl Filter {
    fn parse(pair: &str) -> Option<Self> {
        let (key, value) = pair.split_once(':')?;
        if value.is_empty() {
            return None;
        }
        Some(match key {
            "name" => Self::Name(value.into()),
            "title" => Self::Title(value.into()),
            "dir" => Self::Dir(value.into()),
            "program" => Self::Program(sessions::program_of(value)?),
            "state" if value == "running" || value == "exited" => Self::Running(value == "running"),
            _ => return None,
        })
    }

    fn matches(&self, row: &Listed) -> bool {
        let t = &row.terminal;
        match self {
            Self::Name(s) => t.name.contains(s),
            Self::Title(s) => row.title.as_ref().is_some_and(|title| title.contains(s)),
            Self::Dir(dir) => t.cwd.starts_with(dir),
            Self::Program(program) => t.program == *program,
            Self::Running(running) => t.running() == *running,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Operation {
    List(Vec<Filter>),
    Screen(TerminalResourceId, Capture, bool),
    Rename(TerminalResourceId, Option<String>),
    Move(TerminalResourceId, bool),
    Wait(Wait),
    Input(TerminalResourceId, Vec<Input>),
    Stop(TerminalResourceId),
    Layout(TerminalResourceId, LayoutAction),
    Start {
        program: TerminalProgram,
        dir: Option<PathBuf>,
        name: Option<String>,
        command: Vec<String>,
        /// Only listed, never opened in a window.
        background: bool,
        floating: bool,
        opener: Option<SessionId>,
        split: Option<(SplitDirection, Option<String>)>,
    },
}

/// A key written as the keys file writes it, as the window sends it; `None`
/// for one that never reaches a program.
fn key(text: &str) -> Option<Input> {
    let key = tsumugi_core::keymap::Chord::parse(text).ok()?.key();
    (!key.meta).then_some(Input::Key(key))
}

fn parse(args: &[String]) -> Option<(Operation, bool)> {
    let (command, rest) = args.split_first()?;
    if !HELP.accepts(command) {
        return None;
    }
    let mut json = false;
    let mut resource = None;
    let mut program = TerminalProgram::Shell;
    let mut dir = None;
    let mut name = None;
    let mut input = Vec::new();
    let mut argv = None;
    let mut background = false;
    let mut floating = false;
    let mut split = None;
    let mut beside = None;
    let mut on = None;
    let mut preset = None;
    let mut focus = false;
    let mut clear = false;
    let mut filters = Vec::new();
    let mut source = None;
    let mut ansi = false;
    let mut opener = None;
    let mut pattern = None;
    let mut timeout = None;
    let mut new = false;
    let mut rest = rest.iter().peekable();
    while let Some(flag) = rest.next() {
        match (command.as_str(), flag.as_str()) {
            (_, "--json") if !json => json = true,
            ("list", "--match") => filters.push(Filter::parse(rest.next()?)?),
            ("screen", "--scrollback") if source.is_none() => source = Some(Capture::Scrollback),
            ("screen", "--last-output") if source.is_none() => source = Some(Capture::LastOutput),
            ("screen", "--ansi") if !ansi => ansi = true,
            ("rename", "--clear") if name.is_none() && !clear => clear = true,
            ("rename", "--name") if name.is_none() && !clear => {
                name = Some(rest.next().filter(|n| !n.trim().is_empty())?.clone());
            }
            ("start", "--floating") if !floating => floating = true,
            ("show", "--focus") if !focus => focus = true,
            ("zoom", value @ ("on" | "off")) if on.is_none() => on = Some(value == "on"),
            ("layout", value) if !value.starts_with("--") && preset.is_none() => {
                preset = Some(match value {
                    "tall" => LayoutPreset::Tall,
                    "fat" => LayoutPreset::Fat,
                    "grid" => LayoutPreset::Grid,
                    "equal" => LayoutPreset::Equal,
                    _ => return None,
                });
            }
            ("start", "--split") if split.is_none() => {
                split = Some(match rest.next()?.as_str() {
                    "right" => SplitDirection::Right,
                    "down" => SplitDirection::Down,
                    _ => return None,
                });
            }
            ("start", "--beside") if beside.is_none() => {
                let id = rest.next()?;
                if id.parse::<SessionId>().is_err()
                    && id.parse::<tsumugi_model::SessionCode>().is_err()
                {
                    return None;
                }
                beside = Some(id.clone());
            }
            (
                "show" | "zoom" | "layout" | "screen" | "stop" | "input" | "wait" | "rename"
                | "float" | "dock",
                "--terminal",
            ) if resource.is_none() => resource = Some(rest.next()?.parse().ok()?),
            ("wait", "--text") if pattern.is_none() => {
                pattern = Some(Pattern::Text(rest.next()?.clone()))
            }
            ("wait", "--regex") if pattern.is_none() => {
                pattern = Some(Pattern::Regex(regex::Regex::new(rest.next()?).ok()?))
            }
            ("wait", "--timeout") if timeout.is_none() => {
                let secs = rest.next()?.parse::<u64>().ok().filter(|s| *s > 0)?;
                timeout = Some(Duration::from_secs(secs));
            }
            ("wait", "--new") if !new => new = true,
            ("input", "--text") => input.push(Input::Text(rest.next()?.clone())),
            ("input", "--paste") => input.push(Input::Paste(rest.next()?.clone())),
            ("input", "--keys") => {
                let mut any = false;
                while let Some(k) = rest.next_if(|k| !k.starts_with("--")) {
                    input.push(key(k)?);
                    any = true;
                }
                if !any {
                    return None;
                }
            }
            ("start", "--program") => {
                program = sessions::program_of(rest.next()?)?;
            }
            ("start", "--dir") if dir.is_none() => dir = Some(rest.next()?.into()),
            ("start", "--name") if name.is_none() => name = Some(rest.next()?.clone()),
            ("start", "--background") if !background => background = true,
            ("start", "--opener") if opener.is_none() => opener = Some(rest.next()?.parse().ok()?),
            ("start", "--") => {
                argv = Some(rest.by_ref().cloned().collect::<Vec<_>>());
            }
            _ => return None,
        }
    }
    let operation = match command.as_str() {
        "show" => Operation::Layout(resource?, LayoutAction::Show { focus }),
        "zoom" => Operation::Layout(resource?, LayoutAction::Zoom { on: on? }),
        "layout" => Operation::Layout(resource?, LayoutAction::Arrange { preset: preset? }),
        "list" => Operation::List(filters),
        "screen" => Operation::Screen(resource?, source.unwrap_or(Capture::Visible), ansi),
        "rename" if clear || name.is_some() => Operation::Rename(resource?, name),
        "float" | "dock" => Operation::Move(resource?, command == "float"),
        "wait" => Operation::Wait(Wait {
            resource: resource?,
            pattern: pattern?,
            timeout: timeout.unwrap_or(WAIT_TIMEOUT),
            new,
        }),
        "input" if !input.is_empty() => Operation::Input(resource?, input),
        "stop" => Operation::Stop(resource?),
        "start"
            if !floating
                || (program == TerminalProgram::Shell && !background && opener.is_none()) =>
        {
            if (split.is_some() && (floating || background))
                || (beside.is_some() && split.is_none())
            {
                return None;
            }
            let command = match (program, argv) {
                (TerminalProgram::Command, Some(argv)) if !argv.is_empty() => argv,
                (TerminalProgram::Command, _) | (_, Some(_)) => return None,
                (_, None) => Vec::new(),
            };
            Operation::Start {
                program,
                dir,
                name,
                command,
                background,
                floating,
                split: split.map(|direction| (direction, beside)),
                opener,
            }
        }
        _ => return None,
    };
    Some((operation, json))
}

pub use tsumugi_model::base_name;

// The command's stdout is itself a JSON string in the work host reply.
// Leave room for the reply envelope and request identifiers.
const SCREEN_LIMIT: usize = tsumugi_protocol::client::MAX_FRAME - 4096;

fn render_screen(t: &TerminalSession, lines: &[String], json: bool, limit: usize) -> String {
    let mut remaining = limit.saturating_sub(160);
    let mut first = lines.len();
    for line in lines.iter().rev() {
        let encoded = serde_json::to_string(line).expect("a string");
        let cost = if json {
            // The second encoding adds two enclosing quotes absent from each
            // array element on the wire, and a comma costs one byte.
            serde_json::to_string(&encoded).expect("a string").len() - 1
        } else {
            encoded.len()
        };
        let Some(left) = remaining.checked_sub(cost) else {
            break;
        };
        remaining = left;
        first -= 1;
    }
    let lines = &lines[first..];
    if json {
        let mut value =
            serde_json::json!({"resource_id":t.resource_id,"lines":lines,"exit":t.exit});
        if first > 0 {
            value["truncated"] = true.into();
        }
        value.to_string()
    } else if first > 0 {
        format!("[earlier lines truncated]\n{}", lines.join("\n"))
    } else {
        lines.join("\n")
    }
}

fn changed(resource: TerminalResourceId, json: bool) -> String {
    if json {
        serde_json::json!({"resource_id":resource}).to_string()
    } else {
        resource.to_string()
    }
}

fn anchor(watched: &Watched, id: &str) -> Result<LayoutPane, String> {
    let host = watched.host();
    let tree = host.work().tree();
    if let Some(t) = tree
        .terminals()
        .iter()
        .find(|t| Some(t.resource_id) == id.parse().ok())
    {
        if t.floating {
            return Err("cannot split beside a floating terminal".into());
        }
        return Ok(LayoutPane::Terminal(t.resource_id));
    }
    let delegation = id.parse::<SessionId>().ok();
    tree.sessions()
        .iter()
        .find(|s| {
            (delegation.is_some() && s.delegation == delegation)
                || s.code.as_ref().is_some_and(|code| code.as_str() == id)
        })
        .map(|s| LayoutPane::Session(s.id.clone()))
        .ok_or_else(|| format!("no terminal or session {id}"))
}

async fn layout(
    watched: &Watched,
    terminal: TerminalResourceId,
    action: LayoutAction,
) -> Result<(), String> {
    let (relay, window) = {
        let host = watched.host();
        let target = match &action {
            LayoutAction::Split { beside, .. } => beside.clone(),
            _ => Some(LayoutPane::Terminal(terminal)),
        };
        let tree = host.work().tree();
        let window = host.layout_window(|s| match &target {
            Some(LayoutPane::Session(id)) => {
                s.session.as_ref() == Some(id)
                    || s.conversations.contains(id)
                    || s.questions.contains(id)
            }
            Some(LayoutPane::Terminal(id)) => tree
                .terminals()
                .iter()
                .any(|t| t.resource_id == *id && s.terminals.contains(&t.id)),
            None => false,
        })?;
        (host.layout.clone(), window)
    };
    relay
        .dispatch(
            window,
            |call| {
                watched.tell(
                    window,
                    Event::Layout {
                        call,
                        terminal,
                        action,
                    },
                )
            },
            LAYOUT_WAIT,
        )
        .await?
}

async fn execute(
    watched: Option<&Watched>,
    daemon: &Daemon,
    operation: Operation,
    warning: &mut String,
    json: bool,
    cwd: &std::path::Path,
) -> Result<String, String> {
    match operation {
        Operation::Layout(resource, action) => {
            layout(
                watched.ok_or("no desktop window is open")?,
                resource,
                action,
            )
            .await?;
            Ok(changed(resource, json))
        }
        Operation::List(mut filters) => {
            for filter in &mut filters {
                if let Filter::Dir(dir) = filter {
                    let path = cwd.join(&*dir);
                    *dir = tsumugi_sys::fs::canonicalize(&path).unwrap_or(path);
                }
            }
            let mut terminals = listed(daemon).await?;
            terminals.retain(|row| filters.iter().all(|f| f.matches(row)));
            if json {
                serde_json::to_string(&terminals).map_err(|e| e.to_string())
            } else {
                Ok(terminals
                    .iter()
                    .map(|row| {
                        let t = &row.terminal;
                        format!("{}\t{}", t.resource_id, t.name)
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
        }
        Operation::Screen(resource, source, ansi) => {
            let terminal = find(daemon, resource).await?;
            let lines = capture(daemon, terminal.id, source, ansi).await?;
            Ok(render_screen(&terminal, &lines, json, SCREEN_LIMIT))
        }
        Operation::Rename(resource, name) => {
            let watched = watched.ok_or("renaming a terminal requires a running work host")?;
            let terminal = find(daemon, resource).await?;
            crate::jobs::rename_terminal(watched, terminal.id, name).await?;
            Ok(changed(resource, json))
        }
        Operation::Move(resource, floating) => {
            let watched = watched.ok_or("moving a shell requires a running work host")?;
            let terminal = find(daemon, resource).await?;
            match crate::jobs::move_shell(watched, terminal.id, floating).await {
                Answer::Done => Ok(changed(resource, json)),
                Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
                _ => Err("unexpected reply to moving a shell".into()),
            }
        }
        Operation::Wait(Wait {
            resource,
            pattern,
            timeout,
            new,
        }) => {
            let line = wait(daemon, resource, &pattern, timeout, new).await?;
            if json {
                Ok(serde_json::json!({"resource_id": resource, "line": line}).to_string())
            } else {
                Ok(line)
            }
        }
        Operation::Input(resource, sent) => {
            input(daemon, resource, &sent).await?;
            Ok(if json {
                serde_json::json!({"resource_id": resource, "sent": true}).to_string()
            } else {
                resource.to_string()
            })
        }
        Operation::Stop(resource) => {
            stop(daemon, resource).await?;
            Ok(if json {
                serde_json::json!({"resource_id": resource, "stopped": true}).to_string()
            } else {
                resource.to_string()
            })
        }
        Operation::Start {
            program,
            dir,
            name,
            command,
            background,
            floating,
            opener,
            split,
        } => {
            let placement = if let Some((direction, beside)) = split {
                let id = beside.or_else(|| opener.map(|id| id.to_string()));
                let beside = match (watched, id) {
                    (Some(watched), Some(id)) if watched.host().command_window().is_some() => {
                        Some(anchor(watched, &id)?)
                    }
                    _ => None,
                };
                Some(LayoutAction::Split { direction, beside })
            } else {
                None
            };
            if floating && watched.is_none() {
                return Err("starting a floating shell requires a running work host".into());
            }
            let settings = crate::settings::current();
            let directory = match dir {
                Some(path) => cwd.join(path),
                None if floating => settings.floating_dir(&crate::paths::home()),
                None => cwd.to_owned(),
            };
            let cwd = tsumugi_sys::fs::canonicalize(directory).map_err(|e| e.to_string())?;
            if !cwd.is_dir() {
                return Err("the terminal directory is not a folder".into());
            }
            let taken: Vec<_> = list(daemon)
                .await?
                .into_iter()
                .filter(|t| t.cwd == cwd)
                .map(|t| t.name)
                .collect();
            let names: Vec<_> = taken.iter().map(String::as_str).collect();
            let name_given = name.is_some();
            let base = name.unwrap_or_else(|| base_name(program, &command));
            let name = crate::content::fresh_name(&base, &names);
            let terminal = start(
                daemon,
                &settings,
                TerminalStartRequest {
                    name_given,
                    floating,
                    name,
                    cwd,
                    program,
                    // Not `agent_env`: a terminal keeps the user's own editor.
                    env: crate::daemon::terminal_env(),
                    file: None,
                    command,
                    diff: None,
                    line: None,
                    opener,
                    show: !background && !floating && placement.is_none(),
                    restored_from: None,
                },
            )
            .await?;
            if watched.is_some() {
                crate::asks::keep_terminal(&terminal).await;
            }
            announced(watched, &terminal, placement, json, warning).await
        }
    }
}

async fn announced(
    watched: Option<&Watched>,
    terminal: &TerminalSession,
    placement: Option<LayoutAction>,
    json: bool,
    warning: &mut String,
) -> Result<String, String> {
    if let Some(watched) = watched {
        watched.terminal_opened(terminal.clone());
    }
    let mut placed = None;
    if let Some(action) = placement {
        let result = match watched {
            Some(watched) => layout(watched, terminal.resource_id, action).await,
            None => Err("no desktop window is open".into()),
        };
        placed = Some(result.is_ok());
        if let Err(error) = result {
            *warning = format!("terminal started but could not be placed: {error}");
        }
    }
    if json {
        let mut value = serde_json::to_value(terminal).map_err(|e| e.to_string())?;
        if let Some(placed) = placed {
            value["placed"] = placed.into();
        }
        Ok(value.to_string())
    } else {
        Ok(terminal.resource_id.to_string())
    }
}

const LAYOUT_WAIT: Duration = Duration::from_secs(3);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

crate::cli::help::operations! {
    USAGE, "terminal", "Use the terminal ID returned by start or list. Unknown IDs are refused.",
    ("start",
     "Open a shell, Neovim or a command. Split beside a session or terminal with --beside.",
     "[--program shell|neovim] [--dir PATH] [--name NAME] [--background | --floating (shell only) | --split right|down [--beside ID]] [--json] | start --program command [--dir PATH] [--name NAME] [--background | --split right|down [--beside ID]] [--json] -- PROGRAM [ARGS...]",
     "a command lacks argv after --, a non-shell floats, or split conflicts with background or floating."),
    ("list",
     "Filter terminals by name, title, dir, program or state (running or exited).",
     "[--match KEY:VALUE]... [--json]",
     "a match key is unknown or its value is empty."),
    ("rename",
     "Set a display name or clear it.",
     "--terminal ID (--name NAME | --clear) [--json]",
     "the name is blank or both options are given."),
    ("float",
     "Move a shell into a floating window.",
     "--terminal ID [--json]",
     "the target is not a shell."),
    ("dock",
     "Return a floating shell to the layout.",
     "--terminal ID [--json]",
     "the target is not a shell."),
    ("input",
     "Send text, pasted text or key chords in order.",
     "--terminal ID [--text TEXT | --paste TEXT | --keys KEY...]... [--json]",
     "no input is given or a key is invalid."),
    ("screen",
     "Read the viewport, scrollback or last output. Preserve colours with --ansi.",
     "--terminal ID [--scrollback | --last-output] [--ansi] [--json]",
     "both scrollback and last output are requested."),
    ("wait",
     "Wait for text or a regex. Use --new to ignore an earlier match.",
     "--terminal ID (--text TEXT | --regex REGEX) [--timeout SECS] [--new] [--json]",
     "the regex is invalid, timeout is not positive or both patterns are given."),
    ("stop",
     "Stop the terminal when finished with its program.",
     "--terminal ID [--json]",
     "the ID is missing or unknown."),
    ("show",
     "Reveal a terminal in the layout, optionally taking focus.",
     "--terminal ID [--focus] [--json]",
     "an agent asks for focus."),
    ("zoom",
     "Turn zoom on or off for the target pane.",
     "--terminal ID on|off [--json]",
     "the switch is missing or unknown."),
    ("layout",
     "Arrange the target layout using a preset.",
     "--terminal ID tall|fat|grid|equal [--json]",
     "the preset is missing or unknown."),
}

/// What a refused `tsumugi terminal <args>` prints: the usage, after the
/// reason when the reason is a `--regex` that does not compile, which the
/// usage alone cannot show.
fn refusal(args: &[String]) -> String {
    let wait = args.first().is_some_and(|operation| operation == "wait");
    let reason = args
        .windows(2)
        .filter(|pair| wait && pair[0] == "--regex")
        .find_map(|pair| regex::Regex::new(&pair[1]).err().map(|e| (&pair[1], e)));
    match reason {
        Some((regex, error)) => format!("--regex {regex}: {error}\n{USAGE}"),
        None => USAGE.into(),
    }
}

/// `tsumugi terminal <args>`, run by the work host. Returns the process exit
/// code.
pub fn cli(args: &[String]) -> i32 {
    match asked_as(args, opener) {
        Ok(ask) => crate::work_host::run_command(ask, None),
        Err(code) => code,
    }
}

/// What `tsumugi terminal <args>` asks the work host, naming the session it
/// runs in, by `opener`, for a terminal to be opened beside it; or the exit
/// code it ends with, having said why. Only the command names that session.
fn asked_as(
    args: &[String],
    opener: impl FnOnce() -> Result<Option<String>, String>,
) -> Result<Vec<String>, i32> {
    let Some((operation, _)) = parse(args) else {
        eprintln!("{}", refusal(args));
        return Err(2);
    };
    let named = match operation {
        Operation::Layout(_, LayoutAction::Show { focus: true }) => match opener() {
            Ok(None) => Vec::new(),
            result => {
                eprintln!(
                    "tsumugi: {}",
                    result
                        .err()
                        .unwrap_or_else(|| "an agent cannot use --focus".into())
                );
                return Err(2);
            }
        },
        Operation::Start {
            opener: Some(_), ..
        } => {
            eprintln!("{USAGE}");
            return Err(2);
        }
        Operation::Start {
            background: false,
            floating: false,
            ..
        } => match opener() {
            Ok(Some(id)) => vec!["--opener".to_string(), id],
            Ok(None) => Vec::new(),
            Err(error) => {
                eprintln!("tsumugi: {error}");
                return Err(2);
            }
        },
        _ => Vec::new(),
    };
    let (command, rest) = args.split_first().expect("parsed");
    Ok(["terminal".to_string(), command.clone()]
        .into_iter()
        .chain(named)
        .chain(rest.iter().cloned())
        .collect())
}

/// The session this runs in, by Tsumugi's record of it, as the session's own
/// credential tells the work host; none outside a session Tsumugi runs.
fn opener() -> Result<Option<String>, String> {
    use crate::delegation::launch::{ROOT_ENV, TOKEN_ENV};
    use crate::delegation::protocol::{Caller, Command, ask_for};
    let (Ok(credential), Ok(root)) = (std::env::var(TOKEN_ENV), std::env::var(ROOT_ENV)) else {
        return Ok(None);
    };
    let caller: Caller = crate::cli::block_on(ask_for(
        std::path::Path::new(&root),
        &credential,
        Command::Context,
        None,
    ))
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    Ok(Some(caller.id.to_string()))
}

/// `tsumugi terminal <args>` as the work host runs it for a command run in
/// `cwd`: what it prints, or why it failed, with its exit code.
pub(crate) async fn run(
    watched: Option<&Watched>,
    args: &[String],
    cwd: &std::path::Path,
) -> Answer {
    use crate::command::Output;
    let Some((operation, json)) = parse(args) else {
        return Output {
            wrote: Err(refusal(args)),
            code: 2,
            effects_possible: false,
        }
        .answer(crate::remote::active());
    };
    let effects_possible = matches!(
        operation,
        Operation::Rename(..)
            | Operation::Layout(..)
            | Operation::Move(..)
            | Operation::Input(..)
            | Operation::Stop(..)
            | Operation::Start { .. }
    );
    let limit = COMMAND_TIMEOUT
        + match &operation {
            Operation::Wait(wait) => wait.timeout,
            Operation::Start { split: Some(_), .. } => LAYOUT_WAIT,
            _ => Duration::ZERO,
        };
    let mut warning = String::new();
    let done = tokio::time::timeout(
        limit,
        execute(
            watched,
            &crate::daemon::daemon(),
            operation,
            &mut warning,
            json,
            cwd,
        ),
    )
    .await
    .unwrap_or_else(|_| {
        Err("the terminal command timed out; a requested change may have completed".into())
    });
    reply(done, warning, effects_possible)
}

fn reply(done: Result<String, String>, warning: String, effects_possible: bool) -> Answer {
    match done {
        Ok(stdout) => Answer::Ran {
            stdout,
            stderr: warning,
            code: 0,
        },
        Err(text) => crate::command::Output {
            wrote: Err(text),
            code: 1,
            effects_possible,
        }
        .answer(crate::remote::active()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_term::Key;

    #[test]
    fn cli_help_matches_the_parser() {
        let id = TerminalResourceId::new().to_string();
        HELP.check_examples(
            &[
                "start",
                "show --terminal ID",
                "zoom --terminal ID on",
                "layout --terminal ID grid",
                "list",
                "rename --terminal ID --clear",
                "float --terminal ID",
                "dock --terminal ID",
                "input --terminal ID --text hi",
                "screen --terminal ID",
                "stop --terminal ID",
                "wait --terminal ID --text ready",
            ],
            |args| {
                let words: Vec<_> = args.iter().map(|word| word.replace("ID", &id)).collect();
                parse(&words).is_some()
            },
        );
    }

    #[test]
    fn cli_help_leaves_the_program_and_editor_arguments_alone() {
        let words = args(&[
            "terminal",
            "start",
            "--program",
            "command",
            "--",
            "tool",
            "--help",
        ]);
        assert!(crate::cli::help(&words).is_none());
        let Some((Operation::Start { command, .. }, _)) = parse(&words[1..]) else {
            panic!()
        };
        assert_eq!(command, ["tool", "--help"]);
        assert!(crate::cli::help(&args(&["editor", "--help"])).is_none());
        let typed = ["terminal", "input", "--terminal", "ID", "--text", "--help"];
        assert!(crate::cli::help(&args(&typed)).is_none());
    }

    #[test]
    fn screen_and_stop_address_a_resource_and_never_guess_from_a_name_or_cwd() {
        let id = TerminalResourceId::new();
        let args = [
            "screen".into(),
            "--terminal".into(),
            id.to_string(),
            "--json".into(),
        ];
        assert_eq!(
            parse(&args),
            Some((Operation::Screen(id, Capture::Visible, false), true))
        );
        assert_eq!(parse(&["screen".into(), "server".into()]), None);
        assert_eq!(parse(&["stop".into()]), None);
    }

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[tokio::test]
    async fn split_announces_the_terminal_before_asking_for_placement() {
        use crate::work::{Host, WindowId};
        use std::sync::{Arc, Mutex};
        use tsumugi_protocol::{Request, Sight, WINDOW_LAYOUT};
        let mut host = Host::default();
        let window = WindowId(1);
        host.handle(
            window,
            Request::Hello {
                versions: vec![WINDOW_LAYOUT],
            },
        );
        host.handle(
            window,
            Request::Watch(Box::new(Sight {
                carries: true,
                ..Default::default()
            })),
        );
        let relay = host.layout.clone();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sent = events.clone();
        let watched = Watched::new(
            Arc::new(Mutex::new(host)),
            Arc::new(move |to, event| {
                assert_eq!(to, window);
                if let Event::Layout { call, .. } = &event {
                    assert!(relay.answered(*call, Ok(())));
                }
                sent.lock().unwrap().push(event);
            }),
        );
        let terminal = tsumugi_model::testing::shell(5, "/r");
        let action = LayoutAction::Split {
            direction: SplitDirection::Right,
            beside: None,
        };
        let mut warning = String::new();
        let out = announced(Some(&watched), &terminal, Some(action), true, &mut warning)
            .await
            .unwrap();
        assert!(warning.is_empty());
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["placed"],
            true
        );
        let sent = events.lock().unwrap();
        assert!(
            matches!(sent.as_slice(), [Event::Patch(_), Event::Layout { terminal: id, .. }] if *id == terminal.resource_id)
        );
    }

    #[tokio::test]
    async fn split_without_a_window_reports_the_resource_and_a_warning() {
        let terminal = tsumugi_model::testing::shell(5, "/r");
        let action = LayoutAction::Split {
            direction: SplitDirection::Down,
            beside: None,
        };
        let mut warning = String::new();
        let out = announced(None, &terminal, Some(action), true, &mut warning).await;
        let Answer::Ran {
            stdout,
            stderr,
            code: 0,
        } = reply(out, warning, true)
        else {
            panic!()
        };
        assert!(stderr.contains("window"));
        let value: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(value["resource_id"], terminal.resource_id.to_string());
        assert_eq!(value["placed"], false);
    }

    #[test]
    fn layout_is_explicit_and_an_agent_cannot_take_the_keys() {
        let id = TerminalResourceId::new().to_string();
        for words in [
            &["start", "--split", "down", "--beside", &id][..],
            &["start", "--split", "right"],
            &["show", "--terminal", &id],
            &["zoom", "--terminal", &id, "off"],
            &["layout", "--terminal", &id, "equal"],
        ] {
            assert!(parse(&args(words)).is_some());
        }
        for words in [
            &["start", "--beside", &id][..],
            &["start", "--split", "right", "--floating"],
            &["start", "--split", "down", "--background"],
            &["zoom", "--terminal", &id, "toggle"],
            &["layout", "--terminal", &id],
        ] {
            assert!(parse(&args(words)).is_none());
        }
        let focus = args(&["show", "--terminal", &id, "--focus"]);
        assert!(asked_as(&focus, || Ok(Some(SessionId::new().to_string()))).is_err());
        assert!(asked_as(&focus, || Ok(None)).is_ok());
    }

    #[test]
    fn terminal_controls_require_an_unambiguous_target_and_mode() {
        let id = TerminalResourceId::new().to_string();
        for words in [
            &["rename", "--terminal", &id, "--clear", "--name", "x"][..],
            &["rename", "--terminal", &id],
            &["rename", "--terminal", &id, "--name", " "],
            &["float"],
            &["dock", "--terminal", &id, "--name", "x"],
            &["start", "--floating", "--program", "neovim"],
            &["start", "--floating", "--background"],
            &["screen", "--terminal", &id, "--scrollback", "--last-output"],
            &["list", "--match", "state:unknown"],
            &["list", "--match", "unknown:x"],
        ] {
            assert_eq!(parse(&args(words)), None, "{words:?}");
        }
        assert!(asked_as(&args(&["start", "--floating"]), || panic!()).is_ok());
    }

    #[test]
    fn matches_compose_and_directories_end_at_component_boundaries() {
        let (Operation::List(filters), _) = parse(&args(&[
            "list",
            "--match",
            "name:pi",
            "--match",
            "dir:src",
            "--match",
            "title:a:b",
            "--match",
            "program:shell",
            "--match",
            "state:running",
        ]))
        .unwrap() else {
            panic!()
        };
        let mut row = Listed {
            terminal: TerminalSession {
                name: "api".into(),
                cwd: "src/api".into(),
                ..Default::default()
            },
            title: Some("a:b!".into()),
        };
        assert_eq!(filters.len(), 5);
        assert!(filters.iter().all(|f| f.matches(&row)));
        row.terminal.cwd = "src2".into();
        assert!(!filters.iter().all(|f| f.matches(&row)));
    }

    #[test]
    fn oversized_captures_keep_the_tail_even_after_json_escaping() {
        let lines = vec!["\x1b".repeat(300), "last".into()];
        for json in [true, false] {
            let reply = render_screen(&TerminalSession::default(), &lines, json, 256);
            assert!(serde_json::to_string(&reply).unwrap().len() <= 256);
            assert!(reply.contains("truncated") && reply.contains("last"));
        }
    }

    fn waiting(words: &[&str]) -> Option<Wait> {
        match parse(&args(words))?.0 {
            Operation::Wait(wait) => Some(wait),
            _ => None,
        }
    }

    #[test]
    fn wait_takes_a_text_or_a_regex_and_waits_a_minute_over_everything_unless_told() {
        let id = TerminalResourceId::new();
        let id_text = id.to_string();
        assert_eq!(
            parse(&args(&["wait", "--terminal", &id_text, "--text", "ready"])),
            Some((
                Operation::Wait(Wait {
                    resource: id,
                    pattern: Pattern::Text("ready".into()),
                    timeout: Duration::from_secs(60),
                    new: false,
                }),
                false
            ))
        );
        let told = waiting(&[
            "wait",
            "--terminal",
            &id_text,
            "--regex",
            "listening on :[0-9]+",
            "--timeout",
            "5",
            "--new",
            "--json",
        ])
        .unwrap();
        assert_eq!(told.timeout, Duration::from_secs(5));
        assert!(told.new);
        assert!(told.pattern.matches("server listening on :8080"));
        assert!(!told.pattern.matches("server listening on :http"));
    }

    #[test]
    fn a_refusal_says_why_a_regex_does_not_compile_before_the_usage() {
        let refused = refusal(&args(&["wait", "--terminal", "x", "--regex", "("]));
        assert!(refused.starts_with("--regex (: "), "{refused}");
        assert!(refused.ends_with(USAGE), "{refused}");
        assert_eq!(refusal(&args(&["wait", "--text", "("])), USAGE);
        assert_eq!(refusal(&args(&["screen"])), USAGE);
    }

    #[test]
    fn wait_refuses_what_says_no_single_pattern_or_no_positive_timeout() {
        let id = TerminalResourceId::new().to_string();
        let wait = |rest: &[&str]| {
            let mut words = vec!["wait", "--terminal", &id];
            words.extend(rest);
            waiting(&words)
        };
        assert!(wait(&["--text", "a"]).is_some());
        assert!(wait(&[]).is_none());
        assert!(wait(&["--text", "a", "--regex", "b"]).is_none());
        assert!(wait(&["--text", "a", "--text", "b"]).is_none());
        assert!(wait(&["--regex", "("]).is_none());
        assert!(wait(&["--text", "a", "--timeout", "0"]).is_none());
        assert!(wait(&["--text", "a", "--timeout", "soon"]).is_none());
        assert!(wait(&["--text", "a", "--new", "--new"]).is_none());
        assert!(waiting(&["wait", "--text", "a"]).is_none());
    }

    #[test]
    fn only_a_wait_is_given_longer_than_a_command_and_as_long_as_it_waits() {
        let id = TerminalResourceId::new().to_string();
        assert_eq!(
            waits_for(&args(&[
                "terminal",
                "wait",
                "--terminal",
                &id,
                "--text",
                "a",
                "--timeout",
                "300"
            ])),
            Some(Duration::from_secs(300))
        );
        assert_eq!(
            waits_for(&args(&["terminal", "screen", "--terminal", &id])),
            None
        );
        assert_eq!(waits_for(&args(&["wait", "--terminal", &id])), None);
    }

    #[test]
    fn a_text_is_found_anywhere_in_a_line_as_it_is_written() {
        let text = Pattern::Text("a.b".into());
        assert!(text.matches("see a.b here"));
        assert!(!text.matches("see axb here"));
        assert!(!text.matches("A.B"));
    }

    #[test]
    fn only_lines_that_differ_from_the_baseline_at_their_place_are_fresh() {
        let lines = |words: &[&str]| args(words);
        type Case<'a> = (Option<&'a [&'a str]>, &'a [&'a str], &'a [&'a str]);
        let cases: &[Case] = &[
            (None, &["ready", ""], &["ready", ""]),
            (Some(&["ready", ""]), &["ready", ""], &[]),
            (Some(&["ready", ""]), &["ready", "ready"], &["ready"]),
            (Some(&["$ ru", ""]), &["$ run", ""], &["$ run"]),
            (Some(&["a", "b"]), &["a", "b", "ready"], &["ready"]),
            (Some(&["a", "b", "c"]), &["a"], &[]),
        ];
        for (baseline, now, want) in cases {
            let baseline = baseline.map(lines);
            let now = lines(now);
            assert_eq!(
                fresh(baseline.as_deref(), &now).collect::<Vec<_>>(),
                *want,
                "{baseline:?} -> {now:?}"
            );
        }
    }

    #[test]
    fn input_sends_text_pastes_and_keys_in_the_order_given() {
        let id = TerminalResourceId::new();
        let id_text = id.to_string();
        let parsed = parse(&args(&[
            "input",
            "--terminal",
            &id_text,
            "--text",
            "hi",
            "--keys",
            "Tab",
            "Shift+Tab",
            "Ctrl+g",
            "--paste",
            "a\nb",
            "--keys",
            "Enter",
            "--json",
        ]));
        assert_eq!(
            parsed,
            Some((
                Operation::Input(
                    id,
                    vec![
                        Input::Text("hi".into()),
                        Input::Key(Key::new("Tab")),
                        Input::Key(Key::new("Tab").shift()),
                        Input::Key(Key::new("g").ctrl()),
                        Input::Paste("a\nb".into()),
                        Input::Key(Key::new("Enter")),
                    ]
                ),
                true
            ))
        );
    }

    #[test]
    fn input_names_keys_as_the_keys_file_does_and_refuses_what_never_reaches_a_program() {
        let id = TerminalResourceId::new().to_string();
        let input = |rest: &[&str]| {
            let mut words = vec!["input", "--terminal", &id];
            words.extend(rest);
            parse(&args(&words))
        };
        assert!(input(&["--keys", "Escape", "Space", "G", "F5", "ArrowUp"]).is_some());
        assert_eq!(input(&["--keys", "Return"]), None);
        assert_eq!(input(&["--keys", "Cmd+c"]), None);
        assert_eq!(input(&["--keys"]), None);
        assert_eq!(input(&["--text"]), None);
        assert_eq!(input(&[]), None);
        assert_eq!(parse(&args(&["input", "--text", "hi"])), None);
    }

    #[test]
    fn a_command_terminal_takes_its_program_and_arguments_after_a_double_dash() {
        let parsed = parse(&args(&[
            "start",
            "--program",
            "command",
            "--dir",
            "/src",
            "--",
            "claude",
            "--debug",
        ]));
        assert_eq!(
            parsed,
            Some((
                Operation::Start {
                    program: TerminalProgram::Command,
                    dir: Some("/src".into()),
                    name: None,
                    command: args(&["claude", "--debug"]),
                    background: false,
                    floating: false,
                    split: None,
                    opener: None,
                },
                false
            ))
        );
        assert_eq!(parse(&args(&["start", "--program", "command"])), None);
        assert_eq!(parse(&args(&["start", "--program", "command", "--"])), None);
        assert_eq!(parse(&args(&["start", "--", "claude"])), None);
    }

    #[test]
    fn a_terminal_can_be_started_in_the_background_or_beside_the_session_that_started_it() {
        let opener = tsumugi_model::SessionId::new();
        let opener_text = opener.to_string();
        let started = |words: &[&str]| match parse(&args(words)) {
            Some((
                Operation::Start {
                    background, opener, ..
                },
                _,
            )) => Some((background, opener)),
            _ => None,
        };
        assert_eq!(
            started(&[
                "start",
                "--program",
                "command",
                "--background",
                "--",
                "sleep",
                "1"
            ]),
            Some((true, None))
        );
        assert_eq!(
            started(&["start", "--opener", &opener_text]),
            Some((false, Some(opener)))
        );
        assert_eq!(started(&["start"]), Some((false, None)));
        assert_eq!(started(&["start", "--background", "--background"]), None);
        assert_eq!(started(&["start", "--show"]), None);
        assert_eq!(parse(&args(&["screen", "--background"])), None);
    }

    #[test]
    fn only_the_command_names_the_session_a_terminal_opens_beside() {
        let opener = tsumugi_model::SessionId::new().to_string();
        let given = args(&["start", "--opener", &opener]);
        assert!(matches!(asked_as(&given, || unreachable!()), Err(2)));
        let asked = asked_as(&args(&["start", "--program", "command", "--", "x"]), || {
            Ok(Some(opener.clone()))
        });
        assert_eq!(
            asked.ok(),
            Some(args(&[
                "terminal",
                "start",
                "--opener",
                &opener,
                "--program",
                "command",
                "--",
                "x"
            ]))
        );
        let outside = asked_as(&args(&["start"]), || Ok(None));
        assert_eq!(outside.ok(), Some(args(&["terminal", "start"])));
        let background = asked_as(&args(&["start", "--background"]), || unreachable!());
        assert_eq!(
            background.ok(),
            Some(args(&["terminal", "start", "--background"]))
        );
        let refused = asked_as(&args(&["start"]), || Err("unreachable host".into()));
        assert!(matches!(refused, Err(2)));
        let plain = asked_as(&args(&["list"]), || unreachable!());
        assert_eq!(plain.ok(), Some(args(&["terminal", "list"])));
    }

    #[test]
    fn a_terminal_is_named_after_what_it_runs() {
        assert_eq!(base_name(TerminalProgram::Shell, &[]), "shell");
        assert_eq!(base_name(TerminalProgram::Neovim, &[]), "nvim");
        assert_eq!(
            base_name(
                TerminalProgram::Command,
                &args(&["/usr/local/bin/claude", "--debug"])
            ),
            "claude"
        );
    }
}
