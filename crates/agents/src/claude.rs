//! The calls tsumugi makes to Claude Code: the sessions it runs, and what it
//! keeps of their conversations.

use std::path::{Path, PathBuf};

use tokio::process::Command;
use tsumugi_model::{ParseError, Running};

mod adapter;
pub use adapter::Claude;
pub mod commands;
pub mod context;
mod control;
pub mod dialog;
pub mod history;
pub mod links;
pub mod metrics;
pub mod models;
mod past;
pub mod places;
pub(crate) mod plugin;
pub use plugin::{ASKING_TOOL, PLAN_TOOLS, WRITING_TOOLS};
pub mod subagents;
mod transcript;
pub mod usage;
mod version;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot run {program}: {source}")]
    Spawn {
        program: String,
        source: std::io::Error,
    },
    #[error("{program} failed: {stderr}")]
    Failed { program: String, stderr: String },
    #[error(transparent)]
    Sessions(#[from] ParseError),
}

/// The program used to reach Claude Code: `$TSUMUGI_CLAUDE`, or `claude`.
pub fn claude_program() -> String {
    std::env::var("TSUMUGI_CLAUDE").unwrap_or_else(|_| "claude".into())
}

use crate::Started;

/// The environment Claude Code runs in when tsumugi starts it: told the
/// console draws Kitty graphics, which it would not believe of a terminal
/// whose XTVERSION reply names felis rather than kitty or Ghostty; claiming
/// another name would mislead every other program asking.
pub const ENV: &[(&str, &str)] = &[("CLAUDE_CODE_FORCE_TERMINAL_IMAGES", "1")];

/// What Claude Code reads a login from ahead of the one in its state
/// directory, or what moves where that directory's state is found. The
/// cloud providers' own credentials, such as `AWS_*` and
/// `GOOGLE_APPLICATION_CREDENTIALS`, are left for the tools a session runs:
/// without a `CLAUDE_CODE_USE_*` switch Claude Code does not read them.
const DENIED: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_CUSTOM_HEADERS",
    "ANTHROPIC_FEDERATION_RULE_ID",
    "ANTHROPIC_IDENTITY_TOKEN_FILE",
    "ANTHROPIC_ORGANIZATION_ID",
    "ANTHROPIC_PROFILE",
    "ANTHROPIC_WORKSPACE_ID",
    "ANTHROPIC_AWS_API_KEY",
    "ANTHROPIC_AWS_BASE_URL",
    "ANTHROPIC_AWS_WORKSPACE_ID",
    "ANTHROPIC_BEDROCK_BASE_URL",
    "ANTHROPIC_VERTEX_PROJECT_ID",
    "ANTHROPIC_VERTEX_BASE_URL",
    "ANTHROPIC_FOUNDRY_API_KEY",
    "ANTHROPIC_FOUNDRY_BASE_URL",
    "ANTHROPIC_FOUNDRY_RESOURCE",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_REFRESH_TOKEN",
    "CLAUDE_CODE_OAUTH_SCOPES",
    "CLAUDE_CODE_CUSTOM_OAUTH_URL",
    "CLAUDE_CODE_CLIENT_CERT",
    "CLAUDE_CODE_CLIENT_KEY",
    "CLAUDE_CODE_CLIENT_KEY_PASSPHRASE",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_MANTLE",
    "CLAUDE_CODE_USE_GATEWAY",
    "CLAUDE_CODE_SKIP_BEDROCK_AUTH",
    "CLAUDE_CODE_SKIP_VERTEX_AUTH",
    "CLAUDE_CODE_SKIP_FOUNDRY_AUTH",
    "CLAUDE_CODE_SKIP_MANTLE_AUTH",
    "CLAUDE_CODE_SKIP_ANTHROPIC_AWS_AUTH",
    "CLAUDE_CODE_PROJECT_DIR_NAME",
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
    "CLAUDE_CONFIG_DIR",
    "CLOUD_ML_REGION",
];

/// Whether `name` is one of [`DENIED`], or of the families they come from.
pub(crate) fn denies(name: &str) -> bool {
    DENIED.contains(&name)
        || name.starts_with("CLAUDE_CODE_USE_")
        || [
            "ANTHROPIC_AWS_",
            "ANTHROPIC_BEDROCK_",
            "ANTHROPIC_VERTEX_",
            "ANTHROPIC_FOUNDRY_",
        ]
        .iter()
        .any(|family| name.starts_with(family))
        || (name.starts_with("CLAUDE_CODE_SKIP_") && name.ends_with("_AUTH"))
}

