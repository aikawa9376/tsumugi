//! `tsumugi session start`: start a session in the daemon from a command,
//! the user's own or that of a session handing work on.

use std::io::Read;
use std::path::PathBuf;

use tsumugi_model::time::now_ms;
use tsumugi_model::{AgentPermissions, CustomPermissions};
use tsumugi_term::Daemon;

use crate::delegation::budget::Limits;
use crate::scratch;
use crate::starting;

crate::cli::help::operations! {
    USAGE, "session", "Use a session code or ID to select an existing session.",
    ("start",
     "Launch an agent with a prompt after -- or from stdin. Supervision enables limits.",
     "[--dir <path>] [--worktree [--base <rev>]] [--name <name>] [--background] [--supervised [--max-turns <n>] [--max-tokens <n>] [--max-cost-usd <usd>]] [--permissions <default|read_only> | --permissions-file <path>] [--agent <claude|codex|pi|opencode|cursor|antigravity>] [--preset <name> | --tier <name>] [--profile <id>] [--model <model>] [--effort <level>] [-- <prompt>]",
     "the prompt is empty, --base lacks --worktree, limits lack supervision or a preset conflicts with agent, profile or model."),
    ("explain",
     "Explain a session state or interpret a saved screen with the named agent.",
     "<session> [--json] | --file <path> --agent <agent> [--json]",
     "a file lacks an agent or a session and file are both given."),
    ("auto-nudge",
     "Toggle reminders after idle minutes (default 10), up to a maximum (default 3).",
     "<session> (--on [--idle-minutes N] [--max N] | --off)",
     "counts are not positive or --off has extra options."),
}

/// What `tsumugi session start` was asked for.
#[derive(Debug, Default, PartialEq)]
struct Asked {
    dir: Option<PathBuf>,
    worktree: bool,
    base: Option<String>,
    name: Option<String>,
    permissions: AgentPermissions,
    permissions_file: Option<PathBuf>,
    agent: Option<tsumugi_model::Agent>,
    profile: Option<tsumugi_model::profile::ProfileId>,
    preset: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    /// Only listed, never opened in a window.
    background: bool,
    /// Reports to the session the command runs in, which supervises it.
    supervised: bool,
    limits: Limits,
    /// `None` when the prompt is to be read from standard input.
    prompt: Option<String>,
}

fn parse(args: &[String]) -> Option<Asked> {
    let mut asked = Asked::default();
    let mut rest = args.iter();
    let mut permissions_given = false;
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--dir" => asked.dir = Some(rest.next()?.into()),
            "--worktree" => asked.worktree = true,
            "--base" => asked.base = Some(rest.next()?.clone()),
            "--name" => asked.name = Some(rest.next()?.clone()),
            "--background" => asked.background = true,
            "--supervised" => asked.supervised = true,
            "--max-turns" => asked.limits.turns = Some(rest.next()?.parse().ok()?),
            "--max-tokens" => asked.limits.tokens = Some(rest.next()?.parse().ok()?),
            "--max-cost-usd" => asked.limits.cost_usd = Some(rest.next()?.parse().ok()?),
            "--permissions" if !permissions_given => {
                asked.permissions = match rest.next()?.as_str() {
                    "default" => AgentPermissions::Default,
                    "read_only" => AgentPermissions::ReadOnly,
                    _ => return None,
                };
                permissions_given = true;
            }
            "--permissions-file" if !permissions_given => {
                asked.permissions_file = Some(rest.next()?.into());
                permissions_given = true;
            }
            "--agent" => asked.agent = Some(tsumugi_model::Agent::parse(rest.next()?)?),
            "--profile" => asked.profile = Some(rest.next()?.parse().ok()?),
            "--preset" | "--tier" if asked.preset.is_none() => {
                let name = rest.next()?.trim();
                if name.is_empty() {
                    return None;
                }
                asked.preset = Some(name.into());
            }
            "--model" => {
                let model = rest.next()?.trim();
                if model.is_empty() {
                    return None;
                }
                asked.model = Some(model.into());
            }
            "--effort" => {
                let effort = rest.next()?.trim();
                if effort.is_empty() {
                    return None;
                }
                asked.effort = Some(effort.into());
            }
            "--" => {
                let words: Vec<&str> = rest.by_ref().map(String::as_str).collect();
                asked.prompt = Some(words.join(" "));
            }
            _ => return None,
        }
    }
    ((asked.preset.is_none()
        || (asked.profile.is_none() && asked.agent.is_none() && asked.model.is_none()))
        && asked.limits.valid()
        && (asked.limits.is_empty() || asked.supervised)
        && (asked.worktree || asked.base.is_none()))
    .then_some(asked)
}

