//! The host's Catch Up facts as the Android screen reads them.

use tsumugi_model::catch_up::{self, EventKind, PullFreshness, QuestionKind};
use tsumugi_model::github::PullStage;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CatchUpEventKind {
    IssueCreated,
    TaskCreated,
    TaskCompleted,
    TaskFailed,
    SessionFailed,
    PullReady,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatchUpQuestion {
    pub session: String,
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatchUpEvent {
    pub sequence: u64,
    pub at_ms: u64,
    pub kind: CatchUpEventKind,
    pub title: String,
    pub state_at_event: String,
    pub current_state: String,
    pub issue: Option<String>,
    pub session: Option<String>,
    pub url: Option<String>,
    pub freshness: Option<CatchUpPullFreshness>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CatchUpPullFreshness {
    Unobserved,
    Observed {
        at_ms: u64,
    },
    Failed {
        at_ms: u64,
        last_success_at_ms: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatchUpGroup {
    pub project: Option<String>,
    pub name: String,
    pub questions: Vec<CatchUpQuestion>,
    pub events: Vec<CatchUpEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatchUpSnapshot {
    pub checkpoint: u64,
    pub through: u64,
    pub coverage_started_at_ms: u64,
    pub acknowledged_at_ms: Option<u64>,
    pub snapshot_at_ms: Option<u64>,
    pub lost_through: Option<u64>,
    pub lost_at_ms: Option<u64>,
    pub groups: Vec<CatchUpGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatchUpAcknowledgment {
    pub checkpoint: u64,
    pub through: u64,
}

impl From<catch_up::Snapshot> for CatchUpSnapshot {
    fn from(snapshot: catch_up::Snapshot) -> Self {
        Self {
            checkpoint: snapshot.checkpoint,
            through: snapshot.through,
            coverage_started_at_ms: snapshot.coverage_started_at_ms,
            acknowledged_at_ms: snapshot.acknowledged_at_ms,
            snapshot_at_ms: snapshot.snapshot_at_ms,
            lost_through: snapshot.lost_through.map(|boundary| boundary.sequence),
            lost_at_ms: snapshot.lost_through.map(|boundary| boundary.at_ms),
            groups: snapshot
                .projects
                .into_iter()
                .map(|group| CatchUpGroup {
                    project: group.project.as_ref().map(|project| project.id.clone()),
                    name: group
                        .project
                        .map_or_else(|| "Other work".into(), |project| project.name),
                    questions: group
                        .questions
                        .into_iter()
                        .map(|question| CatchUpQuestion {
                            session: question.session,
                            name: question.name,
                            reason: match question.kind {
                                QuestionKind::Dialog { wait } => wait.to_string(),
                                QuestionKind::Reply => "Awaiting a reply".into(),
                            },
                        })
                        .collect(),
                    events: group.events.into_iter().map(CatchUpEvent::from).collect(),
                })
                .collect(),
        }
    }
}

fn stage(stage: PullStage) -> &'static str {
    match stage {
        PullStage::Open => "open",
        PullStage::Draft => "draft",
        PullStage::ReviewRequested => "review requested",
        PullStage::ChangesRequested => "changes requested",
        PullStage::Approved => "approved",
        PullStage::Merged => "merged",
        PullStage::Closed => "closed",
    }
}

impl From<catch_up::Event> for CatchUpEvent {
    fn from(event: catch_up::Event) -> Self {
        let kind = match event.kind {
            EventKind::IssueCreated
                if event.issue.as_ref().is_some_and(|issue| issue.project_task) =>
            {
                CatchUpEventKind::TaskCreated
            }
            EventKind::IssueCreated => CatchUpEventKind::IssueCreated,
            EventKind::TaskCompleted => CatchUpEventKind::TaskCompleted,
            EventKind::TaskFailed => CatchUpEventKind::TaskFailed,
            EventKind::SessionFailed => CatchUpEventKind::SessionFailed,
            EventKind::PullReady => CatchUpEventKind::PullReady,
        };
        let mut shown = Self {
            sequence: event.sequence,
            at_ms: event.at_ms,
            kind,
            title: String::new(),
            state_at_event: "unknown".into(),
            current_state: "unknown".into(),
            issue: None,
            session: None,
            url: None,
            freshness: None,
        };
        if let Some(issue) = event.issue {
            shown.title = format!("#{} {}", issue.number, issue.title);
            shown.state_at_event = issue.state_at_event.word().into();
            shown.current_state = issue
                .current_state
                .map_or("removed", |state| state.word())
                .into();
            if issue.current_state.is_some() {
                shown.issue = Some(issue.id);
            }
        } else if let Some(session) = event.session {
            shown.title = session.name;
            shown.state_at_event = "failed".into();
            shown.current_state = session
                .current_state
                .as_ref()
                .map_or("ended", |state| state.word())
                .into();
            // Keep the ID even when ended at fetch. Only the live list determines navigation.
            shown.session = Some(session.id);
        } else if let Some(pull) = event.pull {
            shown.title = format!("{}#{} {}", pull.key.repository, pull.key.number, pull.title);
            shown.state_at_event = stage(pull.stage_at_event).into();
            shown.current_state = pull.current_stage.map_or("unknown", stage).into();
            shown.url = Some(pull.url);
            shown.freshness = Some(match pull.freshness {
                PullFreshness::Unobserved => CatchUpPullFreshness::Unobserved,
                PullFreshness::Observed { at_ms } => CatchUpPullFreshness::Observed { at_ms },
                PullFreshness::Failed {
                    at_ms,
                    last_success_at_ms,
                } => CatchUpPullFreshness::Failed {
                    at_ms,
                    last_success_at_ms,
                },
            });
        }
        shown
    }
}