/// What `cmd`, running `program`, prints, or why it failed.
async fn output(program: &str, mut cmd: Command) -> Result<String, Error> {
    tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Claude);
    let out = cmd.output().await.map_err(|source| Error::Spawn {
        program: program.into(),
        source,
    })?;
    if !out.status.success() {
        return Err(Error::Failed {
            program: program.into(),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[derive(Default)]
pub struct ListingCache(Option<Listed>);

struct Listed {
    at: std::time::Instant,
    stamp: SessionStamp,
    sessions: Vec<Running>,
}

#[derive(PartialEq)]
struct SessionStamp {
    directory: PathBuf,
    files: std::collections::BTreeMap<std::ffi::OsString, (std::time::SystemTime, u64)>,
}

fn session_stamp(home: &Path) -> Option<SessionStamp> {
    let directory = home.join("sessions");
    let mut files = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(&directory).ok()? {
        let entry = entry.ok()?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        // The listing command itself can leave a file after it exits.
        let Some(pid) = path.file_stem()?.to_str()?.parse::<u32>().ok() else {
            continue;
        };
        if pid == 0 || pid > i32::MAX as u32 || !tsumugi_sys::process::alive(pid) {
            continue;
        }
        // Short-lived resume probes register a PID without reporting a turn.
        let record: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
        if record.get("status").and_then(|s| s.as_str()).is_none() {
            continue;
        }
        let metadata = entry.metadata().ok()?;
        files.insert(
            entry.file_name(),
            (metadata.modified().ok()?, metadata.len()),
        );
    }
    Some(SessionStamp { directory, files })
}

impl ListingCache {
    pub async fn list(&mut self, context: &crate::AgentContext) -> Result<Vec<Running>, Error> {
        let start = |args| adapter::asked(context, args);
        let home =
            places::config_dir(context).or_else(|| std::env::home_dir().map(|p| p.join(".claude")));
        match home {
            Some(home) => self.read(&home, start).await,
            None => {
                self.0 = None;
                list_sessions(start).await
            }
        }
    }

    async fn read(
        &mut self,
        home: &Path,
        start: impl FnOnce(Vec<String>) -> Started,
    ) -> Result<Vec<Running>, Error> {
        // A change during the command must still invalidate its answer.
        let stamp = session_stamp(home);
        if let Some(previous) = &self.0
            && previous.at.elapsed() < std::time::Duration::from_secs(30)
            && stamp.as_ref() == Some(&previous.stamp)
            && previous
                .sessions
                .iter()
                .all(|s| tsumugi_sys::process::alive(s.pid))
        {
            return Ok(previous.sessions.clone());
        }
        self.0 = None;
        let at = std::time::Instant::now();
        let sessions = list_sessions(start).await?;
        self.0 = stamp.map(|stamp| Listed {
            at,
            stamp,
            sessions: sessions.clone(),
        });
        Ok(sessions)
    }
}

/// The conversations running in a terminal of their own, tsumugi's sessions
/// among them, which Claude Code, started by `start`, lists.
pub async fn list_sessions(
    start: impl FnOnce(Vec<String>) -> Started,
) -> Result<Vec<Running>, Error> {
    let (program, args, env) = start(vec!["agents".into(), "--json".into()]);
    let mut cmd = Command::new(&program);
    cmd.args(args).envs(env);
    let out = output(&program, cmd).await?;
    Ok(parse_listing(&out)?)
}

/// The sessions in `out`, read from the first line a listing can be read
/// from: a shell that starts Claude Code may print from its startup files
/// first, lines starting with `[` among them.
fn parse_listing(out: &str) -> Result<Vec<Running>, ParseError> {
    let starts = std::iter::once(0).chain(out.match_indices("\n[").map(|(at, _)| at + 1));
    let mut failed = None;
    for at in starts {
        match tsumugi_model::parse_agents(&out[at..]) {
            Ok(sessions) => return Ok(sessions),
            Err(e) => {
                failed.get_or_insert(e);
            }
        }
    }
    Err(failed.expect("the whole output is tried"))
}

/// How a session runs: the model, the permission mode, the tools denied it
/// and whether it may write; what is left empty is Claude Code's own choice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub model: String,
    pub effort: String,
    pub permission_mode: String,
    pub disallowed_tools: Vec<String>,
    pub read_only: Option<ReadOnly>,
}

impl Options {
    /// The arguments that say so to Claude Code.
    pub fn args(&self) -> Vec<String> {
        let mut disallowed = self.disallowed_tools.clone();
        if self.read_only.is_some() {
            for tool in EDITING_TOOLS {
                if !disallowed.iter().any(|held| held == tool) {
                    disallowed.push(tool.to_string());
                }
            }
        }
        let mut out = Vec::new();
        for (flag, value) in [
            ("--model", self.model.clone()),
            ("--effort", self.effort.clone()),
            ("--permission-mode", self.permission_mode.clone()),
            ("--disallowedTools", disallowed.join(",")),
            (
                "--settings",
                self.read_only
                    .as_ref()
                    .map(ReadOnly::settings)
                    .unwrap_or_default(),
            ),
        ] {
            if !value.is_empty() {
                out.extend([flag.to_string(), value]);
            }
        }
        out
    }
}

const EDITING_TOOLS: [&str; 3] = ["Edit", "Write", "NotebookEdit"];

/// What Claude Code's sandbox needs on Linux: bubblewrap to confine the
/// shell, socat to carry its network through the sandbox's proxy.
const SANDBOX_PROGRAMS: [&str; 2] = ["bwrap", "socat"];

/// A session kept from writing: its editing tools are taken away and its
/// shell runs in Claude Code's sandbox, denied writes to the protected
/// directories.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadOnly {
    protected: Vec<PathBuf>,
    /// What its shell may write all the same, outside what is protected.
    writable: Vec<PathBuf>,
}

impl ReadOnly {
    /// A session working in `dir`, kept from writing to it and to the git
    /// history behind it.
    pub fn for_dir(dir: impl AsRef<Path>) -> Self {
        let dir = dir.as_ref();
        let mut protected = vec![dir.to_path_buf()];
        // Claude Code's sandbox opens a linked worktree's shared git
        // directory to writes so that commits work; a read-only session must
        // not change history either.
        protected.extend(tsumugi_vcs::linked_common_dir(dir));
        Self {
            protected,
            writable: Vec::new(),
        }
    }

    /// A session kept from writing to exactly `paths`.
    pub fn protecting(paths: impl IntoIterator<Item = impl Into<PathBuf>>) -> Self {
        Self {
            protected: paths.into_iter().map(Into::into).collect(),
            writable: Vec::new(),
        }
    }

    /// The same, with its shell let write `paths`: a bot's home, which its
    /// session keeps its memory in.
    pub fn writing(mut self, paths: impl IntoIterator<Item = impl Into<PathBuf>>) -> Self {
        self.writable = paths.into_iter().map(Into::into).collect();
        self
    }

    /// The programs Claude Code's sandbox runs the shell with that are not
    /// found on the `PATH` `env` sets in `cwd`: it refuses to start without
    /// them, as `failIfUnavailable` asks. macOS's sandbox comes with the
    /// system.
    pub fn missing(cwd: &Path, env: &[(String, String)]) -> Vec<&'static str> {
        if !cfg!(target_os = "linux") {
            return Vec::new();
        }
        SANDBOX_PROGRAMS
            .into_iter()
            .filter(|program| !tsumugi_sys::path::runnable(program, cwd, env))
            .collect()
    }

    pub fn protected(&self) -> &[PathBuf] {
        &self.protected
    }

    /// The settings that enforce it, as JSON for `--settings`. They rank
    /// above the user's and the project's settings files, and permission
    /// denials and sandbox write denials only add up across them, so neither
    /// can loosen it; the sandbox refuses to start rather than run unconfined.
    fn settings(&self) -> String {
        let denied: Vec<String> = self
            .protected
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        let mut filesystem = serde_json::json!({"denyWrite": denied});
        if !self.writable.is_empty() {
            let allowed: Vec<String> = self
                .writable
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect();
            filesystem["allowWrite"] = serde_json::json!(allowed);
        }
        serde_json::json!({
            "permissions": {"deny": EDITING_TOOLS},
            "sandbox": {
                "enabled": true,
                "failIfUnavailable": true,
                "allowUnsandboxedCommands": false,
                "filesystem": filesystem
            }
        })
        .to_string()
    }
}