pub(crate) async fn resolve_preset(
    watched: &crate::watch::Watched,
    settings: &crate::settings::Settings,
    name: &str,
    effort: Option<String>,
) -> Result<tsumugi_core::settings::AgentPreset, String> {
    use crate::usage_guard::{self, Verdict};
    let mut p = settings
        .presets
        .iter()
        .find(|p| p.name == name)
        .cloned()
        .ok_or_else(|| format!("Unknown preset: {name}"))?;
    if let Some(e) = effort {
        p.effort = e;
    }
    let chosen = crate::programs::starting(settings, None, p.profile.as_ref())?;
    match usage_guard::settled(
        watched,
        &crate::delegation::app::root(),
        settings,
        (
            &chosen.profile,
            (!p.model.is_empty()).then_some(p.model.as_str()),
        ),
        Some(name),
        |_| true,
        std::time::Instant::now() + usage_guard::REQUEST_PATIENCE,
    )
    .await
    {
        Verdict::Move(moved) => {
            let launch = moved.launch();
            p.profile = Some(moved.to.profile);
            p.model = launch.model.unwrap_or_default();
            p.effort = launch.effort.unwrap_or_default();
        }
        Verdict::Hold { short, .. } => return Err(short.says()),
        Verdict::Go | Verdict::Unread => {}
    }
    Ok(p)
}
/// Starts the session `asked` for as the user's own, beside the sessions
/// `listed`.
async fn start(
    daemon: &Daemon,
    settings: &crate::settings::Settings,
    asked: &Asked,
    dir: PathBuf,
    prompt: &str,
    listed: &[tsumugi_term::Session],
) -> Result<String, String> {
    // Refused before a worktree is made for it.
    let chosen = crate::programs::starting(settings, asked.agent, asked.profile.as_ref())?;
    let request = crate::execution::StartRequest {
        agent: chosen.agent(),
        profile: Some(chosen.profile),
        model: asked.model.clone(),
        effort: asked.effort.clone(),
        name: starting::name_for(asked.name.as_deref(), prompt, listed),
        name_given: asked.name.is_some(),
        permissions: asked.permissions.clone(),
        prompt: prompt.into(),
        env: crate::daemon::agent_env(),
        started_ms: now_ms(),
        show: !asked.background,
        ..Default::default()
    };
    let place = starting::Place {
        dir,
        worktree: asked.worktree,
        base: asked.base.clone(),
    };
    let host = starting::Host {
        daemon,
        root: &crate::delegation::app::root(),
        program: &crate::work_host::tsumugi_program(),
    };
    let source = place.dir.clone();
    crate::delegation::app::with_store(host.root, move |store| {
        store.check_start_dir(&source, None)
    })
    .await
    .map_err(|error| error.to_string())?;
    starting::start(host, settings, None, place, request)
        .await
        .map(|started| started.name)
        .map_err(|failure| failure.message)
}

/// Asks the work host to start the session `asked` for as the session that
/// `credential` names, which it is then started by.
async fn start_as(
    root: &std::path::Path,
    credential: &str,
    asked: &Asked,
    dir: PathBuf,
    prompt: &str,
) -> Result<String, String> {
    let command =
        crate::delegation::protocol::Command::StartSession(crate::delegation::protocol::Start {
            prompt: prompt.into(),
            dir: Some(dir),
            worktree: asked.worktree,
            base: asked.base.clone(),
            agent: asked.agent,
            profile: asked.profile.clone(),
            model: asked.model.clone(),
            effort: asked.effort.clone(),
            preset: asked.preset.clone(),
            permissions: Some(asked.permissions.clone()),
            name: asked.name.clone(),
            background: asked.background,
            supervised: asked.supervised,
            limits: (!asked.limits.is_empty()).then_some(asked.limits),
            resume: None,
            issue: None,
            attempts: Vec::new(),
            bot: None,
        });
    let answered: serde_json::Value =
        crate::delegation::protocol::ask_for(root, credential, command, None)
            .await
            .map_err(|error| error.to_string())?;
    if let Ok(held) =
        serde_json::from_value::<crate::delegation::protocol::StartHeld>(answered.clone())
    {
        eprintln!("{}", held.note);
        return Ok(held.name);
    }
    let started: crate::delegation::protocol::Started =
        serde_json::from_value(answered).map_err(|error| error.to_string())?;
    if let Some(note) = started.usage_note {
        eprintln!("{note}");
    }
    Ok(started.name)
}

