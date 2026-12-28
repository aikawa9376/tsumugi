//! The agents tsumugi runs in its consoles, each behind one adapter: how it is
//! started, asked things outside a console, and read back.

pub mod antigravity;
mod child;
pub mod claude;
mod codex;
pub mod commands;
pub mod cursor;
mod delivery;
pub mod generic;
mod integration;
pub mod links;
pub mod login;
pub mod oneshot;
pub mod opencode;
pub mod own_login;
pub mod patch;
pub mod pi;
mod preview;
mod recent;
pub mod rules;
mod search;
pub mod skills;
mod subagents;
mod suggestion;
mod tail;
#[cfg(test)]
mod testing;
mod time;
mod trust;
pub mod usage;
mod verdict;
pub use codex::hook_args as codex_hook_args;
pub use delivery::{DeliveryFailure, DeliveryFuture};
pub use own_login::conflict;
pub use search::Words;
pub use trust::folder as trust_folder;
pub use verdict::*;

use std::path::{Path, PathBuf};
use std::time::Duration;
use tsumugi_model::Agent;
use tsumugi_model::config::{
    AntigravityOptions, CodexOptions, CursorOptions, GenericOptions, Launch, OpenCodeOptions,
    PiOptions, SessionOptions,
};
use tsumugi_model::profile::{AgentOptions, AgentProfile, ProfileId};

/// A command that starts an agent: the program, its arguments and the
/// variables set for it. What asks an agent something takes a way to make
/// one from the arguments it needs, so it starts as the user has sessions
/// start.
pub type Started = (String, Vec<String>, Vec<(String, String)>);

fn count_agent(program: &str, args: &[String]) {
    use tsumugi_sys::spawned::{Kind, count};
    // Launch::command_line passes the executable through the login shell as an argument.
    let (program, args) = match args {
        [_, _, _, script, _, command, rest @ ..] if script == "exec \"$@\"" => {
            (command.as_str(), rest)
        }
        [_, _, _, script, command, rest @ ..] if script == "exec $argv" => (command.as_str(), rest),
        _ => (program, args),
    };
    let name = match args {
        [subcommand, agent, ..] if subcommand == own_login::SUBCOMMAND => agent.as_str(),
        _ => program,
    };
    count(Kind::program(name));
}

/// What the command `started` runs in `dir`, its input closed, printed and
/// how it ended; `None` when it had not ended within `timeout` or could not
/// be waited for, and is killed.
pub(crate) async fn output(
    (program, args, env): Started,
    dir: &Path,
    timeout: Duration,
) -> std::io::Result<Option<std::process::Output>> {
    use std::process::Stdio;
    crate::count_agent(&program, &args);
    let child = tokio::process::Command::new(program)
        .args(args)
        .envs(env)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    Ok(tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .ok()
        .and_then(Result::ok))
}

/// Each image's path in double quotes, as a terminal pastes a file dragged
/// onto it, which an agent's input takes as that image attached.
pub(crate) fn quoted_pastes(images: &[PathBuf]) -> Vec<String> {
    images
        .iter()
        .map(|image| format!("\"{}\"", image.display()))
        .collect()
}

/// `pasts` as the conversations kept in `context`'s login, which a
/// resume starts from its profile.
pub(crate) fn kept_in(
    context: &AgentContext,
    pasts: Vec<tsumugi_model::Past>,
) -> Vec<tsumugi_model::Past> {
    pasts
        .into_iter()
        .map(|past| tsumugi_model::Past {
            home: context.home.clone(),
            profile: context.profile.clone(),
            profile_name: context.profile_name.clone(),
            command: resume_command(context, &past.cwd, &past.id),
            ..past
        })
        .collect()
}

/// The shell line that continues the conversation `id` from a terminal, as a
/// session of `context`'s login would: in `cwd`, with the folder the login
/// keeps its state in; empty for an agent that cannot resume.
fn resume_command(context: &AgentContext, cwd: &Path, id: &str) -> String {
    let adapter = adapter(context.agent());
    let Some(args) = adapter.resume_args(context, id) else {
        return String::new();
    };
    let mut line = format!("cd {} && ", shell_word(cwd));
    if let Some(home) = &context.home {
        line.push_str(&format!(
            "{}={} ",
            adapter.state_variable(),
            shell_word(home)
        ));
    }
    line.push_str(&shell_word(adapter.program()));
    for arg in args {
        line.push(' ');
        line.push_str(&shell_word(arg));
    }
    line
}

