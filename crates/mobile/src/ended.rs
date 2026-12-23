//! An ended session as the phone's summary page draws it.

use tsumugi_core::tone;
use tsumugi_model::ended::{EndedSession, Resumable};
use tsumugi_model::{Speaker, ended};

use crate::tone::{MobileStatusTone, capitalized};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EndedSummary {
    pub code: String,
    pub name: String,
    /// How it ended, as a badge says it: `Completed`, `Exited`.
    pub word: String,
    pub tone: MobileStatusTone,
    /// Its agent and profile, its model, effort and how long it took, as known.
    pub line: String,
    pub directory: String,
    pub started_ms: u64,
    pub ended_ms: Option<u64>,
    pub report: Option<EndedReport>,
    pub steps: Vec<EndedStep>,
    /// The last lines on its screen, when its program exited on its own.
    pub exit_tail: Option<String>,
    /// What its conversation says; empty when its agent keeps it no more.
    pub turns: Vec<EndedTurn>,
    /// The issue it worked on, which may be gone.
    pub issue: Option<EndedIssue>,
    /// Why it cannot be resumed; none when it can.
    pub refused: Option<String>,
    /// Whether its work machine can have a model write a summary of it.
    pub summarizes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EndedReport {
    pub summary: String,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EndedStep {
    /// Its status as the timeline words it, which its glyph is drawn from.
    pub status: String,
    pub title: String,
    pub depth: u32,
    pub tone: MobileStatusTone,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EndedTurn {
    /// Who said it: `First prompt`, `You`, `Agent`.
    pub who: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EndedIssue {
    pub id: String,
    pub number: u64,
    pub title: String,
}

impl From<ended::EndedIssue> for EndedIssue {
    fn from(issue: ended::EndedIssue) -> Self {
        Self {
            id: issue.id,
            number: issue.number,
            title: issue.title,
        }
    }
}

impl From<EndedSession> for EndedSummary {
    fn from(session: EndedSession) -> Self {
        let turn = |who: &str, text: String| EndedTurn {
            who: who.into(),
            text,
        };
        let steps = session
            .steps()
            .into_iter()
            .map(|step| EndedStep {
                status: step.status.word().into(),
                title: step.title,
                depth: step.depth as u32,
                tone: tone::task_status(step.status).into(),
            })
            .collect();
        Self {
            word: capitalized(session.end.word()),
            tone: tone::end(session.end).into(),
            line: session.line(),
            directory: session.cwd.display().to_string(),
            started_ms: session.started_ms,
            ended_ms: session.ended_ms,
            steps,
            code: session.code.to_string(),
            name: session.name,
            report: session.report.map(|report| EndedReport {
                summary: report.summary,
                files: report.files,
            }),
            exit_tail: session.exit_tail,
            turns: session
                .preview
                .map(|preview| {
                    (!preview.first.is_empty())
                        .then(|| turn("First prompt", preview.first))
                        .into_iter()
                        .chain(preview.recent.into_iter().map(|said| {
                            let who = match said.speaker {
                                Speaker::User => "You",
                                Speaker::Agent => "Agent",
                            };
                            turn(who, said.text)
                        }))
                        .collect()
                })
                .unwrap_or_default(),
            issue: session.issue.map(Into::into),
            refused: match session.resume {
                Resumable::Ready { .. } => None,
                Resumable::Refused { why } => Some(why),
            },
            summarizes: false,
        }
    }
}

// The summary is the one large case, and the one the sheet waits for.
#[allow(clippy::large_enum_variant)]
/// What reading the summary of an ended session came to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum EndedOutcome {
    /// The work machine does not tell of ended sessions.
    Unsupported,
    Failed {
        why: String,
    },
    Read {
        summary: EndedSummary,
    },
}

/// What asking for a summary written by a model came to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum AiSummaryOutcome {
    /// The work machine cannot write one.
    Unsupported,
    Failed {
        why: String,
    },
    Written {
        text: String,
    },
}

/// What resuming an ended session came to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ResumeOutcome {
    /// The conversation goes on in the session listed under this id.
    Resumed { session: String },
    /// Nothing was started, and why.
    Failed { why: String },
    /// It may have been started or not.
    Unknown { why: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(more: serde_json::Value) -> EndedSummary {
        let mut session = serde_json::json!({"code": "f9vu", "name": "Fix", "agent": "claude",
            "profile": "Claude Code", "cwd": "/r", "started_ms": 1, "end": "exited",
            "resume": {"state": "refused", "why": "Gone"}});
        let fields = session.as_object_mut().unwrap();
        fields.extend(more.as_object().unwrap().clone());
        serde_json::from_value::<EndedSession>(session)
            .unwrap()
            .into()
    }

    #[test]
    fn a_session_of_which_only_the_record_is_kept_is_worded_all_the_same() {
        let summary = read(serde_json::json!({}));
        assert_eq!(
            (summary.word.as_str(), summary.tone),
            ("Exited", MobileStatusTone::Error)
        );
        assert_eq!(summary.line, "Claude Code");
        assert_eq!(summary.refused.as_deref(), Some("Gone"));
        assert!(summary.turns.is_empty() && summary.steps.is_empty());
        assert_eq!((summary.report, summary.ended_ms), (None, None));
    }

    #[test]
    fn a_conversation_reads_from_its_first_prompt_to_its_latest_turns() {
        let summary = read(serde_json::json!({
            "preview": {"first": "Do it", "recent": [
                {"speaker": "user", "text": "And?"}, {"speaker": "agent", "text": "Done"}]},
            "resume": {"state": "ready", "past": tsumugi_model::Past::default()},
        }));
        let turns: Vec<_> = summary
            .turns
            .iter()
            .map(|turn| (turn.who.as_str(), turn.text.as_str()))
            .collect();
        assert_eq!(
            turns,
            [
                ("First prompt", "Do it"),
                ("You", "And?"),
                ("Agent", "Done")
            ]
        );
        assert_eq!(summary.refused, None);
    }
}
