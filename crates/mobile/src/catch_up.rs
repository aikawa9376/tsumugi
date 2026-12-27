//! The host's Catch Up facts as the Android screen reads them.

use tsumugi_core::tone;
use tsumugi_model::catch_up::{self, EventKind, PullFreshness, QuestionKind};

use crate::tone::{MobileStatusTone, capitalized, pull_stage_word, session_state};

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
    /// The state when it happened, as a badge says it: `Done`, `Failed`.
    pub state_at_event: String,
    pub state_at_event_tone: MobileStatusTone,
    /// The state now, or `Removed`, `Ended` or `Unknown` where it cannot be read.
    pub current_state: String,
    pub current_tone: MobileStatusTone,
    pub issue: Option<String>,
    pub session: Option<String>,
    /// The code of that session, which leads to its summary once it ended.
    #[uniffi(default = None)]
    pub session_code: Option<String>,
    pub url: Option<String>,
    pub freshness: Option<CatchUpPullFreshness>,
    /// The event from outside that started the task; none for any other.
    #[uniffi(default = None)]
    pub trigger: Option<CatchUpTrigger>,
}

/// What started a task by itself and what its bot found, in words.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatchUpTrigger {
    /// `Failed check · owner/repo#12 · build`.
    pub event: String,
    pub url: String,
    /// What the bot was to do: `Investigate only`.
    pub mode: String,
    /// What it reported, or that it did not; none for a run just queued.
    pub report: Option<String>,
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
pub struct PreviousReply {
    pub bot: String,
    pub at_ms: u64,
    pub text: String,
    pub heading: String,
    pub code: String,
}