/// A fresh id for a conversation tsumugi starts, chosen before Claude Code
/// runs so the session can carry it from the start.
pub fn new_session_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// The arguments that start Claude Code named `name`, holding the
/// conversation `session_id`, with a first prompt.
pub fn start_args(name: &str, session_id: &str, options: &Options, prompt: &str) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "--name".into(),
        name.into(),
        "--session-id".into(),
        session_id.into(),
    ];
    args.extend(options.args());
    // The prompt follows `--`, so one starting with `-` is not read as a flag.
    // None is sent for a conversation started again without one.
    if !prompt.is_empty() {
        args.extend(["--".into(), prompt.into()]);
    }
    args
}

/// The arguments that load the plugin in `dir` for the session alone, put
/// before the others.
pub fn plugin_args(dir: impl AsRef<Path>) -> Vec<String> {
    vec![
        "--plugin-dir".into(),
        dir.as_ref().to_string_lossy().into_owned(),
    ]
}

/// The arguments that continue the conversation `session_id`, run as
/// `options` say.
pub fn resume_args(session_id: &str, options: &Options) -> Vec<String> {
    let mut args: Vec<String> = ["--resume", session_id].map(String::from).to_vec();
    args.extend(options.args());
    args
}

/// The command of a prompt that is a shell line for Claude Code: one whose
/// first character is `!`, without it. The window types the `!` as a key and
/// pastes the rest, as Claude Code switches its input to bash mode on a `!`
/// typed into it while empty, and a paste is not certain to.
pub fn shell_line(prompt: &str) -> Option<&str> {
    prompt.strip_prefix('!')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_started_without_a_prompt_sends_none() {
        assert_eq!(
            start_args("fix", "a08b", &Options::default(), ""),
            ["--name", "fix", "--session-id", "a08b"]
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_read_only_session_names_the_sandbox_programs_missing_from_its_path() {
        use std::os::unix::fs::PermissionsExt;
        let bin = tempfile::tempdir().unwrap();
        let bwrap = bin.path().join("bwrap");
        std::fs::write(&bwrap, "").unwrap();
        std::fs::set_permissions(&bwrap, std::fs::Permissions::from_mode(0o755)).unwrap();
        let env = |path: &Path| vec![("PATH".to_owned(), path.to_string_lossy().into_owned())];
        assert_eq!(ReadOnly::missing(bin.path(), &env(bin.path())), ["socat"]);
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(
            ReadOnly::missing(empty.path(), &env(empty.path())),
            ["bwrap", "socat"]
        );
    }

    #[test]
    fn a_session_starts_named_with_its_conversation_and_first_prompt() {
        assert_eq!(
            start_args("fix", "a08bbcf2-2cbf", &Options::default(), "-h is a flag"),
            [
                "--name",
                "fix",
                "--session-id",
                "a08bbcf2-2cbf",
                "--",
                "-h is a flag"
            ]
        );
    }

    #[test]
    fn a_session_runs_with_the_model_mode_and_tools_its_options_name() {
        let reader = Options {
            model: "opus".into(),
            permission_mode: "plan".into(),
            disallowed_tools: vec!["Edit".into(), "Write".into(), "NotebookEdit".into()],
            ..Options::default()
        };
        assert_eq!(
            start_args("look", "a08bbcf2-2cbf", &reader, "b"),
            [
                "--name",
                "look",
                "--session-id",
                "a08bbcf2-2cbf",
                "--model",
                "opus",
                "--permission-mode",
                "plan",
                "--disallowedTools",
                "Edit,Write,NotebookEdit",
                "--",
                "b"
            ]
        );
    }

    #[test]
    fn a_session_runs_at_the_effort_its_options_name() {
        let options = Options {
            effort: "xhigh".into(),
            ..Options::default()
        };
        assert_eq!(options.args(), ["--effort", "xhigh"]);
        assert!(Options::default().args().is_empty());
    }

    fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
        args.windows(2)
            .find(|pair| pair[0] == name)
            .map(|pair| pair[1].as_str())
    }

    #[test]
    fn a_read_only_session_loses_the_editing_tools_besides_those_already_denied() {
        let options = Options {
            disallowed_tools: vec!["Agent".into(), "Edit".into()],
            read_only: Some(ReadOnly::protecting(["/work"])),
            ..Options::default()
        };
        assert_eq!(
            flag(&options.args(), "--disallowedTools"),
            Some("Agent,Edit,Write,NotebookEdit")
        );
    }

    #[test]
    fn a_read_only_session_s_shell_may_write_only_the_directories_given_it() {
        let options = Options {
            read_only: Some(ReadOnly::protecting(["/work"]).writing(["/data/bots/b1"])),
            ..Options::default()
        };
        let args = options.args();
        let settings: serde_json::Value =
            serde_json::from_str(flag(&args, "--settings").expect("settings are passed")).unwrap();
        assert_eq!(
            settings["sandbox"]["filesystem"],
            serde_json::json!({"denyWrite": ["/work"], "allowWrite": ["/data/bots/b1"]})
        );
        assert_eq!(
            settings["permissions"]["deny"],
            serde_json::json!(["Edit", "Write", "NotebookEdit"]),
            "its editing tools stay off"
        );
    }

    #[test]
    fn a_read_only_session_runs_its_shell_in_a_sandbox_that_fails_closed_and_denies_its_directories()
     {
        let options = Options {
            read_only: Some(ReadOnly::protecting(["/work", "/repo/.git"])),
            ..Options::default()
        };
        let args = options.args();
        let settings: serde_json::Value =
            serde_json::from_str(flag(&args, "--settings").expect("settings are passed")).unwrap();
        assert_eq!(
            settings,
            serde_json::json!({
                "permissions": {"deny": ["Edit", "Write", "NotebookEdit"]},
                "sandbox": {
                    "enabled": true,
                    "failIfUnavailable": true,
                    "allowUnsandboxedCommands": false,
                    "filesystem": {"denyWrite": ["/work", "/repo/.git"]}
                }
            })
        );
    }

    #[test]
    fn a_session_that_is_not_read_only_gets_no_extra_settings() {
        assert_eq!(flag(&Options::default().args(), "--settings"), None);
    }

    #[test]
    fn a_read_only_directory_outside_git_protects_only_itself() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            ReadOnly::for_dir(root.path()).protected(),
            [root.path().to_path_buf()]
        );
    }

    #[test]
    fn a_read_only_directory_in_a_main_checkout_protects_only_itself() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join(".git")).unwrap();
        let dir = root.path().join("src");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(ReadOnly::for_dir(&dir).protected(), [dir]);
    }

    #[test]
    fn a_read_only_directory_in_a_linked_worktree_also_protects_the_shared_git_directory() {
        let root = tempfile::tempdir().unwrap();
        let gitdir = root.path().join("main/.git/worktrees/wt");
        std::fs::create_dir_all(&gitdir).unwrap();
        std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
        let worktree = root.path().join("wt");
        std::fs::create_dir_all(worktree.join("sub")).unwrap();
        std::fs::write(worktree.join(".git"), "gitdir: ../main/.git/worktrees/wt\n").unwrap();
        let dir = worktree.join("sub");
        assert_eq!(
            ReadOnly::for_dir(&dir).protected(),
            [
                dir.clone(),
                tsumugi_sys::fs::canonicalize(root.path().join("main/.git")).unwrap()
            ]
        );
    }

    #[test]
    fn a_plugin_is_handed_over_by_its_directory() {
        assert_eq!(
            plugin_args(Path::new("/state/plugin")),
            ["--plugin-dir", "/state/plugin"]
        );
    }

    #[test]
    fn a_resumed_session_continues_its_conversation() {
        assert_eq!(
            resume_args("a08bbcf2-2cbf", &Options::default()),
            ["--resume", "a08bbcf2-2cbf"]
        );
        let mode = Options {
            permission_mode: "acceptEdits".into(),
            ..Options::default()
        };
        assert_eq!(
            resume_args("a08bbcf2-2cbf", &mode),
            [
                "--resume",
                "a08bbcf2-2cbf",
                "--permission-mode",
                "acceptEdits"
            ]
        );
    }

    #[test]
    fn a_fork_copies_the_conversation_under_an_id_of_its_own() {
        use crate::AgentAdapter;
        let context = crate::AgentContext::builtin(tsumugi_model::Agent::Claude);
        let fork = Claude.fork_args(&context, "old").unwrap();
        assert_eq!(
            fork.args,
            [
                "--resume",
                "old",
                "--fork-session",
                "--session-id",
                fork.conversation.as_str()
            ]
        );
        assert_ne!(fork.conversation, "old");
        assert_eq!(fork.conversation.len(), 36);
    }

    #[test]
    fn a_new_conversation_id_is_a_random_uuid_v4() {
        let id = new_session_id();
        let groups: Vec<usize> = id.split('-').map(str::len).collect();
        assert_eq!(groups, [8, 4, 4, 4, 12], "{id}");
        assert!(
            id.chars()
                .all(|c| c == '-' || matches!(c, '0'..='9' | 'a'..='f')),
            "{id}"
        );
        assert_eq!(id.as_bytes()[14], b'4', "version nibble of {id}");
        assert!(
            matches!(id.as_bytes()[19], b'8' | b'9' | b'a' | b'b'),
            "variant nibble of {id}"
        );
    }

    #[test]
    fn each_new_conversation_id_differs() {
        assert_ne!(new_session_id(), new_session_id());
    }

    #[test]
    fn a_prompt_starting_with_a_bang_is_a_shell_line_of_what_follows() {
        assert_eq!(shell_line("!echo hi"), Some("echo hi"));
        assert_eq!(shell_line("!"), Some(""));
    }

    #[test]
    fn a_bang_anywhere_but_first_leaves_the_prompt_a_message() {
        assert_eq!(shell_line("say !this"), None);
        assert_eq!(shell_line(" !ls"), None);
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    async fn the_listing_is_read_past_what_a_shell_starting_claude_code_prints() {
        let listing = r#"[{"pid":1,"cwd":"/r","kind":"interactive","sessionId":"abc"}]"#;
        let start = |_| {
            let script = format!("echo welcome; echo '[INFO] ready'; echo '{listing}'");
            ("sh".to_string(), vec!["-c".to_string(), script], Vec::new())
        };

        let got = list_sessions(start).await.unwrap();

        assert_eq!(got.len(), 1);
        assert_eq!(got[0].session_id, "abc");
    }
}