/// `tsumugi session explain <rest>`: a screen kept in a file read here, since
/// the file is where this command runs, and a session asked of its work host.
fn explain_cli(args: &[String], rest: &[String]) -> i32 {
    if crate::explain::parse(rest).is_none() {
        eprintln!("{USAGE}");
        return 2;
    }
    match crate::explain::of_file(rest) {
        Some((Ok(text), code)) => {
            println!("{text}");
            code
        }
        Some((Err(text), code)) => {
            eprintln!("tsumugi: {text}");
            code
        }
        None => {
            let mut ask = vec!["session".to_string()];
            ask.extend(args.iter().cloned());
            crate::work_host::run_command(ask, None)
        }
    }
}

/// `tsumugi session <args>`. Returns the process exit code.
pub fn cli(args: &[String]) -> i32 {
    if !args.first().is_some_and(|op| HELP.accepts(op)) {
        eprintln!("{USAGE}");
        return 2;
    }
    if args.first().is_some_and(|op| op == "auto-nudge") {
        let mut command = vec!["session".to_string()];
        command.extend_from_slice(args);
        return crate::work_host::run_command(command, None);
    }
    // Read before the environment is cleared of the session's marks below.
    let acting_as = std::env::var(crate::delegation::launch::TOKEN_ENV)
        .ok()
        .zip(std::env::var(crate::delegation::launch::ROOT_ENV).ok());
    if let [op, rest @ ..] = args
        && op == "explain"
    {
        return explain_cli(args, rest);
    }
    let Some(asked) = asked(args) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let input = match &asked.prompt {
        Some(_) => None,
        None => {
            let mut p = String::new();
            if let Err(e) = std::io::stdin().read_to_string(&mut p) {
                eprintln!("tsumugi: cannot read the prompt: {e}");
                return 1;
            }
            Some(p)
        }
    };
    let Some((credential, root)) = acting_as else {
        if asked.supervised {
            eprintln!("tsumugi: --supervised needs a session to report to; run it inside one");
            return 2;
        }
        let mut ask = vec!["session".to_string()];
        ask.extend(args.iter().cloned());
        return crate::work_host::run_command(ask, input);
    };
    let started = (|| {
        let asked = prepared(asked, input, &std::env::current_dir()?)?;
        crate::cli::block_on(start_as(
            std::path::Path::new(&root),
            &credential,
            &asked.asked,
            asked.dir,
            &asked.prompt,
        ))?
        .map_err(Failure::Run)
    })();
    match started {
        Ok(name) => {
            println!("{name}");
            0
        }
        Err(failure) => failure.told(),
    }
}

/// What `tsumugi session start` was asked, read from `args`; none when they
/// do not say it.
fn asked(args: &[String]) -> Option<Asked> {
    match args {
        [op, rest @ ..] if op == "start" => parse(rest),
        _ => None,
    }
}

/// Why `tsumugi session start` did not start a session.
#[derive(Debug)]
enum Failure {
    /// What it was asked cannot be done as asked.
    Asked(String),
    /// Starting it failed.
    Run(String),
}

impl Failure {
    /// Said on standard error; the exit code.
    fn told(self) -> i32 {
        match self {
            Failure::Asked(e) => {
                eprintln!("tsumugi: {e}");
                2
            }
            Failure::Run(e) => {
                eprintln!("tsumugi: {e}");
                1
            }
        }
    }

    fn text(&self) -> &str {
        match self {
            Failure::Asked(e) | Failure::Run(e) => e,
        }
    }

    fn code(&self) -> i32 {
        match self {
            Failure::Asked(_) => 2,
            Failure::Run(_) => 1,
        }
    }
}

impl From<std::io::Error> for Failure {
    fn from(e: std::io::Error) -> Self {
        Failure::Run(e.to_string())
    }
}

/// A start asked for, its prompt and the folder it starts in settled.
struct Prepared {
    asked: Asked,
    dir: PathBuf,
    prompt: String,
}

