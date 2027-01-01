use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{AgentPermissions, SessionId};

/// The program that owns a session's conversation.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    #[default]
    Claude,
    Codex,
    Pi,
    OpenCode,
    Cursor,
    Antigravity,
    // Any other command-line agent, started as its profile names it. Not a
    // doc comment: that would turn the schema's list of agents into a list of
    // described cases.
    Generic,
}

impl Agent {
    /// The agents Tsumugi comes with a profile for: every one but the command
    /// agent, which has no program of its own to start.
    pub const BUILTIN: [Self; 6] = [
        Self::Claude,
        Self::Codex,
        Self::Pi,
        Self::OpenCode,
        Self::Cursor,
        Self::Antigravity,
    ];

    pub const ALL: [Self; 7] = [
        Self::Claude,
        Self::Codex,
        Self::Pi,
        Self::OpenCode,
        Self::Cursor,
        Self::Antigravity,
        Self::Generic,
    ];
    pub const fn key(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Pi => "pi",
            Self::OpenCode => "opencode",
            Self::Cursor => "cursor",
            Self::Antigravity => "antigravity",
            Self::Generic => "generic",
        }
    }

    /// What the user calls the agent.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Pi => "Pi",
            Self::OpenCode => "OpenCode",
            Self::Cursor => "Cursor CLI",
            Self::Antigravity => "Antigravity",
            Self::Generic => "Command",
        }
    }

    /// The agent after this one, going round to the first after the last.
    pub fn next(self) -> Self {
        let at = Self::ALL.iter().position(|a| *a == self).unwrap_or(0);
        Self::ALL[(at + 1) % Self::ALL.len()]
    }

    /// The agent before this one, going round to the last before the first.
    pub fn prev(self) -> Self {
        let at = Self::ALL.iter().position(|a| *a == self).unwrap_or(0);
        Self::ALL[(at + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    /// The key that stops the turn the agent is working on and leaves the
    /// agent running; none when no key is known to do that and nothing else.
    ///
    /// `Ctrl+C` is never one: where an agent takes it for stopping a turn, it
    /// also ends the agent once pressed again or at an empty prompt, so a key
    /// pressed twice by mistake would take the session away. Cursor stops a
    /// turn on it alone, and a program of another kind has no key Tsumugi
    /// knows of.
    pub fn interrupt_key(self) -> Option<crate::Key> {
        match self {
            Self::Claude | Self::Codex | Self::Antigravity | Self::OpenCode | Self::Pi => {
                Some(crate::Key::new("Escape"))
            }
            Self::Cursor | Self::Generic => None,
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        match key {
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            "pi" => Some(Self::Pi),
            "opencode" => Some(Self::OpenCode),
            "cursor" => Some(Self::Cursor),
            "antigravity" => Some(Self::Antigravity),
            "generic" => Some(Self::Generic),
            _ => None,
        }
    }
}

pub fn offers_bot_side_chat(state: &State, belongs_to_bot: bool) -> bool {
    belongs_to_bot && matches!(state, State::Working)
}

/// Whether a prompt the user sends to a session of `agent` in `state` waits in
/// the work host's queue rather than being typed now. `queue_pending` says
/// that earlier prompts of the session are still to be taken in, which a later
/// one must not overtake. One that answers a wait is typed at once, and so is
/// one to a session whose turn failed: those waiting stay until a turn ends
/// well, and it is what starts one.
///
/// Claude Code keeps a queue of its own, which Tsumugi reads. Nothing is known
/// of the turns of a command session.
pub fn host_queues_prompt(
    agent: Agent,
    state: &State,
    answers_wait: bool,
    queue_pending: bool,
) -> bool {
    !answers_wait
        && !matches!(agent, Agent::Claude | Agent::Generic)
        && *state != State::Failed
        && (*state == State::Working || queue_pending)
}

/// What the list of a session's queued messages says and offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueWords {
    /// Whether **Send now** is offered: the agent has a key that stops a turn
    /// and nothing more.
    pub send_now: bool,
    /// When the agent takes the messages in.
    pub note: String,
}

/// The words of the queue of a session of `agent`; none for an agent not
/// known, which is offered nothing.
pub fn queue_words(agent: Option<Agent>) -> QueueWords {
    let send_now = agent.is_some_and(|agent| agent.interrupt_key().is_some());
    let name = agent.map_or("the agent", Agent::label);
    let note = if agent == Some(Agent::Claude) {
        format!("{name} takes these in at its next step.")
    } else {
        format!("These are sent to {name} one a turn, as its turns end.")
    };
    let note = if send_now && agent != Some(Agent::Claude) {
        format!(
            "{note} Send now adds text at the next step without stopping work when possible. Otherwise it stops the turn first."
        )
    } else if send_now {
        format!("{note} Send now stops what it is doing and sends all of them.")
    } else {
        note
    };
    QueueWords { send_now, note }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoNudge {
    pub consecutive_nudges: u32,
    pub max_nudges: u32,
}

/// An agent session tsumugi runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// Tsumugi's record of the session, for one Tsumugi started.
    pub delegation: Option<SessionId>,
    /// The code its record keeps; none for one started before codes were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<crate::SessionCode>,
    /// The session that opened this one; none for one the user started.
    pub parent: Option<SessionId>,
    /// The session whose consultation this Home Chat is handling this turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consulting_for: Option<SessionId>,
    /// Whether the session that opened it asked that it be shown to the user.
    #[serde(default)]
    pub show: bool,
    pub agent: Agent,
    /// The profile it started from, and the folder of that profile's own it
    /// runs in, none for its agent's own environment; the agent's own
    /// profile for one started before sessions were.
    pub profile: crate::profile::ProfileId,
    pub home: Option<PathBuf>,
    /// What its profile was called when it started, as the settings it
    /// started with say; empty while that is not known.
    #[serde(default)]
    pub profile_name: String,
    /// The model the session runs, in its agent's own terms: the one its
    /// conversation last reported, else the one it was started with; empty
    /// while neither is known, as for a session on its agent's default that
    /// has not been read. Left off the wire when empty, so a client that
    /// does not know the field reads a listing as before.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The effort the session started with, before any changes in its conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Which session this is: the daemon's id.
    pub id: String,
    /// The conversation's id; empty until the conversation tells it.
    pub session_id: String,
    /// The process the session runs in, as Claude Code lists it; unknown
    /// until it is listed.
    pub pid: Option<u32>,
    pub name: String,
    /// Where it works: the directory it started in, or the worktree its
    /// agent moved to since.
    pub cwd: PathBuf,
    /// The directory it started in, where its agent keeps its conversation,
    /// once its agent has moved elsewhere; none while it works there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_in: Option<PathBuf>,
    pub state: State,
    /// First continuous observation of work by this host, in Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_since_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_nudge: Option<AutoNudge>,
    /// What its program said with the state it last reported, if anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_message: Option<String>,
    /// When the session started, in milliseconds since the Unix epoch.
    pub started_ms: Option<u64>,
    /// The most recent input sent through Tsumugi, kept on the daemon session.
    pub last_input_ms: Option<u64>,
    pub permissions: AgentPermissions,
    /// Whether the session runs with tsumugi's editor as its external editor,
    /// so that asking it for its input hands the input to the window; false
    /// when that is not known, as for one started by an earlier version.
    pub tsumugi_editor: bool,
    /// The daemon id of the interrupted session it was brought back for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_from: Option<String>,
    /// Why nothing runs for it though it is listed: a session that is
    /// restarted or woken takes its place. None for a session that runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest: Option<Rest>,
    /// How its program left when it exited on its own; none for one that
    /// runs, one that slept, or one whose exit was not seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<Exit>,
    /// The bot this session was opened as a Home Chat for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_chat: Option<String>,
    /// The bot ID explicitly selected when starting this session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_as: Option<String>,
    /// For the leader of a task that a session queued: who requested it and
    /// which session holds its reports now ([`Requester`]); none for any
    /// other session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requester: Option<crate::Requester>,
}

/// Why a listed session runs no program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rest {
    /// Its program exited, cleanly or not, without being ended from Tsumugi.
    Exited,
    /// Tsumugi stopped its program as it had been done and left alone for a
    /// while; focusing it or sending to it wakes it.
    Hibernated,
}

/// How the program of a session left when it exited on its own: when, and
/// the last lines on its screen, which tell why. The terminal host reports no
/// exit code, so this is all there is to say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exit {
    /// When it was seen to have exited, in milliseconds since the Unix epoch.
    pub at_ms: u64,
    /// The last non-blank lines of its screen, a line a row.
    pub tail: String,
}

