use std::collections::BTreeMap;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tsumugi_model::{Agent, Process, Rest, Session, State, TerminalSession};

use crate::{Answer, Ask, QuestionRead, Seq, Sight, Typing, Version, WorkPatch, WorkSnapshot};

/// What the window asks of the work host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// The first thing a window says: the versions it speaks.
    Hello { versions: Vec<Version> },
    /// Greet the host as a subscriber to session states alone.
    HelloSessionStates { versions: Vec<Version> },
    /// Check that a quiet session-state stream still reaches the host.
    Ping,
    /// Send the whole work again, as after losing track of the patches.
    Snapshot,
    /// Keep read what the window now shows, in place of what it showed.
    Watch(Box<Sight>),
    /// Report the sequence of this window's work after preceding patches.
    WatchBarrier { asked: u64 },
    /// Read again now what the window shows, as after the window changed it.
    ReadAgain,
    /// List the sessions again now, asking git afresh of every directory
    /// they run in, as after the window started, ended or renamed one.
    Relist,
    /// When the user last typed into each session the window shows, in
    /// milliseconds since the epoch, by the session's terminal.
    Typed {
        #[serde(with = "crate::wire::wide_keys")]
        inputs: BTreeMap<u128, u64>,
    },
    /// The window started `terminal`, which the next list holds too.
    TerminalOpened {
        #[serde(with = "crate::wire::terminal")]
        terminal: TerminalSession,
    },
    /// The window ended the terminal `id`, which the next list leaves out.
    TerminalClosed {
        #[serde(with = "crate::wire::wide")]
        id: u128,
    },
    /// End `session`; its agent keeps its conversation.
    Stop { session: Box<Session> },
    /// Kill `process`, which runs in `session`.
    Kill {
        session: Box<Session>,
        process: Process,
    },
    /// Name the session `id`, called `was` until now, `name`, and tell its
    /// `agent` so too.
    Rename {
        id: String,
        name: String,
        was: String,
        agent: Agent,
    },
    /// Let the agent of the session `id` name it again, keeping the name it
    /// has until then.
    HandBackName { id: String },
    /// The screen of the session `session`, whose prompt goes to `agent`,
    /// was drawn anew in the window's console.
    Redrawn { session: String, agent: Agent },
    /// Ask again for the commands `/` offers where the window has in sight,
    /// if those held are old, as a `/` typed asks.
    CommandsWanted,
    /// Compose how `text`, with `images` attached, is typed into a session of
    /// `agent`, for the request numbered `asked`.
    Compose {
        asked: u64,
        agent: Agent,
        text: String,
        images: Vec<PathBuf>,
    },
    /// Read the prompts `agent` kept as sent in `project`, in the login whose
    /// folder is `home`, none for the agent's own environment,
    /// for the request numbered `asked`.
    History {
        asked: u64,
        agent: Agent,
        home: Option<PathBuf>,
        project: PathBuf,
    },
    /// What `ask` asks, answered once by `asked`, the number its asker gave
    /// it.
    Ask { asked: u64, ask: Box<Ask> },
    /// Let the program of the session or terminal `id` go, which a window
    /// attached to and told its colours.
    Release {
        #[serde(with = "crate::wire::wide")]
        id: u128,
    },
    /// End the shell only if the host can still verify it is idle.
    EndIdleShell {
        #[serde(with = "crate::wire::wide")]
        id: u128,
    },
    RenameTerminal {
        #[serde(with = "crate::wire::wide")]
        id: u128,
        name: Option<String>,
    },
    /// Move a running shell between ordinary tabs and the floating panel.
    SetTerminalFloating {
        #[serde(with = "crate::wire::wide")]
        id: u128,
        floating: bool,
    },
    /// End the terminal `id`.
    EndTerminal {
        #[serde(with = "crate::wire::wide")]
        id: u128,
    },
    /// Keep the workspace holding `dir` in the tree, whether anything runs
    /// there or not, and add its repository to `project` when one is named.
    /// What the project refuses, or what is outside git, is kept for
    /// Personal alone.
    KeepWorkspace {
        dir: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<String>,
    },
    /// Keep the workspace `root` in the tree no more; it is listed again
    /// while anything runs there. With `project` named, take its repository
    /// out of that project alone instead, which leaves it in the tree.
    DropWorkspace {
        root: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<String>,
    },
    /// The window calls the environment it works in `name`, which the host
    /// offers whoever joins the environment from another window.
    Call { name: String },
}

/// An environment a work host serves, as it is offered to a window that
/// joins one: `id` none for the host's own, the name a window last called it
/// and how many of its sessions run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServedEnvironment {
    pub id: Option<String>,
    pub name: Option<String>,
    pub running: usize,
}

/// The bot a session is the Home Chat of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeChatAddress {
    pub project: String,
    pub bot: String,
}