/// `asked`, as run in `cwd` with `input` on its standard input: its custom
/// permissions read, its prompt taken, and the folder it starts in made.
fn prepared(
    mut asked: Asked,
    input: Option<String>,
    cwd: &std::path::Path,
) -> Result<Prepared, Failure> {
    if let Some(path) = &asked.permissions_file {
        let permissions = std::fs::read_to_string(cwd.join(path))
            .map_err(|e| e.to_string())
            .and_then(|text| {
                serde_json::from_str::<CustomPermissions>(&text).map_err(|e| e.to_string())
            })
            .map_err(|e| Failure::Asked(format!("cannot read custom permissions: {e}")))?;
        asked.permissions = AgentPermissions::Custom(Box::new(permissions));
    }
    let prompt = asked
        .prompt
        .clone()
        .or(input)
        .unwrap_or_default()
        .trim()
        .to_string();
    if prompt.is_empty() {
        return Err(Failure::Asked("the prompt is empty".into()));
    }
    let dir = asked
        .dir
        .as_ref()
        .map_or_else(|| cwd.to_path_buf(), |d| cwd.join(d));
    let dir = tsumugi_sys::fs::canonicalize(dir)
        .and_then(|d| scratch::start_dir(&d, &crate::paths::scratch_dir()))?;
    Ok(Prepared { asked, dir, prompt })
}

fn auto_nudge(args: &[String]) -> Option<(bool, u32, u32)> {
    let (switch, rest) = args.split_first()?;
    if switch == "--off" && rest.is_empty() {
        return Some((false, 10, 3));
    }
    if switch != "--on" {
        return None;
    }
    let (mut minutes, mut max) = (None, None);
    let mut args = rest.iter();
    while let Some(flag) = args.next() {
        let value = args.next()?.parse::<u32>().ok().filter(|v| *v > 0)?;
        match flag.as_str() {
            "--idle-minutes" if minutes.is_none() => minutes = Some(value),
            "--max" if max.is_none() => max = Some(value),
            _ => return None,
        }
    }
    Some((true, minutes.unwrap_or(10), max.unwrap_or(3)))
}