#[cfg(all(test, unix))]
mod listing_tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn unchanged_sessions_skip_the_cli_until_expiry_or_refresh() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("sessions");
        let count = home.path().join("starts");
        let starts = || fs::read_to_string(&count).unwrap().len();
        let mut cache = ListingCache::default();
        let run = |out: &str| {
            let script = format!("printf x >> \"$1\"; echo '{out}'");
            let path = count.to_str().unwrap().to_owned();
            move |_| {
                (
                    "sh".into(),
                    vec!["-c".into(), script, "_".into(), path],
                    vec![],
                )
            }
        };
        for _ in 0..2 {
            cache.read(home.path(), run("[]")).await.unwrap();
        }
        assert_eq!(starts(), 2);
        fs::create_dir(&dir).unwrap();
        for _ in 0..2 {
            cache.read(home.path(), run("[]")).await.unwrap();
        }
        assert_eq!(starts(), 3);
        let file = dir.join(format!("{}.json", std::process::id()));
        fs::write(&file, "{}").unwrap();
        cache.read(home.path(), run("[]")).await.unwrap();
        assert_eq!(starts(), 3);
        fs::write(&file, r#"{"status":"busy"}"#).unwrap();
        cache.read(home.path(), run("[]")).await.unwrap();
        fs::write(&file, r#"{"status":"waiting"}"#).unwrap();
        assert!(cache.read(home.path(), run("invalid")).await.is_err());
        cache.read(home.path(), run("[]")).await.unwrap();
        assert_eq!(starts(), 6);
        cache.0.as_mut().unwrap().at -= std::time::Duration::from_secs(30);
        cache.read(home.path(), run("[]")).await.unwrap();
        cache = ListingCache::default();
        cache.read(home.path(), run("[]")).await.unwrap();
        assert_eq!(starts(), 8);
    }

    #[tokio::test]
    async fn only_live_sessions_invalidate_the_listing_even_when_the_cli_leaves_a_file() {
        use std::process::{Command, Stdio};
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("sessions");
        fs::create_dir(&dir).unwrap();
        let mut child = Command::new("cat").stdin(Stdio::piped()).spawn().unwrap();
        fs::write(
            dir.join(format!("{}.json", child.id())),
            r#"{"status":"idle"}"#,
        )
        .unwrap();
        let mut cache = ListingCache::default();
        let run = |_| {
            (
                "sh".into(),
                vec![
                    "-c".into(),
                    r#"echo '{"status":"busy"}' > "$1/$$.json"; echo '[]'"#.into(),
                    "_".into(),
                    dir.to_str().unwrap().into(),
                ],
                vec![],
            )
        };
        cache.read(home.path(), run).await.unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        cache
            .read(home.path(), |_| panic!("unexpected listing"))
            .await
            .unwrap();
        child.wait().unwrap();
        assert!(
            cache
                .read(home.path(), |_| ("false".into(), vec![], vec![]))
                .await
                .is_err()
        );
    }
}