/// How many of the last lines of a screen a [`Exit`] keeps.
pub const EXIT_TAIL_LINES: usize = 12;
/// The most characters of those lines it keeps, the end of them.
pub const EXIT_TAIL_CHARS: usize = 1500;

impl Exit {
    /// The exit seen at `at_ms` of a program whose screen held `screen`.
    pub fn seen(at_ms: u64, screen: &[String]) -> Self {
        let lines: Vec<&str> = screen
            .iter()
            .map(|line| line.trim_end())
            .filter(|line| !line.trim().is_empty())
            .collect();
        let tail = lines[lines.len().saturating_sub(EXIT_TAIL_LINES)..].join("\n");
        let skipped = tail.chars().count().saturating_sub(EXIT_TAIL_CHARS);
        Self {
            at_ms,
            tail: tail.chars().skip(skipped).collect(),
        }
    }

    /// How long it ran before it exited, said for the banner of a session
    /// started at `started_ms`.
    pub fn said(&self, started_ms: Option<u64>) -> String {
        match started_ms.map(|started| self.at_ms.saturating_sub(started)) {
            Some(ms) if ms < 1000 => "Its program exited as it started.".into(),
            Some(ms) if ms < 120_000 => {
                format!("Its program exited {} s after it started.", ms / 1000)
            }
            Some(ms) => format!("Its program exited after {} min.", ms / 60_000),
            None => "Its program exited.".into(),
        }
    }
}