/// `tsumugi session <args>` as the work host runs it for a command run in
/// `cwd` with `input` on its standard input: what it prints, or why it
/// failed, with its exit code.
pub(crate) async fn run(
    watched: Option<&crate::watch::Watched>,
    args: &[String],
    cwd: &std::path::Path,
    input: Option<String>,
) -> crate::command::Output {
    use crate::command::Output;
    if let [op, session, rest @ ..] = args
        && op == "auto-nudge"
    {
        let Some((enabled, minutes, max)) = auto_nudge(rest) else {
            return Output {
                wrote: Err(USAGE.into()),
                code: 2,
                effects_possible: false,
            };
        };
        let wrote = crate::watch::auto_nudge::set(session, enabled, minutes, max)
            .await
            .map(|()| String::new());
        return Output {
            code: i32::from(wrote.is_err()),
            wrote,
            effects_possible: false,
        };
    }
    if let [op, rest @ ..] = args
        && op == "explain"
    {
        return crate::explain::run(rest).await;
    }
    let Some(asked) = asked(args) else {
        return Output {
            wrote: Err(USAGE.into()),
            code: 2,
            effects_possible: false,
        };
    };
    let mut prepared = match prepared(asked, input, cwd) {
        Ok(prepared) => prepared,
        Err(failure) => {
            return Output {
                wrote: Err(failure.text().to_string()),
                code: failure.code(),
                effects_possible: false,
            };
        }
    };
    let started = async {
        let settings = crate::settings::current();
        if let Some(name) = prepared.asked.preset.as_deref() {
            let p = resolve_preset(
                watched.ok_or("No work host")?,
                &settings,
                name,
                prepared.asked.effort.take(),
            )
            .await?;
            prepared.prompt = p.instructions(&prepared.prompt);
            prepared.asked.profile = p.profile;
            prepared.asked.model = (!p.model.is_empty()).then_some(p.model);
            prepared.asked.effort = (!p.effort.is_empty()).then_some(p.effort);
        }
        let daemon = crate::daemon::daemon();
        let listed = daemon
            .sessions()
            .await
            .map_err(|e| format!("cannot reach the daemon: {e}"))?;
        start(
            &daemon,
            &settings,
            &prepared.asked,
            prepared.dir,
            &prepared.prompt,
            &listed,
        )
        .await
    }
    .await
    .map_err(Failure::Run);
    match started {
        Ok(name) => Output {
            wrote: Ok(name),
            code: 0,
            effects_possible: true,
        },
        Err(failure) => Output {
            wrote: Err(failure.text().to_string()),
            code: failure.code(),
            effects_possible: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_help_matches_the_parser() {
        HELP.check_examples(
            &["start -- hello", "explain abc", "auto-nudge abc --on"],
            |args| match args[0].as_str() {
                "explain" => crate::explain::parse(&args[1..]).is_some(),
                "auto-nudge" => auto_nudge(&args[2..]).is_some(),
                _ => asked(args).is_some(),
            },
        );
    }

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn presets_and_tiers_are_exclusive_launch_choices() {
        for key in ["--tier", "--preset"] {
            assert_eq!(
                parse(&args(&[key, "review"])).unwrap().preset.as_deref(),
                Some("review")
            );
            for other in ["--profile", "--model", "--tier", "--preset"] {
                assert!(parse(&args(&[key, "review", other, "x"])).is_none());
            }
        }
    }
    #[test]
    fn the_prompt_follows_the_options_after_a_double_dash() {
        assert_eq!(
            parse(&args(&[
                "--dir",
                "/src/api",
                "--name",
                "flaky",
                "--permissions",
                "read_only",
                "--",
                "find why",
                "--it fails"
            ])),
            Some(Asked {
                dir: Some("/src/api".into()),
                worktree: false,
                base: None,
                name: Some("flaky".into()),
                permissions: AgentPermissions::ReadOnly,
                permissions_file: None,
                agent: None,
                profile: None,
                preset: None,
                model: None,
                effort: None,
                background: false,
                supervised: false,
                limits: Limits::default(),
                prompt: Some("find why --it fails".into()),
            })
        );
    }

    #[test]
    fn limits_require_supervision_and_can_switch_off_an_individual_default() {
        let asked = parse(&args(&[
            "--supervised",
            "--max-tokens",
            "2000",
            "--max-turns",
            "0",
            "--max-cost-usd",
            "1.25",
        ]))
        .unwrap();
        assert_eq!(
            asked.limits,
            Limits {
                turns: Some(0),
                tokens: Some(2_000),
                cost_usd: Some(1.25),
            }
        );
        assert!(parse(&args(&["--max-tokens", "100"])).is_none());
        assert!(parse(&args(&["--supervised", "--max-cost-usd", "nan"])).is_none());
    }

    #[test]
    fn auto_nudge_cli_defaults_and_rejections() {
        let parse =
            |s: &str| auto_nudge(&s.split_whitespace().map(String::from).collect::<Vec<_>>());
        assert_eq!(parse("--on"), Some((true, 10, 3)));
        assert_eq!(parse("--off"), Some((false, 10, 3)));
        assert_eq!(parse("--on --max 2 --idle-minutes 5"), Some((true, 5, 2)));
        for invalid in [
            "--on --max 0",
            "--off --max 1",
            "--on --off",
            "--on --idle-minutes",
        ] {
            assert_eq!(parse(invalid), None);
        }
    }

    #[test]
    fn the_command_can_choose_an_agent_and_rejects_an_unknown_one() {
        assert_eq!(
            parse(&args(&["--agent", "codex", "--", "hello"]))
                .unwrap()
                .agent,
            Some(tsumugi_model::Agent::Codex)
        );
        assert_eq!(
            parse(&args(&["--agent", "claude"])).unwrap().agent,
            Some(tsumugi_model::Agent::Claude)
        );
        assert_eq!(
            parse(&args(&["--agent", "pi"])).unwrap().agent,
            Some(tsumugi_model::Agent::Pi)
        );
        assert_eq!(parse(&args(&["--agent", "other"])), None);
        assert_eq!(parse(&args(&["--agent"])), None);
        assert!(
            parse(&args(&["--", "--agent codex"]))
                .unwrap()
                .agent
                .is_none()
        );
    }

    #[test]
    fn the_command_can_name_a_profile_by_its_id() {
        let asked = parse(&args(&["--profile", "claude-work", "--", "go"])).unwrap();
        assert_eq!(
            asked.profile.map(String::from).as_deref(),
            Some("claude-work")
        );
        assert_eq!(parse(&args(&["--profile", "Claude Work"])), None);
        assert_eq!(parse(&args(&["--profile"])), None);
    }

    #[test]
    fn a_base_revision_is_taken_only_for_a_new_worktree() {
        let asked = parse(&args(&["--worktree", "--base", "main", "--", "go"])).unwrap();
        assert!(asked.worktree);
        assert_eq!(asked.base.as_deref(), Some("main"));
        assert_eq!(parse(&args(&["--base", "main", "--", "go"])), None);
    }

    #[test]
    fn a_session_opens_in_the_window_unless_started_in_the_background() {
        assert!(!parse(&args(&["--", "go"])).unwrap().background);
        assert!(
            parse(&args(&["--background", "--", "go"]))
                .unwrap()
                .background
        );
    }

    #[test]
    fn a_session_is_supervised_only_when_asked_to() {
        assert!(!parse(&args(&["--", "go"])).unwrap().supervised);
        assert!(
            parse(&args(&["--supervised", "--", "go"]))
                .unwrap()
                .supervised
        );
    }

    #[test]
    fn without_a_double_dash_the_prompt_is_left_to_standard_input() {
        assert_eq!(parse(&args(&[])), Some(Asked::default()));
    }

    #[test]
    fn permissions_are_explicit_and_the_removed_reader_flag_is_not_an_alias() {
        assert_eq!(parse(&args(&["--read-only"])), None);
        assert_eq!(parse(&args(&["--permissions", "unknown"])), None);
        assert_eq!(
            parse(&args(&[
                "--permissions",
                "read_only",
                "--permissions-file",
                "/profile.json"
            ])),
            None
        );
        let asked = parse(&args(&[
            "--permissions-file",
            "/profile.json",
            "--",
            "review",
        ]))
        .unwrap();
        assert_eq!(asked.permissions_file, Some("/profile.json".into()));
    }

    #[test]
    fn a_model_is_specific_to_the_requested_launch_and_not_part_of_the_prompt() {
        let asked = parse(&args(&[
            "--agent", "codex", "--model", "my model", "--", "review",
        ]))
        .unwrap();
        assert_eq!(asked.model.as_deref(), Some("my model"));
        assert_eq!(asked.prompt.as_deref(), Some("review"));
        assert_eq!(parse(&args(&["--model"])), None);
        assert_eq!(parse(&args(&["--model", " "])), None);
        assert!(
            parse(&args(&["--", "--model", "haiku"]))
                .unwrap()
                .model
                .is_none()
        );
    }

    #[test]
    fn an_effort_is_specific_to_the_requested_launch() {
        let asked = parse(&args(&["--effort", "high", "--", "review"])).unwrap();
        assert_eq!(asked.effort.as_deref(), Some("high"));
        assert_eq!(parse(&args(&["--effort"])), None);
        assert_eq!(parse(&args(&["--effort", " "])), None);
    }

    #[test]
    fn an_unknown_option_or_one_missing_its_value_is_refused() {
        assert_eq!(parse(&args(&["--unknown", "x"])), None);
        assert_eq!(parse(&args(&["find why"])), None);
        assert_eq!(parse(&args(&["--dir"])), None);
    }

    fn worktrees(source: &std::path::Path) -> usize {
        let listed = std::process::Command::new("git")
            .args(["worktree", "list", "--porcelain"])
            .current_dir(source)
            .output()
            .unwrap();
        String::from_utf8_lossy(&listed.stdout)
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count()
    }

    #[tokio::test]
    async fn a_start_that_fails_before_its_agent_ran_takes_its_new_worktree_back() {
        let dir = tempfile::tempdir().unwrap();
        let source = crate::testing::repository(dir.path());
        let settings = crate::settings::Settings::parse(
            "[[profiles]]\nid = \"gone\"\nagent = \"claude\"\n[profiles.launch]\ncommand = [\"/nonexistent/claude\"]\n",
        )
        .unwrap();
        let asked = Asked {
            worktree: true,
            profile: Some("gone".parse().unwrap()),
            ..Default::default()
        };

        let environment = crate::environment::Environment::at("test", dir.path()).unwrap();
        let refused = crate::environment::run(
            Some(environment),
            start(
                &Daemon::new(dir.path().join("unused.sock")),
                &settings,
                &asked,
                source.clone(),
                "review the change",
                &[],
            ),
        )
        .await
        .unwrap_err();

        assert!(refused.contains("/nonexistent/claude"), "{refused}");
        assert_eq!(worktrees(&source), 1);
    }
}
