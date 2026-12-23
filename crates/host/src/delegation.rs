//! Sessions that open sessions beside them and message one another.
use std::{
    fmt,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use tsumugi_model::Agent;
pub use tsumugi_model::{MessageId, SessionId};

pub mod app;
pub(crate) mod awaiting;
pub mod bridge;
pub mod budget;
pub mod launch;
pub mod protocol;
pub(crate) mod reach;
pub mod service;
pub mod store;

/// How a session stands while its agent starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Readiness {
    Starting,
    Ready,
    /// A dialog waits for the user in the session's console.
    Waiting,
    /// Neither ready nor showing a dialog long after it started.
    Stalled,
}

impl Readiness {
    const ALL: [Self; 4] = [Self::Starting, Self::Ready, Self::Waiting, Self::Stalled];

    pub fn key(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Ready => "ready",
            Self::Waiting => "waiting",
            Self::Stalled => "stalled",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|known| known.key() == key)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: SessionId,
    /// The session that opened this one; none for a session the user started.
    pub parent: Option<SessionId>,
    pub agent: Agent,
    /// The profile it started from, and the folder of that profile's own it
    /// ran in, none for its agent's own environment.
    pub profile: tsumugi_model::profile::ProfileId,
    pub home: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_chat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_as: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    pub name: String,
    /// Where it works: the directory it started in, or the worktree its
    /// agent moved to since.
    pub cwd: PathBuf,
    /// The directory it started in, which its conversation is resumed from,
    /// once its agent has moved elsewhere; none while it works there.
    #[serde(default)]
    pub started_in: Option<PathBuf>,
    pub terminal: Option<u128>,
    pub conversation: Option<String>,
    pub readiness: Readiness,
    pub started_ms: u64,
    pub ended: bool,
    /// The model it was asked to run, none for its profile's own.
    pub model: Option<String>,
    pub permissions: tsumugi_model::AgentPermissions,
    /// The terminal host its terminal ran in, none when it never had one or
    /// ran before Tsumugi told terminal hosts apart.
    pub generation: Option<String>,
    /// Whether it ended with the terminal host it ran in and waits to be
    /// brought back.
    pub interrupted: bool,
    /// The session it was brought back as.
    pub brought_back_by: Option<SessionId>,
    /// Whether a person gave its name, which its agent then never changes.
    pub name_given: bool,
    /// The code it keeps for as long as its record is kept, handed on to the
    /// record that brings it back or resumes its conversation.
    pub code: tsumugi_model::SessionCode,
    /// Why it is listed though it ended: its program exited on its own.
    pub rest: Option<tsumugi_model::Rest>,
    /// How its program left, when it exited on its own and that was seen.
    pub exit: Option<tsumugi_model::Exit>,
}

impl Session {
    /// The directory it started in, which its conversation is resumed from
    /// wherever it works now.
    pub fn started_dir(&self) -> &Path {
        self.started_in.as_deref().unwrap_or(&self.cwd)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: MessageId,
    /// The session that sent it; none for a tick of a schedule.
    pub sender: Option<SessionId>,
    pub recipient: SessionId,
    pub body: String,
    pub sent_ms: u64,
    pub delivered: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Invalid,
    NotFound,
    Refused,
    /// Work was sent and its outcome could not be confirmed.
    Unconfirmed,
    /// A newer tsumugi has written the state.
    Unsupported,
    Storage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Error {
    pub code: Code,
    pub message: String,
}

impl Error {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub(crate) fn storage(error: impl fmt::Display) -> Self {
        Self::new(Code::Storage, error.to_string())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) use tsumugi_model::time::now_ms;