impl Rest {
    /// The reason in one word.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Exited => "exited",
            Self::Hibernated => "hibernated",
        }
    }

    /// The reason a word names.
    pub fn parse(word: &str) -> Option<Self> {
        [Self::Exited, Self::Hibernated]
            .into_iter()
            .find(|rest| rest.word() == word)
    }
}

/// Whole minutes of work, allowing for a client clock behind the host.
pub fn work_elapsed(since_ms: u64, now_ms: u64) -> String {
    let minutes = now_ms.saturating_sub(since_ms) / 60_000;
    if minutes < 60 {
        format!("{minutes}m")
    } else {
        format!("{}h{:02}m", minutes / 60, minutes % 60)
    }
}

impl Session {
    /// Whether a turn of it is under way, at work or waiting on an answer.
    pub fn at_turn(&self) -> bool {
        self.rest.is_none()
            && matches!(
                self.state,
                State::Working | State::Waiting(_) | State::Starting
            )
    }

    /// Whether what is read as queued for it is to be listed. Claude Code's
    /// queue is read from its transcript, which can tell of one already taken
    /// in once the turn is over. The host's is current whenever it holds
    /// something.
    pub fn lists_queue(&self) -> bool {
        self.at_turn() || (self.rest.is_none() && self.agent != Agent::Claude)
    }

    /// The launch choice only applies until the conversation switches models.
    pub fn launch_effort(&self, stats: Option<&crate::ConversationStats>) -> Option<&str> {
        self.effort
            .as_deref()
            .filter(|e| !e.trim().is_empty() && !stats.is_some_and(|s| s.model_changed))
    }

