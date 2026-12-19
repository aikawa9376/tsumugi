//! The phone's view of shared pull request feedback.

use std::collections::BTreeMap;

use tsumugi_model::github::PullKey;
use tsumugi_protocol::{
    Answer, PullRequestComment, PullRequestCommentDelivery, PullRequestCommentKind,
    PullRequestCommentSelection, PullRequestCommentSide, PullRequestCommentSummary,
};

use crate::issues::PullRequest;
use crate::reply::Outcome;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PullFeedbackSummary {
    pub failed_checks: Vec<String>,
    pub pull: PullRequest,
    pub pending: u64,
    pub draft_ready: bool,
}

impl From<&PullRequestCommentSummary> for PullFeedbackSummary {
    fn from(row: &PullRequestCommentSummary) -> Self {
        Self {
            pull: (&row.pull).into(),
            failed_checks: row.failed_checks.clone(),
            pending: row.pending,
            draft_ready: row.draft_ready,
        }
    }
}

#[derive(Debug, uniffi::Record)]
pub struct PullFeedback {
    pub pending: Vec<PullFeedbackEntry>,
    pub draft_ready: bool,
    pub projects: Vec<String>,
    pub stale: bool,
    pub send_unavailable: Option<String>,
}

impl TryFrom<Answer> for PullFeedback {
    type Error = String;

    fn try_from(answer: Answer) -> Result<Self, String> {
        match answer {
            Answer::PullRequestComments {
                pending,
                draft,
                projects,
                stale,
                send_unavailable,
            } => Ok(Self {
                pending: pending.into_iter().map(Into::into).collect(),
                draft_ready: draft.is_some(),
                projects,
                stale,
                send_unavailable,
            }),
            Answer::Failed { text } => Err(text),
            _ => Err("The work host did not return review comments".into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct PullFeedbackSelection {
    pub id: String,
    pub revision: String,
}

impl From<PullFeedbackSelection> for PullRequestCommentSelection {
    fn from(entry: PullFeedbackSelection) -> Self {
        Self {
            id: entry.id,
            revision: entry.revision,
        }
    }
}

#[derive(Debug, uniffi::Record)]
pub struct PullFeedbackEntry {
    pub selection: PullFeedbackSelection,
    pub kind: String,
    pub author: Option<String>,
    pub body: String,
    pub url: String,
    pub review_state: Option<String>,
    pub location: Option<PullFeedbackLocation>,
}

#[derive(Debug, uniffi::Record)]
pub struct PullFeedbackLocation {
    pub path: String,
    pub side: Option<String>,
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
    pub quote: Option<String>,
    pub resolved: bool,
    pub outdated: bool,
}

impl From<PullRequestComment> for PullFeedbackEntry {
    fn from(entry: PullRequestComment) -> Self {
        let failed = entry.id.starts_with("ci:");
        Self {
            selection: PullFeedbackSelection {
                id: entry.id,
                revision: entry.revision,
            },
            kind: match entry.kind {
                _ if failed => "CI failure",
                PullRequestCommentKind::Inline => "Inline comment",
                PullRequestCommentKind::Review => "Review",
                PullRequestCommentKind::Conversation => "Conversation comment",
            }
            .into(),
            author: entry.author,
            body: entry.body,
            url: entry.url,
            review_state: entry.review_state,
            location: entry.location.map(|location| PullFeedbackLocation {
                path: location.path,
                side: location.side.map(|side| match side {
                    PullRequestCommentSide::Old => "old side".into(),
                    PullRequestCommentSide::New => "new side".into(),
                }),
                start_line: location.start_line,
                end_line: location.end_line,
                quote: location.quote,
                resolved: location.resolved,
                outdated: location.outdated,
            }),
        }
    }
}

#[derive(Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PullFeedbackDelivery {
    Session { session: String, queued: bool },
    Draft,
    Failed { why: String },
    Unconfirmed { why: String },
}

impl From<PullRequestCommentDelivery> for PullFeedbackDelivery {
    fn from(delivery: PullRequestCommentDelivery) -> Self {
        match delivery {
            PullRequestCommentDelivery::Session { session, queued } => {
                Self::Session { session, queued }
            }
            PullRequestCommentDelivery::Draft { .. } => Self::Draft,
        }
    }
}

impl From<Outcome> for PullFeedbackDelivery {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Refused { why } | Outcome::NotSent { why } => Self::Failed { why },
            Outcome::Unknown { why } => Self::Unconfirmed { why },
            Outcome::Sent => Self::Unconfirmed {
                why: "The work host did not say where the comments went".into(),
            },
        }
    }
}

/// The first list is the baseline of this connection. The same pending
/// comments may disappear while a pull is closed and reappear on reopening.
#[derive(Debug, Default)]
pub(crate) struct CommentArrivals {
    seen: Option<BTreeMap<PullKey, u64>>,
}

impl CommentArrivals {
    pub(crate) fn take(&mut self, rows: Vec<PullRequestCommentSummary>) -> Vec<PullRequest> {
        let Some(seen) = &mut self.seen else {
            self.seen = Some(
                rows.into_iter()
                    .map(|row| (row.pull.key, row.latest))
                    .collect(),
            );
            return Vec::new();
        };
        rows.into_iter()
            .filter_map(|row| {
                let latest = seen.entry(row.pull.key.clone()).or_default();
                let arrived = row.pending > 0 && row.latest > *latest;
                *latest = (*latest).max(row.latest);
                arrived.then(|| {
                    let mut pull = PullRequest::from(&row.pull);
                    if !row.failed_checks.is_empty() {
                        pull.title = format!("CI failed · {}", row.failed_checks.join(", "));
                    }
                    pull
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::github::LinkedPull;

    fn summary(number: u64, pending: u64, latest: u64) -> PullRequestCommentSummary {
        PullRequestCommentSummary {
            failed_checks: vec![],
            pull: LinkedPull {
                key: PullKey {
                    repository: "org/repo".into(),
                    number,
                },
                title: format!("Pull {number}"),
                url: format!("https://github.com/org/repo/pull/{number}"),
                stage: None,
                stale: false,
            },
            pending,
            latest,
            draft_ready: false,
        }
    }

    #[test]
    fn notification_stream_alerts_only_for_arrivals_after_its_first_list() {
        let mut arrivals = CommentArrivals::default();
        assert!(arrivals.take(vec![summary(1, 2, 2)]).is_empty());
        assert!(arrivals.take(vec![summary(1, 1, 2)]).is_empty());
        assert!(arrivals.take(Vec::new()).is_empty());
        assert!(arrivals.take(vec![summary(1, 1, 2)]).is_empty());
        assert_eq!(
            arrivals
                .take(vec![summary(1, 2, 3), summary(2, 1, 1)])
                .iter()
                .map(|pull| pull.number)
                .collect::<Vec<_>>(),
            [1, 2],
        );
    }

    #[test]
    fn an_empty_initial_list_still_establishes_a_notification_baseline() {
        let mut arrivals = CommentArrivals::default();
        assert!(arrivals.take(Vec::new()).is_empty());
        assert_eq!(arrivals.take(vec![summary(1, 1, 1)]).len(), 1);
    }
}