/// Read `agent`'s `listed` sessions against tsumugi's `own`: each of `own`
/// that `agent` runs learns the process that holds its conversation, and
/// follows that process to the conversation a `/clear`, `/new` or `/resume`
/// moves it to. What was learned, by each session's daemon id.
pub(crate) fn follow(
    agent: Agent,
    own: &mut [tsumugi_model::Session],
    listed: Vec<tsumugi_model::Running>,
) -> Vec<(u128, Learned)> {
    let mut learned = Vec::new();
    for s in own.iter_mut().filter(|s| s.agent == agent) {
        let Some(id) = tsumugi_model::daemon::id_of(&s.id) else {
            continue;
        };
        match s.pid {
            Some(pid) => {
                let moved = listed
                    .iter()
                    .find(|l| l.pid == pid)
                    .filter(|l| !l.session_id.is_empty() && l.session_id != s.session_id);
                if let Some(l) = moved {
                    s.session_id = l.session_id.clone();
                    learned.push((id, Learned::Conversation(s.session_id.clone())));
                }
            }
            None => {
                let holding = listed
                    .iter()
                    .filter(|_| !s.session_id.is_empty())
                    .find(|l| l.session_id == s.session_id)
                    .map(|l| l.pid);
                if let Some(pid) = holding {
                    s.pid = Some(pid);
                    learned.push((id, Learned::Pid(pid)));
                }
            }
        }
    }
    learned
}

/// `program` as a shell reads it back as one word, for what tells an agent
/// the command to run.
pub fn shell_word(program: impl AsRef<Path>) -> String {
    let word = program.as_ref().to_string_lossy();
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c))
    {
        word.into_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// What an adapter is handed to start its agent, or ask it something, rather
/// than reading the context itself: one profile, with the login it runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentContext {
    pub profile: ProfileId,
    /// What the profile is called.
    pub profile_name: String,
    /// The state directory of the profile's own login, exactly as the
    /// settings write it; none in the agent's own environment.
    pub home: Option<PathBuf>,
    /// The shell a program started through the shell runs in.
    pub shell: String,
    /// The tsumugi program a login of its own starts the agent's program
    /// through, as the last step before it: the one running, unless
    /// told otherwise.
    pub tsumugi: PathBuf,
    pub launch: Launch,
    pub options: AgentOptions,
}

impl AgentContext {
    /// `profile` run in its login, through `shell`.
    pub fn new(profile: &AgentProfile, shell: impl Into<String>) -> Self {
        Self {
            profile: profile.id.clone(),
            profile_name: profile.label().to_string(),
            home: profile.home.clone(),
            shell: shell.into(),
            tsumugi: tsumugi_sys::process::executable().unwrap_or_else(|_| "tsumugi".into()),
            launch: profile.launch.clone(),
            options: profile.options.clone(),
        }
    }

    /// The profile tsumugi comes with for `agent`, in its own environment.
    pub fn builtin(agent: Agent) -> Self {
        Self::new(&AgentProfile::builtin(agent), "")
    }

    pub fn agent(&self) -> Agent {
        self.options.agent()
    }

    /// The path the variable `name` holds as the agent is started: as the
    /// launch sets it, else as tsumugi's own environment does.
    pub(crate) fn variable(&self, name: &str) -> Option<PathBuf> {
        self.launch
            .env
            .get(name)
            .map(PathBuf::from)
            .or_else(|| std::env::var_os(name).map(PathBuf::from))
    }

    /// Claude Code's options; nothing chosen for a profile of another agent.
    pub fn claude(&self) -> SessionOptions {
        self.options.claude().cloned().unwrap_or_default()
    }

    pub fn claude_mut(&mut self) -> Option<&mut SessionOptions> {
        self.options.claude_mut()
    }

    /// Codex's options; nothing chosen for a profile of another agent.
    pub fn codex(&self) -> CodexOptions {
        self.options.codex().cloned().unwrap_or_default()
    }

    pub fn codex_mut(&mut self) -> Option<&mut CodexOptions> {
        self.options.codex_mut()
    }

    /// Pi's options; nothing chosen for a profile of another agent.
    pub fn pi(&self) -> PiOptions {
        self.options.pi().cloned().unwrap_or_default()
    }

    pub fn pi_mut(&mut self) -> Option<&mut PiOptions> {
        self.options.pi_mut()
    }

    /// OpenCode's options; nothing chosen for a profile of another agent.
    pub fn opencode(&self) -> OpenCodeOptions {
        self.options.opencode().cloned().unwrap_or_default()
    }

    pub fn opencode_mut(&mut self) -> Option<&mut OpenCodeOptions> {
        self.options.opencode_mut()
    }

    /// Cursor CLI's options; nothing chosen for a profile of another agent.
    pub fn cursor(&self) -> CursorOptions {
        self.options.cursor().cloned().unwrap_or_default()
    }

    pub fn cursor_mut(&mut self) -> Option<&mut CursorOptions> {
        self.options.cursor_mut()
    }

    /// Antigravity's options; nothing chosen for a profile of another agent.
    pub fn antigravity(&self) -> AntigravityOptions {
        self.options.antigravity().cloned().unwrap_or_default()
    }

    pub fn antigravity_mut(&mut self) -> Option<&mut AntigravityOptions> {
        self.options.antigravity_mut()
    }

    /// A command agent's options; nothing chosen for a profile of another
    /// agent.
    pub fn generic(&self) -> GenericOptions {
        self.options.generic().cloned().unwrap_or_default()
    }
}

