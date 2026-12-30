//! Selection and delivery of feedback to a worktree's agent.
use std::collections::BTreeMap;
use tsumugi_core::host::{Hosts, Link};
use tsumugi_model::{EnvironmentId, github::PullKey};
use tsumugi_protocol::{
    Answer, Ask, PULL_REQUEST_COMMENTS, PullRequestComment, PullRequestCommentDelivery,
    PullRequestCommentKind, PullRequestCommentSelection, PullRequestCommentsDraft,
};

pub fn supported(hosts: &Hosts, environment: &EnvironmentId) -> bool {
    matches!(hosts.get(environment).map(|host| &host.link),
        Some(Link::Ready { version }) if *version >= PULL_REQUEST_COMMENTS)
}

pub fn label(
    hosts: &Hosts,
    environment: &EnvironmentId,
    slug: &str,
    number: u64,
) -> Option<String> {
    if slug.is_empty() || !supported(hosts, environment) {
        return None;
    }
    Some(
        crate::issues::inbox_mark(hosts.work(environment), slug, number).map_or_else(
            || "Review comments".into(),
            |mark| format!("Review comments · {mark}"),
        ),
    )
}

pub fn kind(comment: &PullRequestComment) -> &'static str {
    match comment.kind {
        _ if comment.id.starts_with("ci:") => "CI failure",
        PullRequestCommentKind::Inline => "Inline comment",
        PullRequestCommentKind::Review => "Review",
        PullRequestCommentKind::Conversation => "Conversation comment",
    }
}

#[derive(Default)]
pub struct Inbox {
    pub pending: Vec<PullRequestComment>,
    pub draft: Option<PullRequestCommentsDraft>,
    pub stale: bool,
    pub send_unavailable: Option<String>,
}

impl Inbox {
    pub fn read(answer: Answer, chosen: &mut BTreeMap<String, String>) -> Result<Self, String> {
        match answer {
            Answer::PullRequestComments {
                pending,
                draft,
                stale,
                send_unavailable,
                ..
            } => {
                chosen.retain(|id, revision| {
                    pending
                        .iter()
                        .any(|entry| &entry.id == id && &entry.revision == revision)
                });
                Ok(Self {
                    pending,
                    draft,
                    stale,
                    send_unavailable,
                })
            }
            Answer::Failed { text } => Err(text),
            _ => Err("The work host did not return review comments".into()),
        }
    }

    pub fn send(&self, pull: &PullKey, chosen: &BTreeMap<String, String>) -> Option<Ask> {
        if self.stale || self.send_unavailable.is_some() || chosen.is_empty() {
            return None;
        }
        let entries = selected_revisions(
            chosen,
            self.pending
                .iter()
                .map(|entry| (entry.id.as_str(), entry.revision.as_str())),
        );
        (!entries.is_empty()).then(|| Ask::SendPullRequestComments {
            pull: pull.clone(),
            entries,
        })
    }

    /// Refresh after a confirmed success or refusal. An uncertain delivery
    /// requires an explicit refresh before the next selection.
    pub fn delivered(answer: Answer, chosen: &mut BTreeMap<String, String>) -> (String, bool) {
        match answer {
            Answer::PullRequestCommentsSent { delivery: sent } => {
                chosen.clear();
                let message = match sent {
                    PullRequestCommentDelivery::Session {
                        session,
                        queued: true,
                    } => format!("Queued for session {session}"),
                    PullRequestCommentDelivery::Session {
                        session,
                        queued: false,
                    } => format!("Sent to session {session}"),
                    PullRequestCommentDelivery::Draft { .. } => {
                        "A new session’s draft is ready".into()
                    }
                };
                (message, true)
            }
            Answer::Failed { text } => (text, true),
            answer => {
                chosen.clear();
                let why = match answer {
                    Answer::Unconfirmed { text } => text,
                    _ => "The work host did not confirm delivery.".into(),
                };
                (
                    format!("{why} Refresh before choosing any more comments."),
                    false,
                )
            }
        }
    }
}

fn selected_revisions<'a>(
    selected: &BTreeMap<String, String>,
    current: impl Iterator<Item = (&'a str, &'a str)>,
) -> Vec<PullRequestCommentSelection> {
    current
        .filter(|(id, revision)| selected.get(*id).is_some_and(|value| value == revision))
        .map(|(id, revision)| PullRequestCommentSelection {
            id: id.into(),
            revision: revision.into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reloaded_comment_must_be_selected_again_if_its_revision_changed() {
        let selected = BTreeMap::from([
            ("unchanged".into(), "1".into()),
            ("edited".into(), "1".into()),
            ("removed".into(), "1".into()),
        ]);
        let selection = |id: &str, revision: &str| PullRequestCommentSelection {
            id: id.into(),
            revision: revision.into(),
        };
        let current = [selection("unchanged", "1"), selection("edited", "2")];
        assert_eq!(
            selected_revisions(
                &selected,
                current
                    .iter()
                    .map(|entry| (entry.id.as_str(), entry.revision.as_str()))
            ),
            vec![selection("unchanged", "1")],
        );
    }
}