/// A session's identity and the state the host last listed for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_nudge_notice: Option<u64>,
    pub id: String,
    pub name: String,
    pub state: State,
    pub rest: Option<Rest>,
    pub wait: Option<u64>,
    /// Whether the turn that ended waits for the user's reply, as the host
    /// judged it; none from a host that does not, and for a session whose
    /// turn did not end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<bool>,
    /// The listed session that opened this one. It is left out when none did,
    /// so a window that does not know it reads what it always read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The session whose consultation this Home Chat is handling this turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consulting_for: Option<String>,
    /// For the leader of a task that a session queued: who requested it, and
    /// the session that holds its reports now. A leader folds into the row of
    /// that session, and names the requester in its subtitle. Left out for any
    /// other session, and by a host that does not tell it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requester: Option<tsumugi_model::Requester>,
    /// The active choice and its wait, sent only to subscribers that can read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<QuestionRead>,
    /// The agent that the answer to this question must name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question_agent: Option<Agent>,
    /// The bot whose Home Chat this is; left out for any other session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_chat: Option<HomeChatAddress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_as: Option<String>,
}

/// What the work host tells a window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// The host works with the window in `version`.
    Welcome { version: Version },
    /// The host shares no version with the window; it speaks these.
    Refused { versions: Vec<Version> },
    /// The notification stream's current view, absent until the host has listed sessions.
    SessionStates { sessions: Option<Vec<SessionState>> },
    PullRequestCommentStates {
        pulls: Vec<crate::PullRequestCommentSummary>,
    },
    /// The response to a session-state subscriber's ping.
    Pong,
    /// The whole work, replacing what the window had.
    Snapshot(Box<WorkSnapshot>),
    /// A change to the work, in the order the host made it.
    Patch(WorkPatch),
    /// The sequence this window should hold by the time it reads this reply.
    WatchBarrierAck { asked: u64, seq: Seq },
    /// How a request the host carried out went, for the user.
    Told(Told),
    /// Type this into the session `session`'s program, which the window
    /// holds a pane of.
    Type {
        session: String,
        typing: Vec<Typing>,
    },
    /// What came of the ask numbered `asked`, for the one that asked it.
    Answer { asked: u64, answer: Answer },
    /// A session's agent asks for a command on the browser pages of its
    /// worktree, which this window renders; it answers with
    /// `Ask::BrowserResult`.
    Browser(crate::BrowserCall),
    Layout {
        call: u64,
        terminal: tsumugi_model::TerminalResourceId,
        action: LayoutAction,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutPane {
    Terminal(tsumugi_model::TerminalResourceId),
    Session(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitDirection {
    Right,
    Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutPreset {
    Tall,
    Fat,
    Grid,
    Equal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LayoutAction {
    Split {
        direction: SplitDirection,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        beside: Option<LayoutPane>,
    },
    Show {
        focus: bool,
    },
    Zoom {
        on: bool,
    },
    Arrange {
        preset: LayoutPreset,
    },
}

/// What the host says of a request it carried out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Told {
    /// Said for a while.
    Notice { text: String },
    /// Said until something else is.
    Failure { text: String },
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{ChoiceOption, ChoiceQuestion};

    fn old_session_state() -> serde_json::Value {
        json!({"id": "a", "name": "A", "state": "Done", "rest": null, "wait": 12})
    }

    #[test]
    fn a_session_state_from_before_questions_reads_and_writes_without_them() {
        let old = old_session_state();
        let state: SessionState = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(
            (state.question.as_ref(), state.question_agent),
            (None, None)
        );
        assert_eq!(serde_json::to_value(state).unwrap(), old);
    }

    #[test]
    fn a_session_state_without_a_home_chat_is_written_as_before_and_reads_with_none() {
        let old = old_session_state();
        let mut state: SessionState = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(state.home_chat, None);
        assert_eq!(state.started_as, None);
        assert_eq!(serde_json::to_value(&state).unwrap(), old);
        state.started_as = Some("b1".into());
        state.home_chat = Some(HomeChatAddress {
            project: "p1".into(),
            bot: "b1".into(),
        });
        let encoded = serde_json::to_value(&state).unwrap();
        assert_eq!(encoded["home_chat"], json!({"project": "p1", "bot": "b1"}));
        assert_eq!(
            serde_json::from_value::<SessionState>(encoded).unwrap(),
            state
        );
    }

    #[test]
    fn a_question_and_its_agent_round_trip_in_a_session_state() {
        let mut state: SessionState = serde_json::from_value(old_session_state()).unwrap();
        state.state = State::Waiting(tsumugi_model::Wait::Input);
        state.question = Some(QuestionRead {
            wait: 12,
            questions: vec![ChoiceQuestion {
                header: "Plan".into(),
                text: "Which way?".into(),
                options: vec![ChoiceOption {
                    label: "Fast".into(),
                    about: "Quicker".into(),
                }],
                multiple: false,
                allows_own: true,
            }],
            secrets: Vec::new(),
        });
        state.question_agent = Some(Agent::Codex);
        let encoded = serde_json::to_value(&state).unwrap();
        assert_eq!(encoded["question"]["wait"], 12);
        assert_eq!(encoded["question_agent"], "codex");
        assert_eq!(
            serde_json::from_value::<SessionState>(encoded).unwrap(),
            state
        );
    }
}