/// What a session learned from its agent's listing, kept on the session so a
/// window opened later knows it too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Learned {
    /// The conversation the session's process moved to.
    Conversation(String),
    /// The process that holds the session's conversation.
    Pid(u32),
}

/// Optional integrations beyond the shared terminal and prompt.
pub struct Capabilities {
    pub command_probe: bool,
    pub usage_limits: bool,
    pub shell_bang: bool,
}

type Listing = std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<Vec<tsumugi_model::Running>, String>> + Send>,
>;

type Probe<T> = std::pin::Pin<Box<dyn std::future::Future<Output = Option<Vec<T>>> + Send>>;

type ContextProbe = std::pin::Pin<Box<dyn std::future::Future<Output = Option<(u64, u64)>> + Send>>;

/// A single model call with separate cache counts and no reported window.
fn count_call(
    stats: &mut tsumugi_model::ConversationStats,
    input: Option<u64>,
    output: Option<u64>,
    read: Option<u64>,
    write: Option<u64>,
) {
    if let Some(tokens) = tsumugi_model::Tokens::from_fresh_input(input, output, read, write) {
        if input.is_some() || read.is_some() || write.is_some() {
            stats.context_used = Some(tokens.input);
        }
        stats.accumulate_tokens(tokens);
    }
}

/// A provider reader produces the details the overview can display.
pub trait ConversationReader: Send {
    fn read(&mut self) -> crate::links::Links;
    /// A stamp of the files the reader follows, when it can be checked
    /// cheaply. None asks the caller to keep reading every time.
    fn stamp(&self) -> Option<u64> {
        None
    }
    /// The inputs followed by [`Self::refresh_stats`] alone.
    fn stats_stamp(&self) -> Option<u64> {
        self.stamp()
    }
    fn messages(&self) -> Vec<tsumugi_model::conversation::Message> {
        Vec::new()
    }
    /// Where the latest turn begins in [`Self::messages`], when it began
    /// without words of the user's own and has already answered.
    fn turn_start(&self) -> usize {
        0
    }
    /// The calls the agent made of its own plan tool, whole, oldest first,
    /// for an agent whose plan is read from its transcript.
    fn plans(&self) -> Vec<crate::links::PlanCall> {
        Vec::new()
    }
    fn stats(&self) -> tsumugi_model::ConversationStats {
        tsumugi_model::ConversationStats::default()
    }
    /// Refresh only the transcript facts needed by a consumption total.
    fn refresh_stats(&mut self) -> tsumugi_model::ConversationStats {
        self.read();
        self.stats()
    }
    /// Take the last sample before a task stops polling this session.
    fn final_stats(&mut self) -> tsumugi_model::ConversationStats {
        self.refresh_stats()
    }
    /// The pictures the user's messages carried and the calls returned, for
    /// an agent that records them in the transcript.
    fn pictures(&mut self) -> crate::links::Pictures {
        crate::links::Pictures::default()
    }
    /// What the user typed that waits in the agent's queue.
    fn queued(&self) -> Vec<String> {
        Vec::new()
    }
}

/// What a session's transcript tells that its screen and its report may not.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Followed {
    /// Work it started, such as a subagent, still runs.
    pub running: bool,
    /// A question it asked of the user has no answer yet.
    pub asking: bool,
}

/// What follows the transcript of a session, read anew on each call.
pub trait WorkBehind: Send {
    fn follow(&mut self) -> Followed;
}

impl WorkBehind for claude::subagents::Behind {
    fn follow(&mut self) -> Followed {
        claude::subagents::Behind::follow(self)
    }
}

type DeveloperInstructions =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<Option<String>, String>> + Send>>;

type ConversationLookup =
    std::pin::Pin<Box<dyn std::future::Future<Output = Option<String>> + Send>>;

/// Why a session cannot start, as its agent's program tells of itself.
type Refusal = std::pin::Pin<Box<dyn std::future::Future<Output = Option<String>> + Send>>;

/// How to continue a copy of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fork {
    pub args: Vec<String>,
    /// The id the copy goes by, empty when the agent chooses it and Tsumugi
    /// learns it from the session.
    pub conversation: String,
}

/// A terminal agent owns its arguments, environment and optional integrations.
pub trait AgentAdapter: Sync {
    /// The agent this adapter starts, asks and reads.
    fn agent(&self) -> Agent;
    fn conversation_title_needs_lookup(&self, _title: &str) -> bool {
        false
    }

    fn conversation_matches_title(&self, title: &str, conversation: &str) -> bool {
        self.conversation_title(title).as_deref() == Some(conversation)
    }

    fn resolve_conversation(
        &self,
        _context: AgentContext,
        _cwd: PathBuf,
        _title: String,
    ) -> ConversationLookup {
        Box::pin(async { None })
    }

    /// The conversation begun in `cwd` since `since_ms`, for a session whose
    /// terminal title never names it, none of `taken` being it.
    fn discover_conversation(
        &self,
        _context: AgentContext,
        _home: PathBuf,
        _cwd: PathBuf,
        _since_ms: u64,
        _taken: Vec<String>,
    ) -> ConversationLookup {
        Box::pin(async { None })
    }

