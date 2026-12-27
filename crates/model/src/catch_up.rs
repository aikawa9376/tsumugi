//! A work host's live questions and the activity since its shared checkpoint.

use serde::{Deserialize, Serialize};

use crate::github::{PullKey, PullStage};
use crate::{LocalIssueState, State, Wait};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The shared sequence before this read, or zero before the first acknowledgment.
    pub checkpoint: u64,
    /// The upper sequence covered by this snapshot. Send this back to acknowledge it.
    pub through: u64,
    /// The host began recording this history at this time.
    pub coverage_started_at_ms: u64,
    /// When the shared checkpoint last advanced, when the host recorded it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acknowledged_at_ms: Option<u64>,
    /// The time of this read on the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_at_ms: Option<u64>,
    /// The last discarded event, when some history since the checkpoint is missing.
    pub lost_through: Option<Boundary>,
    pub projects: Vec<Group>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Boundary {
    pub sequence: u64,
    pub at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Acknowledged {
    /// The checkpoint after the operation, which another client may already have advanced.
    pub checkpoint: u64,
    /// The upper sequence at acknowledgment. More activity is available when this
    /// exceeds the checkpoint.
    pub through: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// None for work that could not be assigned to a single project.
    pub project: Option<Project>,
    pub questions: Vec<Question>,
    /// The reports of scheduled runs written since the checkpoint, the newest
    /// first. An older client skips them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reports: Vec<crate::Report>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous_replies: Vec<PreviousReply>,
    /// The pending lesson candidates, the oldest first, offered whatever was
    /// acknowledged. An older client skips them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lessons: Vec<crate::Lesson>,
    pub events: Vec<Event>,
}

/// The last words of a Home Chat before a switch, for display only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviousReply {
    pub bot: String,
    pub at_ms: u64,
    pub text: String,
    pub tidy: bool,
    pub code: crate::SessionCode,
    pub past: crate::Past,
}

impl PreviousReply {
    pub fn heading(&self) -> &'static str {
        if self.tidy {
            "Before the tidy"
        } else {
            "Before the switch"
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// The live session ID used to reach the question on this host.
    pub session: String,
    pub name: String,
    pub kind: QuestionKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QuestionKind {
    Dialog { wait: Wait },
    Reply,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub sequence: u64,
    pub at_ms: u64,
    pub kind: EventKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<Issue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<Session>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<Pull>,
    /// The event from outside that started the task, with what its bot
    /// reported once the task ended; none for any other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<crate::TriggerRun>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    IssueCreated,
    TaskCompleted,
    TaskFailed,
    SessionFailed,
    PullReady,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub id: String,
    pub number: u64,
    pub title: String,
    /// Whether the issue was entered as work of a project.
    pub project_task: bool,
    pub state_at_event: LocalIssueState,
    /// None when the issue was removed.
    pub current_state: Option<LocalIssueState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub name: String,
    /// None when the session has ended or is no longer live.
    pub current_state: Option<State>,
    /// The code its record keeps, by which it is reached once it has ended;
    /// none where it is not known. An older client skips it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<crate::SessionCode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pull {
    pub key: PullKey,
    pub title: String,
    pub url: String,
    pub stage_at_event: PullStage,
    pub current_stage: Option<PullStage>,
    pub freshness: PullFreshness,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PullFreshness {
    Unobserved,
    Observed {
        at_ms: u64,
    },
    Failed {
        at_ms: u64,
        last_success_at_ms: Option<u64>,
    },
}
