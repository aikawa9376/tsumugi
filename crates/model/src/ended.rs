//! An ended session as its summary shows it, put together from what the work
//! host kept of it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::conversation::tools::took;
use crate::timeline::{Entry, Status, Timeline};
use crate::{Agent, Past, Preview, SessionCode};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndedSession {
    pub code: SessionCode,
    pub name: String,
    pub agent: Agent,
    /// What the profile it ran from is called.
    pub profile: String,
    /// The model it was asked to run; none for its profile's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    pub cwd: PathBuf,
    pub started_ms: u64,
    /// When it ended, as far as what was kept tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<u64>,
    pub end: End,
    /// What it reported when its work ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<WorkReport>,
    /// What its agent recorded of its work, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub timeline: Vec<Entry>,
    /// The last lines on its screen, when its program exited on its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_tail: Option<String>,
    /// What its conversation says, while its agent keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<Preview>,
    /// The local issue it worked on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<EndedIssue>,
    pub resume: Resumable,
}

/// How a session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// It reported that its work succeeded.
    Completed,
    /// It reported that its work failed.
    Failed,
    /// Its program exited on its own.
    Exited,
    /// It ended with the terminal host it ran in.
    Interrupted,
    /// It was ended, and told nothing of its work.
    Ended,
}

impl End {
    pub fn word(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Exited => "exited",
            Self::Interrupted => "interrupted",
            Self::Ended => "ended",
        }
    }
}

/// How a session reported that its work ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkReport {
    pub succeeded: bool,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    pub at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndedIssue {
    pub id: String,
    pub number: u64,
    pub title: String,
}

/// Whether the conversation of an ended session can go on in a new one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Resumable {
    Ready { past: Box<Past> },
    Refused { why: String },
}

impl EndedSession {
    /// How long it took, once it is known when it ended.
    pub fn took_ms(&self) -> Option<u64> {
        Some(self.ended_ms?.saturating_sub(self.started_ms))
    }
}

/// One step of what an ended session recorded of its work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkStep {
    pub id: String,
    pub symbol: &'static str,
    pub status: Status,
    pub title: String,
    /// How deep below its tree's top it is, which itself is at 0.
    pub depth: usize,
}

impl EndedSession {
    /// What it was, in one line: its agent and profile, its model and effort, and how
    /// long it took.
    pub fn line(&self) -> String {
        [
            Some(self.profile.clone()),
            self.model.clone(),
            self.effort.clone(),
            self.took_ms().map(took),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }

    /// The steps it recorded, its trees in the order they were begun.
    pub fn steps(&self) -> Vec<WorkStep> {
        let timeline = Timeline::replay(&self.timeline);
        let step = |id: &str, title: &str, status: Status, depth| WorkStep {
            id: id.into(),
            symbol: status.symbol(),
            status,
            title: title.into(),
            depth,
        };
        timeline
            .trees()
            .iter()
            .flat_map(|tree| {
                let top = timeline.task(&tree.id);
                let top = top.map(|top| step(&tree.id, &top.title, tree.status, 0));
                let rows = timeline.rows(&tree.id);
                top.into_iter().chain(
                    rows.into_iter()
                        .map(|row| step(&row.task.id, &row.task.title, row.status, row.depth + 1)),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Op;

    fn ended() -> EndedSession {
        EndedSession {
            code: "f9vu".parse().unwrap(),
            name: "Fix".into(),
            agent: Agent::Claude,
            profile: "Claude Code".into(),
            model: None,
            effort: None,
            cwd: "/r".into(),
            started_ms: 1_000,
            ended_ms: None,
            end: End::Ended,
            report: None,
            timeline: Vec::new(),
            exit_tail: None,
            preview: None,
            issue: None,
            resume: Resumable::Refused { why: "Gone".into() },
        }
    }

    #[test]
    fn a_session_is_told_in_a_line_as_far_as_it_is_known() {
        assert_eq!(ended().line(), "Claude Code");
        let known = EndedSession {
            model: Some("opus".into()),
            effort: Some("high".into()),
            ended_ms: Some(61_000),
            ..ended()
        };
        let line = known.line();
        assert!(line.starts_with("Claude Code · opus · high · 1"), "{line}");
    }

    #[test]
    fn its_steps_are_its_trees_with_their_tasks_below_them() {
        let add = |id: &str, parent: Option<&str>, status| Op::Add {
            id: id.into(),
            parent: parent.map(str::to_owned),
            title: id.to_uppercase(),
            weight: None,
            progress: None,
            description: None,
            note: None,
            status: Some(status),
        };
        let session = EndedSession {
            timeline: vec![Entry {
                order: None,
                at_ms: 1,
                ops: vec![
                    add("plan", None, Status::InProgress),
                    add("build", Some("plan"), Status::Completed),
                    add("check", Some("plan"), Status::Blocked),
                ],
            }],
            ..ended()
        };
        let steps: Vec<_> = session
            .steps()
            .into_iter()
            .map(|step| (step.title, step.depth, step.symbol))
            .collect();
        assert_eq!(steps[0].0, "PLAN");
        assert_eq!(
            steps[1..],
            [("BUILD".into(), 1, "●"), ("CHECK".into(), 1, "✕")]
        );
    }
}