    fn developer_instructions(
        &self,
        _context: AgentContext,
        _cwd: PathBuf,
    ) -> DeveloperInstructions {
        Box::pin(async { Ok(None) })
    }

    /// Arguments that add Tsumugi's `instructions` to the agent's own, with
    /// any file written under the launch's `state` folder.
    fn instruction_args(&self, instructions: &str, state: &Path) -> Vec<String>;

    fn deliver(
        &self,
        _context: AgentContext,
        _cwd: PathBuf,
        _conversation: String,
        _envelope: String,
    ) -> DeliveryFuture {
        Box::pin(async { Err(DeliveryFailure::Unsupported) })
    }

    /// The prompt `text` with `images` named in it as the agent reads them:
    /// the first prompt it is started with, and a prompt typed into it when
    /// it takes no [`AgentAdapter::image_pastes`].
    fn image_prompt(&self, text: &str, images: &[PathBuf]) -> String;
    /// What is pasted into a running session, one paste for each image,
    /// for the agent to attach it; none when it is named in the prompt
    /// instead.
    fn image_pastes(&self, _images: &[PathBuf]) -> Vec<String> {
        Vec::new()
    }
    fn image_args(&self, _images: &[PathBuf]) -> Vec<String> {
        Vec::new()
    }
    fn program(&self) -> String;
    /// The variable naming the directory the agent's program keeps its
    /// state in, which a login of its own sets.
    fn state_variable(&self) -> &'static str;
    /// Whether a login of its own removes `name`, a variable known to
    /// carry a login or to move the agent's state, or one of their families,
    /// even when a shell's startup files set it again.
    fn denies(&self, name: &str) -> bool;
    /// What a login of its own in `home` sets last, which the profile's
    /// launch cannot set: the state variable naming `home`, unless the agent
    /// keeps its state in more than one place.
    fn own_login_variables(&self, home: &Path) -> Vec<(String, String)> {
        vec![(self.state_variable().into(), home.display().to_string())]
    }
    /// Whether a login of its own removes `name` from what the agent
    /// inherits, unless the profile's launch sets it: those it
    /// [denies](AgentAdapter::denies), unless the agent reads credentials
    /// from more variables than a list of them could keep up with, and only
    /// those known to be harmless are left.
    fn removes(&self, name: &str) -> bool {
        self.denies(name)
    }
    /// The variables a login of its own sets whose values from outside
    /// it are kept as well, under [`login::OUTSIDE`], for what the agent
    /// runs to be given back.
    fn kept_outside(&self) -> &'static [&'static str] {
        &[]
    }
    /// What starts the CLI's own login, which the user goes through in a
    /// terminal.
    fn login_args(&self) -> Vec<String>;
    /// What asks the CLI whether `context`'s login is logged in, without
    /// logging in or out.
    fn status_args(&self, context: &AgentContext) -> Vec<String>;
    /// Whether the CLI is logged in, as it answered [`AgentAdapter::status_args`]
    /// with the exit status `code` and `out` on its output.
    fn standing(&self, code: Option<i32>, _out: &str) -> tsumugi_model::profile::LoginStanding {
        login::by_status(code)
    }
    /// Why a session of `context` cannot start in `dir`, as the agent's
    /// program, asked as the session would start it, tells of itself; none
    /// when it can, or tells nothing tsumugi can read.
    fn refusal(&self, _context: AgentContext, _dir: PathBuf) -> Refusal {
        Box::pin(async { None })
    }
    /// What a login of its own starts the program with, ahead of
    /// tsumugi's arguments.
    fn own_login_args(&self) -> Vec<String> {
        Vec::new()
    }
    /// What starts the agent with `args` as `context` says: the program,
    /// its arguments, and `env` with the agent's own variables and then the
    /// launch's, in the state directory of `context`'s login.
    fn launch(
        &self,
        context: &AgentContext,
        args: Vec<String>,
        env: Vec<(String, String)>,
    ) -> crate::Started {
        let env = env.into_iter().chain(self.environment()).collect();
        own_login::started(self, context, args, env)
    }
    fn capabilities(&self) -> Capabilities;
    /// The short and weekly limits shared by launches of this model.
    fn usage_windows(&self, _model: &str) -> (usage::Window, usage::Window) {
        (usage::Window::Session, usage::Window::Week)
    }

    fn usage_url(&self) -> Option<&'static str> {
        None
    }
    fn builtin_commands(&self) -> Vec<crate::commands::Command> {
        Vec::new()
    }
    fn commands(&self, _context: AgentContext, _dir: PathBuf) -> Probe<crate::commands::Command> {
        Box::pin(async { None })
    }
    /// The models the provider accepts, asked of it in `dir` as `context` starts it.
    fn models(&self, context: AgentContext, dir: PathBuf) -> Probe<tsumugi_model::ProviderModel> {
        self.models_within(context, dir, crate::commands::PROBE_TIMEOUT)
    }
    /// [`AgentAdapter::models`], given up after `timeout`.
    fn models_within(
        &self,
        _context: AgentContext,
        _dir: PathBuf,
        _timeout: std::time::Duration,
    ) -> Probe<tsumugi_model::ProviderModel> {
        Box::pin(async { None })
    }
    fn usage(&self, _context: AgentContext, _home: PathBuf) -> Probe<crate::usage::Limit> {
        Box::pin(async { None })
    }
    /// How full the context of `session`'s conversation, run on `model`, is,
    /// for an agent whose transcript does not say.
    fn context(
        &self,
        _context: AgentContext,
        _session: &tsumugi_model::Session,
        _model: Option<String>,
    ) -> ContextProbe {
        Box::pin(async { None })
    }
    fn transcript(
        &self,
        _context: &AgentContext,
        _home: &Path,
        _session: &tsumugi_model::Session,
    ) -> Option<Box<dyn ConversationReader>> {
        None
    }
    /// What follows the work a session leaves running behind a turn that
    /// ended, and the question it asks of the user, where its agent writes
    /// them into its transcript.
    fn work_behind(
        &self,
        _context: &AgentContext,
        _home: &Path,
        _session: &tsumugi_model::Session,
    ) -> Option<Box<dyn WorkBehind>> {
        None
    }
    fn list_sessions(&self, _context: AgentContext) -> Listing {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn follow(
        &self,
        _own: &mut [tsumugi_model::Session],
        _listed: Vec<tsumugi_model::Running>,
    ) -> Vec<(u128, Learned)> {
        Vec::new()
    }
    /// The arguments that continue the conversation `conversation` in a new
    /// session, run as `context` says; none for an agent that cannot.
    fn resume_args(&self, _context: &AgentContext, _conversation: &str) -> Option<Vec<String>> {
        None
    }
    /// The arguments that continue a copy of the conversation
    /// `conversation` in a new session, leaving the conversation itself as
    /// it is, with the id the copy goes by when the agent lets the caller
    /// choose it; none for an agent that cannot.
    fn fork_args(&self, _context: &AgentContext, _conversation: &str) -> Option<Fork> {
        None
    }
    /// What the conversation `past` says, read from the file it is kept in.
    fn preview(&self, _past: &tsumugi_model::Past) -> Option<tsumugi_model::Preview> {
        None
    }
    /// The first turn of the conversation `past` that holds `words`, cut
    /// around them, and how many of its turns do, read from the file it is
    /// kept in; none when no turn does or it is kept in no file.
    fn search(
        &self,
        _past: &tsumugi_model::Past,
        _words: &Words,
    ) -> Option<(tsumugi_model::Turn, usize)> {
        None
    }
    /// The conversations the agent kept that ran in `dir`, or in any
    /// directory when none is given, `home` being the user's home.
    fn past(
        &self,
        _context: &AgentContext,
        _home: &Path,
        _dir: Option<&Path>,
    ) -> Vec<tsumugi_model::Past> {
        Vec::new()
    }
    fn conversation(&self) -> String {
        String::new()
    }
    fn conversation_title(&self, _title: &str) -> Option<String> {
        None
    }
    fn start_args(
        &self,
        context: &AgentContext,
        name: &str,
        conversation: &str,
        prompt: &str,
    ) -> Vec<String>;
    /// Arguments that tie the agent to tsumugi, `program` being tsumugi's own
    /// command and `state` the folder this instance keeps its state in, where
    /// what the agent loads may be written.
    fn integration_args(&self, _program: &Path, _state: &Path) -> Vec<String> {
        Vec::new()
    }
    /// [`Self::integration_args`] for the agent `context` starts, which may
    /// run more or less than another release of it does.
    fn integration_args_for(
        &self,
        _context: &AgentContext,
        program: &Path,
        state: &Path,
    ) -> Vec<String> {
        self.integration_args(program, state)
    }
    fn environment(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// The prompts sent in `project` that the agent keeps to recall, as
    /// `context`'s login keeps them, `home` being the user's home.
    fn history(&self, _context: &AgentContext, _home: &Path, _project: &Path) -> Vec<String> {
        Vec::new()
    }
    /// The prompt the agent suggests in its input box, read from `rows`, its
    /// screen with the styles as escape sequences; none for an agent that
    /// suggests none.
    fn suggested_prompt(&self, _rows: &[String]) -> Option<String> {
        None
    }
    /// Whether a dialog holds the keys on `screen`, by its agent's rules.
    fn dialog_open(&self, screen: &[String]) -> bool {
        rules::dialog_open(self.agent(), screen)
    }
    /// Whether a session just started is ready for its first prompt, as its
    /// screen shows, and by which rule; by default as [`readiness`] tells
    /// from its state.
    fn judge_startup(&self, screen: &[String]) -> Judgement<tsumugi_model::StartupReadiness> {
        self.judge_state(screen).then(readiness)
    }
    /// How a session stands by its screen, and by which rule, by its agent's
    /// rules.
    fn judge_state(&self, screen: &[String]) -> Judgement<tsumugi_model::State> {
        rules::judge_state(self.agent(), screen)
    }
    fn startup_readiness(&self, screen: &[String]) -> Option<tsumugi_model::StartupReadiness> {
        self.judge_startup(screen).value
    }
    fn screen_state(&self, screen: &[String]) -> Option<tsumugi_model::State> {
        self.judge_state(screen).value
    }
    fn rename_command(&self, _name: &str) -> Option<String> {
        None
    }
}

/// Whether a session whose screen shows `state` has started: ready at its
/// prompt or in a turn, or held at a question; none while it shows neither.
pub(crate) fn readiness(state: tsumugi_model::State) -> Option<tsumugi_model::StartupReadiness> {
    use tsumugi_model::{StartupReadiness, State, Wait};
    match state {
        State::Idle | State::Working | State::Background => Some(StartupReadiness::Ready),
        State::Waiting(Wait::Permission) => Some(StartupReadiness::AwaitingPermission),
        State::Waiting(Wait::Input) => Some(StartupReadiness::AwaitingInput),
        _ => None,
    }
}

pub fn adapter(agent: Agent) -> &'static dyn AgentAdapter {
    match agent {
        Agent::Claude => &claude::Claude,
        Agent::Codex => &codex::Codex,
        Agent::Pi => &pi::Pi,
        Agent::OpenCode => &opencode::OpenCode,
        Agent::Cursor => &cursor::Cursor,
        Agent::Antigravity => &antigravity::Antigravity,
        Agent::Generic => &generic::Generic,
    }
}