impl From<catch_up::PreviousReply> for PreviousReply {
    fn from(reply: catch_up::PreviousReply) -> Self {
        Self {
            heading: reply.heading().into(),
            bot: reply.bot,
            at_ms: reply.at_ms,
            text: reply.text,
            code: reply.code.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatchUpGroup {
    pub project: Option<String>,
    pub name: String,
    pub questions: Vec<CatchUpQuestion>,
    /// The unread reports of scheduled runs, the newest first.
    pub reports: Vec<crate::reports::ReportEntry>,
    pub previous_replies: Vec<PreviousReply>,
    pub events: Vec<CatchUpEvent>,
    /// The pending lesson candidates, the oldest first, offered until they
    /// are settled.
    #[uniffi(default = [])]
    pub lessons: Vec<crate::lessons::LessonEntry>,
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
                    lessons: group.lessons.into_iter().map(Into::into).collect(),
                    reports: group.reports.into_iter().map(Into::into).collect(),
                    previous_replies: group.previous_replies.into_iter().map(Into::into).collect(),
                    events: group.events.into_iter().map(CatchUpEvent::from).collect(),
                })
                .collect(),
        }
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
            state_at_event: "Unknown".into(),
            state_at_event_tone: MobileStatusTone::Idle,
            current_state: "Unknown".into(),
            current_tone: MobileStatusTone::Idle,
            issue: None,
            session: None,
            session_code: None,
            url: None,
            freshness: None,
            trigger: event.trigger.as_ref().map(|run| CatchUpTrigger {
                event: run.line(),
                url: run.url.clone(),
                mode: run.mode.label().into(),
                report: run.told(event.kind != EventKind::IssueCreated),
            }),
        };
        if let Some(issue) = event.issue {
            shown.title = format!("#{} {}", issue.number, issue.title);
            shown.state_at_event = capitalized(issue.state_at_event.word());
            shown.state_at_event_tone = tone::local_issue_state(issue.state_at_event).into();
            if let Some(state) = issue.current_state {
                shown.current_state = capitalized(state.word());
                shown.current_tone = tone::local_issue_state(state).into();
            } else {
                shown.current_state = "Removed".into();
            }
            if issue.current_state.is_some() {
                shown.issue = Some(issue.id);
            }
        } else if let Some(session) = event.session {
            shown.title = session.name;
            shown.state_at_event = "Failed".into();
            shown.state_at_event_tone = MobileStatusTone::Error;
            if let Some(state) = &session.current_state {
                let (word, tone) = session_state(state);
                shown.current_state = capitalized(word);
                shown.current_tone = tone;
            } else {
                shown.current_state = "Ended".into();
            }
            // Keep the ID even when ended at fetch. Only the live list determines navigation.
            shown.session = Some(session.id);
            shown.session_code = session.code.map(|code| code.to_string());
        } else if let Some(pull) = event.pull {
            shown.title = format!("{}#{} {}", pull.key.repository, pull.key.number, pull.title);
            shown.state_at_event = pull_stage_word(pull.stage_at_event).into();
            shown.state_at_event_tone = tone::pull_stage(pull.stage_at_event).into();
            if let Some(stage) = pull.current_stage {
                shown.current_state = pull_stage_word(stage).into();
                shown.current_tone = tone::pull_stage(stage).into();
            }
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

#[cfg(test)]
mod tests {
    use tsumugi_model::LocalIssueState;
    use tsumugi_model::State;
    use tsumugi_model::catch_up::{Event, Issue, Pull, Session};
    use tsumugi_model::github::{PullKey, PullStage};

    use super::*;

    #[test]
    fn previous_replies_keep_the_heading_time_and_ended_chat() {
        let snapshot = CatchUpSnapshot::from(catch_up::Snapshot {
            checkpoint: 0,
            through: 1,
            coverage_started_at_ms: 1,
            acknowledged_at_ms: None,
            snapshot_at_ms: None,
            lost_through: None,
            projects: vec![catch_up::Group {
                project: None,
                questions: vec![],
                lessons: vec![],
                reports: vec![],
                events: vec![],
                previous_replies: vec![catch_up::PreviousReply {
                    bot: "Planner".into(),
                    at_ms: 42,
                    text: "**Done**".into(),
                    tidy: true,
                    code: "f9vu".parse().unwrap(),
                }],
            }],
        });
        assert_eq!(
            snapshot.groups[0].previous_replies,
            [PreviousReply {
                bot: "Planner".into(),
                at_ms: 42,
                text: "**Done**".into(),
                heading: "Before the tidy".into(),
                code: "f9vu".into(),
            }]
        );
    }

    fn event(kind: EventKind) -> Event {
        Event {
            sequence: 1,
            at_ms: 1,
            kind,
            issue: None,
            session: None,
            pull: None,
            trigger: None,
        }
    }

    #[test]
    fn an_issue_event_says_its_states_in_title_case_with_their_tones() {
        let mut task = event(EventKind::TaskCompleted);
        task.issue = Some(Issue {
            id: "i".into(),
            number: 7,
            title: "Fix".into(),
            project_task: true,
            state_at_event: LocalIssueState::Done,
            current_state: Some(LocalIssueState::Closed),
        });
        let shown = CatchUpEvent::from(task.clone());
        assert_eq!(shown.state_at_event, "Done");
        assert_eq!(shown.state_at_event_tone, MobileStatusTone::Done);
        assert_eq!(shown.current_state, "Closed");
        assert_eq!(shown.current_tone, MobileStatusTone::Dropped);

        task.issue.as_mut().unwrap().current_state = None;
        let shown = CatchUpEvent::from(task);
        assert_eq!(shown.current_state, "Removed");
        assert_eq!(shown.current_tone, MobileStatusTone::Idle);
    }

    #[test]
    fn a_task_an_event_started_carries_where_it_happened_and_what_was_found() {
        use tsumugi_model::{TriggerMode, TriggerReport, TriggerRun, TriggerSource};
        let mut task = event(EventKind::TaskCompleted);
        task.issue = Some(Issue {
            id: "i".into(),
            number: 7,
            title: "#12 failed check".into(),
            project_task: true,
            state_at_event: LocalIssueState::Done,
            current_state: Some(LocalIssueState::Done),
        });
        assert_eq!(CatchUpEvent::from(task.clone()).trigger, None);
        task.trigger = Some(TriggerRun {
            source: TriggerSource::GithubCheckFailed,
            mode: TriggerMode::Investigate,
            subject: "o/r#12".into(),
            url: "https://github.com/o/r/pull/12".into(),
            items: vec!["build".into()],
            report: Some(TriggerReport {
                succeeded: true,
                summary: "A missing import".into(),
            }),
        });
        let shown = CatchUpEvent::from(task.clone());
        // The task stays what the row opens; the pull request is beside it.
        assert_eq!((shown.issue.as_deref(), shown.url), (Some("i"), None));
        let told = shown.trigger.unwrap();
        assert_eq!(told.event, "Failed check · o/r#12 · build");
        assert_eq!(told.url, "https://github.com/o/r/pull/12");
        assert_eq!(told.report.as_deref(), Some("A missing import"));
        task.trigger.as_mut().unwrap().report = None;
        let silent = CatchUpEvent::from(task).trigger.unwrap();
        assert_eq!(silent.report.as_deref(), Some("It ended without a report"));
    }

    #[test]
    fn a_session_event_is_error_when_it_failed_and_a_turn_that_ended_is_idle_not_done() {
        let mut failed = event(EventKind::SessionFailed);
        failed.session = Some(Session {
            id: "s".into(),
            name: "Broken".into(),
            current_state: Some(State::Done),
            code: Some("f9vu".parse().unwrap()),
        });
        let shown = CatchUpEvent::from(failed.clone());
        assert_eq!(shown.state_at_event, "Failed");
        assert_eq!(shown.state_at_event_tone, MobileStatusTone::Error);
        assert_eq!(shown.current_state, "Idle");
        assert_eq!(shown.current_tone, MobileStatusTone::Idle);

        failed.session.as_mut().unwrap().current_state = None;
        let shown = CatchUpEvent::from(failed);
        assert_eq!(shown.current_state, "Ended");
        assert_eq!(shown.current_tone, MobileStatusTone::Idle);
        assert_eq!(shown.session_code.as_deref(), Some("f9vu"));
    }

    #[test]
    fn a_pull_event_words_its_stages_as_the_issues_screen_does() {
        let mut ready = event(EventKind::PullReady);
        ready.pull = Some(Pull {
            key: PullKey {
                repository: "org/repo".into(),
                number: 3,
            },
            title: "Add".into(),
            url: "https://github.com/org/repo/pull/3".into(),
            stage_at_event: PullStage::ReviewRequested,
            current_stage: Some(PullStage::ChangesRequested),
            freshness: PullFreshness::Unobserved,
        });
        let shown = CatchUpEvent::from(ready.clone());
        assert_eq!(shown.state_at_event, "Review requested");
        assert_eq!(shown.state_at_event_tone, MobileStatusTone::Attention);
        assert_eq!(shown.current_state, "Changes requested");
        assert_eq!(shown.current_tone, MobileStatusTone::Error);

        ready.pull.as_mut().unwrap().current_stage = None;
        let shown = CatchUpEvent::from(ready);
        assert_eq!(shown.current_state, "Unknown");
        assert_eq!(shown.current_tone, MobileStatusTone::Idle);
    }
}