    /// Grouping never grants a consultant the rights of an opener.
    pub fn grouping_parent(&self) -> Option<SessionId> {
        if self.home_chat.is_none() {
            return self.parent;
        }
        self.consulting_for.filter(|_| {
            self.rest.is_none()
                && matches!(
                    self.state,
                    State::Starting | State::Working | State::Background
                )
        })
    }

    /// Whether it is a worker: another session opened it for its work, and
    /// its turns that end are reported to that session. The leader of a task
    /// a session queued is none, as its turn that ended still waits for the
    /// user's word about merging.
    pub fn is_worker(&self) -> bool {
        self.home_chat.is_none() && self.parent.is_some() && self.requester.is_none()
    }

    /// The directory it started in, which its conversation is read and
    /// resumed from wherever it works now.
    pub fn started_dir(&self) -> &std::path::Path {
        self.started_in.as_deref().unwrap_or(&self.cwd)
    }

    /// Whether it can be put to sleep and woken into its conversation again:
    /// the host keeps a record of it, it told its conversation, it is not
    /// Cursor's or a command agent's, which cannot be resumed from Tsumugi,
    /// and it does not rest already.
    pub fn wakeable(&self) -> bool {
        self.rest.is_none()
            && self.delegation.is_some()
            && !self.session_id.is_empty()
            && !matches!(self.agent, Agent::Cursor | Agent::Generic)
    }

    /// Whether the session was started to read only.
    pub fn reads_only(&self) -> bool {
        self.permissions == AgentPermissions::ReadOnly
    }
}

/// A conversation Claude Code lists as held by a process running now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub session_id: String,
    pub pid: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Waiting(Wait),
    /// Started by tsumugi and not yet reported on: Claude Code runs no hooks
    /// before the folder is trusted, so it may be asking that.
    Starting,
    Working,
    /// Its turn ended, and work it started, as subagents or shells, still
    /// runs behind it and brings it back once it ends.
    Background,
    /// Waiting in Tsumugi's `wait` for a message, as a leader waits for its
    /// workers' reports, with nothing else of its own at work.
    Awaiting,
    #[default]
    Idle,
    Done,
    Failed,
}

impl State {
    /// Whether every key typed goes to the session as an answer.
    pub fn takes_every_key(&self) -> bool {
        matches!(self, State::Waiting(_) | State::Starting)
    }

    /// The state in one word.
    pub fn word(&self) -> &'static str {
        match self {
            State::Waiting(_) => "waiting",
            State::Starting => "starting",
            State::Working => "working",
            State::Background => "background",
            State::Awaiting => "awaiting",
            State::Idle => "idle",
            State::Done => "done",
            State::Failed => "failed",
        }
    }

    /// The state a program reported of itself in OSC 7501: its `state`,
    /// and for `blocked` what it waits on.
    pub fn reported(state: &str, kind: Option<&str>) -> State {
        match state {
            "working" => State::Working,
            "blocked" => State::Waiting(match kind {
                Some("permission") => Wait::Permission,
                Some("question") => Wait::Input,
                Some("auth") => Wait::Other("a login".into()),
                Some(other) => Wait::Other(other.to_string()),
                None => Wait::Other("an answer".into()),
            }),
            "done" => State::Done,
            "error" => State::Failed,
            _ => State::Idle,
        }
    }
}

/// What a waiting session is waiting for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wait {
    Permission,
    Input,
    Other(String),
}

impl std::fmt::Display for Wait {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Wait::Permission => f.write_str("permission prompt"),
            Wait::Input => f.write_str("waiting for input"),
            Wait::Other(s) => f.write_str(s),
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("cannot read the session list: {0}")]
pub struct ParseError(#[from] serde_json::Error);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    session_id: String,
    #[serde(default)]
    pid: Option<u32>,
    #[serde(default)]
    kind: Option<String>,
}