/// What starts the agent of `context` with `args`, as `context` says.
pub fn launch_in(
    context: &AgentContext,
    args: Vec<String>,
    env: Vec<(String, String)>,
) -> crate::Started {
    adapter(context.agent()).launch(context, args, env)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{program, recorded, screen, started};
    use tsumugi_model::Agent;

    #[test]
    fn a_conversation_kept_carries_the_shell_line_that_resumes_it() {
        let past = |id: &str, cwd: &str| tsumugi_model::Past {
            id: id.into(),
            cwd: cwd.into(),
            ..Default::default()
        };
        let own = kept_in(
            &AgentContext::builtin(Agent::Claude),
            vec![past("c1", "/my repo")],
        );
        assert_eq!(own[0].command, "cd '/my repo' && claude --resume c1");
        let login = AgentContext {
            home: Some("/w/codex".into()),
            ..AgentContext::builtin(Agent::Codex)
        };
        let kept = kept_in(&login, vec![past("c1", "/r")]);
        assert!(
            kept[0]
                .command
                .starts_with("cd /r && CODEX_HOME=/w/codex codex resume c1"),
            "{}",
            kept[0].command
        );
    }

    #[test]
    fn only_some_agents_fork_a_conversation() {
        for (agent, forks) in [
            (Agent::Claude, true),
            (Agent::Codex, true),
            (Agent::Pi, true),
            (Agent::OpenCode, false),
            (Agent::Cursor, false),
            (Agent::Antigravity, false),
        ] {
            let context = AgentContext::builtin(agent);
            assert_eq!(
                adapter(agent).fork_args(&context, "c1").is_some(),
                forks,
                "{agent:?}"
            );
        }
    }

    #[test]
    fn each_agent_s_adapter_names_its_agent() {
        for agent in Agent::ALL {
            assert_eq!(adapter(agent).agent(), agent);
        }
    }

    #[test]
    fn a_variable_is_the_launch_s_before_tsumugi_s_own() {
        let mut context = AgentContext::builtin(Agent::Codex);
        assert_eq!(
            context.variable("HOME"),
            std::env::var_os("HOME").map(PathBuf::from)
        );
        assert_eq!(context.variable("TSUMUGI_TEST_NEVER_SET"), None);
        context
            .launch
            .env
            .insert("HOME".into(), "/launch/home".into());
        assert_eq!(context.variable("HOME"), Some("/launch/home".into()));
    }

    #[test]
    fn a_screen_s_state_tells_whether_a_session_has_started() {
        use tsumugi_model::{StartupReadiness, State, Wait};
        for (state, readiness_is) in [
            (State::Idle, Some(StartupReadiness::Ready)),
            (State::Working, Some(StartupReadiness::Ready)),
            (State::Background, Some(StartupReadiness::Ready)),
            (
                State::Waiting(Wait::Permission),
                Some(StartupReadiness::AwaitingPermission),
            ),
            (
                State::Waiting(Wait::Input),
                Some(StartupReadiness::AwaitingInput),
            ),
            (State::Waiting(Wait::Other("x".into())), None),
            (State::Starting, None),
            (State::Done, None),
            (State::Failed, None),
        ] {
            assert_eq!(readiness(state.clone()), readiness_is, "{state:?}");
        }
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    async fn a_command_run_to_its_end_gives_its_status_and_what_it_printed() {
        let (dir, p) = program("cli", "pwd\necho oops >&2\nexit 3");
        let out = output(started(&p, &[]), dir.path(), Duration::from_secs(5))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(out.status.code(), Some(3));
        let printed = String::from_utf8_lossy(&out.stdout).into_owned();
        assert_eq!(
            Path::new(printed.trim()).canonicalize().unwrap(),
            dir.path().canonicalize().unwrap()
        );
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    async fn a_command_that_does_not_end_in_time_gives_nothing() {
        let (dir, p) = program("cli", "exec sleep 30");
        let out = output(started(&p, &[]), dir.path(), Duration::from_millis(200)).await;
        assert!(matches!(out, Ok(None)));
    }

    #[tokio::test]
    async fn a_command_that_cannot_start_says_why() {
        let missing = started(Path::new("/nonexistent/tsumugi-test-cli"), &[]);
        let out = output(missing, Path::new("/"), Duration::from_secs(5)).await;
        assert!(matches!(out, Err(e) if e.kind() == std::io::ErrorKind::NotFound));
    }
    #[test]
    fn images_are_prepared_for_the_receiving_agent_only_when_sent() {
        let images = vec![
            PathBuf::from("/tmp/my shot.png"),
            PathBuf::from("/tmp/two.png"),
        ];
        let claude = adapter(Agent::Claude);
        // Started with a first prompt, Claude Code reads the images it names.
        assert_eq!(
            claude.image_prompt("look", &images),
            "look @\"/tmp/my shot.png\" @\"/tmp/two.png\""
        );
        assert_eq!(
            claude.image_pastes(&images),
            ["\"/tmp/my shot.png\"", "\"/tmp/two.png\""]
        );
        let codex = adapter(Agent::Codex);
        assert_eq!(codex.image_prompt("look", &images), "look");
        assert_eq!(
            codex.image_pastes(&images),
            ["\"/tmp/my shot.png\"", "\"/tmp/two.png\""]
        );
        assert_eq!(
            codex.image_args(&images),
            ["--image", "/tmp/my shot.png", "--image", "/tmp/two.png"]
        );
        assert_eq!(claude.image_prompt("", &[]), "");
    }

    #[test]
    fn each_agent_starts_as_its_own_launch_says_its_variables_under_the_launch_s() {
        let context = AgentContext {
            launch: Launch {
                command: vec!["/opt/codex".into()],
                env: [("CODEX_HOME".to_string(), "/c".to_string())].into(),
                ..Launch::default()
            },
            ..AgentContext::builtin(Agent::Codex)
        };
        let (program, args, env) = launch_in(&context, vec!["exec".into()], Vec::new());
        assert_eq!(
            (program.as_str(), args),
            ("/opt/codex", vec!["exec".to_string()])
        );
        assert_eq!(env, [("CODEX_HOME".to_string(), "/c".to_string())]);
        let (program, _, env) = adapter(Agent::Claude).launch(
            &AgentContext {
                shell: "/bin/zsh".into(),
                ..AgentContext::builtin(Agent::Claude)
            },
            Vec::new(),
            vec![("A".into(), "1".into())],
        );
        assert_eq!(program, crate::claude::claude_program());
        assert_eq!(env.first(), Some(&("A".to_string(), "1".to_string())));
        assert_eq!(env.len(), 1 + crate::claude::ENV.len());
    }

    #[test]
    fn usage_settings_open_the_account_page_for_each_agent() {
        assert_eq!(
            adapter(Agent::Claude).usage_url(),
            Some("https://claude.ai/settings/usage")
        );
        assert_eq!(
            adapter(Agent::Codex).usage_url(),
            Some("https://chatgpt.com/settings/usage")
        );
    }
    #[test]
    fn codex_receives_only_its_own_options_and_preserves_flag_like_prompts() {
        let mut context = AgentContext::builtin(Agent::Codex);
        context.codex_mut().unwrap().model = "codex-model".into();
        let a = adapter(Agent::Codex);
        assert_eq!(
            a.start_args(&context, "fix", "", "--help"),
            ["--no-alt-screen", "--model", "codex-model", "--", "--help"]
        );
        assert_eq!(
            a.start_args(&AgentContext::builtin(Agent::Codex), "fix", "", "read"),
            ["--no-alt-screen", "--", "read"]
        );
        assert!(a.conversation().is_empty());
        assert!(a.capabilities().command_probe);
        assert!(!a.capabilities().shell_bang);
    }
    #[tokio::test]
    async fn unsupported_integrations_never_start_claude_for_codex() {
        let a = adapter(Agent::Codex);
        assert!(
            !a.integration_args(Path::new("/unused/tsumugi"), Path::new("/unused"))
                .is_empty()
        );
        assert!(a.environment().is_empty());
        assert!(
            a.history(
                &AgentContext::builtin(Agent::Codex),
                Path::new("/unused"),
                Path::new("/unused")
            )
            .is_empty()
        );
        assert!(
            a.list_sessions(AgentContext::builtin(Agent::Codex))
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            a.transcript(
                &AgentContext::builtin(Agent::Codex),
                Path::new("/unused"),
                &Default::default()
            )
            .is_none()
        );
    }

    #[test]
    fn claude_keeps_its_conversation_options_and_integrations() {
        let a = adapter(Agent::Claude);
        assert_eq!(
            a.start_args(&AgentContext::builtin(Agent::Claude), "fix", "uuid", "read"),
            ["--name", "fix", "--session-id", "uuid", "--", "read"]
        );
        assert!(!a.conversation().is_empty());
        assert!(a.capabilities().command_probe);
        assert!(a.capabilities().shell_bang);
    }

    #[test]
    fn claude_reads_the_conversation_of_a_session_that_moved_from_where_it_started() {
        let home = tempfile::tempdir().unwrap();
        let context = AgentContext {
            home: Some(home.path().into()),
            ..AgentContext::builtin(Agent::Claude)
        };
        let kept = crate::claude::places::transcript(&context, home.path(), Path::new("/r"), "c1");
        std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
        let prompt = serde_json::json!({
            "type": "user",
            "message": {"role": "user", "content": "fix the tree"},
        });
        std::fs::write(&kept, format!("{prompt}\n")).unwrap();
        let session = tsumugi_model::Session {
            agent: Agent::Claude,
            session_id: "c1".into(),
            cwd: "/r-wt/fix".into(),
            started_in: Some("/r".into()),
            ..Default::default()
        };
        let mut reader = adapter(Agent::Claude)
            .transcript(&context, home.path(), &session)
            .unwrap();
        reader.read();
        assert!(!reader.messages().is_empty());
    }

    #[test]
    fn claude_startup_classification_requires_a_live_prompt_or_human_decision() {
        use tsumugi_model::StartupReadiness::*;
        let claude = adapter(Agent::Claude);
        assert_eq!(
            claude.startup_readiness(&screen("Trust this project?\n1. Yes\n2. No")),
            Some(AwaitingTrust)
        );
        assert_eq!(
            claude.startup_readiness(&screen("Do you want to allow this tool?\n1. Yes\n2. No")),
            Some(AwaitingPermission)
        );
        assert_eq!(
            claude.startup_readiness(&screen("Starting Claude Code...")),
            None
        );
        assert_eq!(claude.startup_readiness(&screen("────────────────────────────────────\n❯ Try something\n────────────────────────────────────")), Some(Ready));
        assert_eq!(claude.startup_readiness(&screen("Trust this project?\n1. Yes\n2. No\n────────────────────────────────────\n❯ Ask Claude\n────────────────────────────────────")), Some(Ready));
        assert_eq!(
            claude.startup_readiness(&screen(
                "Do you trust the files in this folder?\n1. Yes\n2. No"
            )),
            Some(AwaitingTrust)
        );
    }

    #[test]
    fn a_claude_dialog_open_at_startup_awaits_the_user_s_input() {
        use tsumugi_model::StartupReadiness::*;
        let claude = adapter(Agent::Claude);
        assert_eq!(
            claude.startup_readiness(&recorded("dev-channels")),
            Some(AwaitingInput)
        );
        assert_eq!(
            claude.startup_readiness(&recorded("model")),
            Some(AwaitingInput)
        );
    }

    #[test]
    fn a_named_claude_session_is_ready_while_it_works_and_awaits_a_picker_opened_above() {
        use tsumugi_model::StartupReadiness::*;
        let claude = adapter(Agent::Claude);
        assert_eq!(
            claude.startup_readiness(&recorded("working-named")),
            Some(Ready)
        );
        assert_eq!(
            claude.startup_readiness(&recorded("model-while-working-named")),
            Some(AwaitingInput)
        );
    }

    #[test]
    fn claude_s_start_is_read_by_the_rule_named() {
        use tsumugi_model::StartupReadiness::*;
        let claude = adapter(Agent::Claude);
        for (shown, readiness, rule) in [
            (
                screen("Trust this project?\n1. Yes\n2. No"),
                Some(AwaitingTrust),
                "claude.trust_asked",
            ),
            (
                screen("Do you want to allow this tool?\n1. Yes\n2. No"),
                Some(AwaitingPermission),
                "claude.permission_asked",
            ),
            (recorded("input"), Some(Ready), "claude.input_box_ready"),
            (recorded("working"), Some(Ready), "claude.input_box_ready"),
            (recorded("model"), Some(AwaitingInput), "claude.dialog_open"),
            (
                screen("Starting Claude Code..."),
                None,
                "claude.nothing_yet",
            ),
        ] {
            let judged = claude.judge_startup(&shown);
            assert_eq!(
                (judged.value, judged.verdict.rule.as_str()),
                (readiness, rule),
                "{shown:?}"
            );
        }
        assert!(claude.judge_startup(&[]).verdict.default);
        let trust = claude.judge_startup(&screen("Trust this project?\n1. Yes\n2. No"));
        assert_eq!(trust.verdict.evidence[0].text, "Trust this project?");
    }

    #[test]
    fn claude_is_ready_once_the_development_channels_warning_is_confirmed() {
        let claude = adapter(Agent::Claude);
        assert_eq!(
            claude.startup_readiness(&recorded("dev-channels-confirmed")),
            Some(tsumugi_model::StartupReadiness::Ready)
        );
    }
}