/// The conversations running in a terminal of their own, tsumugi's sessions
/// among them, from the output of `claude agents --json`.
pub fn parse_agents(json: &str) -> Result<Vec<Running>, ParseError> {
    let raws: Vec<Raw> = serde_json::from_str(json)?;
    Ok(raws
        .into_iter()
        .filter(|r| r.kind.as_deref() == Some("interactive"))
        .filter_map(|raw| {
            Some(Running {
                session_id: raw.session_id,
                pid: raw.pid?,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn queue_words_explain_steering() {
        for agent in [Agent::Antigravity, Agent::Codex, Agent::Pi, Agent::OpenCode] {
            let words = queue_words(Some(agent));
            assert!(words.send_now && words.note.contains("without stopping"));
        }
        assert!(!queue_words(Some(Agent::Generic)).send_now);
    }

    use super::*;

    #[test]
    fn claude_s_queue_is_listed_only_at_its_turn_and_the_host_s_whenever_it_runs() {
        let listed = |agent, state: State| {
            let session = Session {
                agent,
                state,
                ..Default::default()
            };
            session.lists_queue()
        };
        for state in [State::Working, State::Waiting(Wait::Input), State::Starting] {
            assert!(listed(Agent::Claude, state.clone()), "{state:?}");
        }
        for state in [State::Idle, State::Done, State::Failed] {
            assert!(!listed(Agent::Claude, state.clone()), "{state:?}");
            assert!(listed(Agent::Codex, state.clone()), "{state:?}");
        }
    }

    #[test]
    fn the_queue_s_words_name_the_agent_and_offer_send_now_only_where_it_can_stop_a_turn() {
        let claude = queue_words(Some(Agent::Claude));
        assert!(claude.send_now);
        assert_eq!(
            claude.note,
            "Claude Code takes these in at its next step. \
             Send now stops what it is doing and sends all of them."
        );
        let cursor = queue_words(Some(Agent::Cursor));
        assert!(!cursor.send_now);
        assert_eq!(
            cursor.note,
            "These are sent to Cursor CLI one a turn, as its turns end."
        );
        assert!(!queue_words(None).send_now);
    }

    #[test]
    fn the_agents_that_stop_a_turn_on_escape_name_it_and_the_others_name_no_key() {
        for agent in [
            Agent::Claude,
            Agent::Codex,
            Agent::Antigravity,
            Agent::OpenCode,
            Agent::Pi,
        ] {
            assert_eq!(agent.interrupt_key(), Some(crate::Key::new("Escape")));
        }
        // Cursor stops a turn on Ctrl+C alone, which can end the agent.
        assert_eq!(Agent::Cursor.interrupt_key(), None);
        assert_eq!(Agent::Generic.interrupt_key(), None);
    }

    #[test]
    fn side_chats_are_offered_only_to_working_bot_sessions() {
        assert!(offers_bot_side_chat(&State::Working, true));
        assert!(!offers_bot_side_chat(&State::Working, false));
        assert!(!offers_bot_side_chat(&State::Starting, true));
    }

    #[test]
    fn the_host_queues_a_prompt_for_a_working_agent_whose_own_queue_it_cannot_read() {
        use Agent::*;
        for agent in [Codex, Antigravity, Cursor, OpenCode, Pi] {
            assert!(host_queues_prompt(agent, &State::Working, false, false));
        }
        for agent in [Claude, Generic] {
            assert!(!host_queues_prompt(agent, &State::Working, false, true));
        }
    }

    #[test]
    fn a_prompt_is_queued_behind_those_still_waiting_and_never_when_it_answers_a_wait() {
        for state in [State::Idle, State::Done, State::Background] {
            assert!(!host_queues_prompt(Agent::Codex, &state, false, false));
            assert!(host_queues_prompt(Agent::Codex, &state, false, true));
        }
        assert!(!host_queues_prompt(
            Agent::Codex,
            &State::Failed,
            false,
            true
        ));
        assert!(!host_queues_prompt(
            Agent::Codex,
            &State::Working,
            true,
            true
        ));
    }

    #[test]
    fn a_session_without_a_known_model_is_listed_as_it_always_was_and_one_with_it_round_trips() {
        let none = crate::testing::session("a").build();
        let json = serde_json::to_value(&none).unwrap();
        assert!(json.get("model").is_none(), "{json}");
        let old: Session = serde_json::from_value(json).unwrap();
        assert_eq!(old.model, "");
        assert_eq!(old.effort, None);
        let known = crate::testing::session("a")
            .effort("high")
            .model("claude-opus-5-5")
            .build();
        let back: Session = serde_json::from_str(&serde_json::to_string(&known).unwrap()).unwrap();
        assert_eq!(back.effort.as_deref(), Some("high"));
        assert_eq!(back.model, "claude-opus-5-5");
    }

    #[test]
    fn a_session_that_moved_keeps_the_directory_it_started_in_for_its_conversation() {
        let stayed = crate::testing::session("a").cwd("/r").build();
        assert_eq!(stayed.started_dir(), std::path::Path::new("/r"));
        let moved = crate::testing::session("a")
            .cwd("/r-wt/fix")
            .started_in("/r")
            .build();
        assert_eq!(moved.cwd, PathBuf::from("/r-wt/fix"));
        assert_eq!(moved.started_dir(), std::path::Path::new("/r"));
    }

    #[test]
    fn an_exit_keeps_the_last_lines_that_say_something_and_the_end_of_a_long_one() {
        let screen: Vec<String> = ["", "gemini: boom", "   ", "see the log  ", ""]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(Exit::seen(5, &screen).tail, "gemini: boom\nsee the log");
        let many: Vec<String> = (0..40).map(|n| format!("line {n}")).collect();
        let kept = Exit::seen(5, &many).tail;
        assert_eq!(kept.lines().count(), EXIT_TAIL_LINES);
        assert!(kept.ends_with("line 39"));
        let wide = vec!["x".repeat(5000)];
        assert_eq!(Exit::seen(5, &wide).tail.chars().count(), EXIT_TAIL_CHARS);
        assert_eq!(Exit::seen(5, &[]).tail, "");
    }

    #[test]
    fn an_exit_says_how_soon_after_the_start_the_program_left() {
        let exit = |at_ms| Exit {
            at_ms,
            tail: String::new(),
        };
        assert_eq!(
            exit(10_400).said(Some(10_000)),
            "Its program exited as it started."
        );
        assert_eq!(
            exit(13_900).said(Some(10_000)),
            "Its program exited 3 s after it started."
        );
        assert_eq!(
            exit(10_000 + 5 * 60_000).said(Some(10_000)),
            "Its program exited after 5 min."
        );
        assert_eq!(exit(1).said(None), "Its program exited.");
    }

    #[test]
    fn each_agent_is_called_by_its_program_s_own_name() {
        assert_eq!(Agent::Claude.label(), "Claude Code");
        assert_eq!(Agent::Codex.label(), "Codex");
        assert_eq!(Agent::Pi.label(), "Pi");
        assert_eq!(Agent::parse("pi"), Some(Agent::Pi));
        assert_eq!(Agent::OpenCode.label(), "OpenCode");
        assert_eq!(Agent::parse("opencode"), Some(Agent::OpenCode));
        assert_eq!(Agent::Antigravity.label(), "Antigravity");
        assert_eq!(Agent::parse("antigravity"), Some(Agent::Antigravity));
        assert_eq!(
            serde_json::to_value(Agent::Antigravity).unwrap(),
            Agent::Antigravity.key()
        );
        assert_eq!(
            serde_json::to_value(Agent::OpenCode).unwrap(),
            Agent::OpenCode.key()
        );
    }

    #[test]
    fn a_session_can_be_put_to_sleep_only_when_it_can_be_woken_into_its_conversation() {
        let mut s = crate::testing::session("a").session_id("c1").build();
        assert!(!s.wakeable(), "no record of it kept by the host");
        s.delegation = Some(SessionId::new());
        assert!(s.wakeable());
        s.session_id.clear();
        assert!(!s.wakeable(), "no conversation told");
        s.session_id = "c1".into();
        s.agent = Agent::Cursor;
        assert!(!s.wakeable(), "Cursor cannot be resumed");
        s.agent = Agent::Generic;
        assert!(!s.wakeable(), "nor can a command agent");
        s.agent = Agent::Claude;
        s.rest = Some(Rest::Hibernated);
        assert!(!s.wakeable(), "already asleep");
    }

    fn one(json: &str) -> Running {
        parse_agents(json).unwrap().remove(0)
    }

    #[test]
    fn switching_the_agent_goes_through_every_one_and_round_again() {
        let mut seen = vec![Agent::Claude];
        for _ in 1..Agent::ALL.len() {
            seen.push(seen.last().unwrap().next());
        }
        assert_eq!(seen, Agent::ALL);
        assert_eq!(seen.last().unwrap().next(), Agent::Claude);
    }

    #[test]
    fn switching_the_agent_back_undoes_switching_it() {
        for agent in Agent::ALL {
            assert_eq!(agent.next().prev(), agent);
        }
        assert_eq!(Agent::Claude.prev(), Agent::ALL[Agent::ALL.len() - 1]);
    }

    #[test]
    fn a_running_conversation_is_read_from_claude_s_listing_with_its_process() {
        let s = one(r#"[{"pid":1,"cwd":"/r","kind":"interactive","startedAt":5,
            "sessionId":"abc","name":"r-6a","status":"idle"}]"#);
        assert_eq!(
            s,
            Running {
                session_id: "abc".into(),
                pid: 1
            }
        );
    }

    #[test]
    fn claude_s_background_sessions_and_those_without_a_process_are_not_listed() {
        let json = r#"[
            {"id":"j","cwd":"/r","kind":"background","sessionId":"a","state":"done"},
            {"pid":7,"id":"k","cwd":"/r","kind":"background","sessionId":"b","status":"idle"},
            {"cwd":"/r","kind":"interactive","sessionId":"c","status":"idle"}
        ]"#;
        assert!(parse_agents(json).unwrap().is_empty());
    }

    #[test]
    fn a_reported_state_is_read_with_what_it_waits_on() {
        assert_eq!(State::reported("working", None), State::Working);
        assert_eq!(
            State::reported("blocked", Some("permission")),
            State::Waiting(Wait::Permission)
        );
        assert_eq!(
            State::reported("blocked", Some("question")),
            State::Waiting(Wait::Input)
        );
        assert_eq!(
            State::reported("blocked", Some("auth")),
            State::Waiting(Wait::Other("a login".into()))
        );
        assert_eq!(State::reported("done", None), State::Done);
        assert_eq!(State::reported("error", None), State::Failed);
        assert_eq!(State::reported("idle", None), State::Idle);
        assert_eq!(State::reported("pondering", None), State::Idle);
    }

    #[test]
    fn keys_answer_a_session_waiting_on_a_choice_or_still_starting() {
        assert!(State::Waiting(Wait::Input).takes_every_key());
        assert!(State::Starting.takes_every_key());
        assert!(!State::Idle.takes_every_key());
        assert!(!State::Working.takes_every_key());
        assert!(!State::Background.takes_every_key());
        assert!(!State::Done.takes_every_key());
        assert!(!State::Failed.takes_every_key());
    }

    #[test]
    fn a_session_whose_turn_ended_with_work_running_behind_it_is_in_the_background() {
        assert_eq!(State::Background.word(), "background");
    }

    #[test]
    fn malformed_output_is_an_error() {
        assert!(parse_agents("not json").is_err());
    }
}

#[test]
fn elapsed_work_uses_whole_minutes_and_tolerates_clock_skew() {
    assert_eq!(work_elapsed(100, 0), "0m");
    assert_eq!(work_elapsed(100, 180_100), "3m");
    assert_eq!(work_elapsed(100, 4_320_100), "1h12m");
}
