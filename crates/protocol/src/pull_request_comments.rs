//! Pull request feedback shared by the work host and its clients.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tsumugi_model::github::{LinkedPull, PullKey};

/// The feedback a client can act on without reading its contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestCommentSummary {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_checks: Vec<String>,
    pub pull: LinkedPull,
    pub pending: u64,
    pub latest: u64,
    pub draft_ready: bool,
}

/// One selected revision of a remark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestCommentSelection {
    pub id: String,
    pub revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestComment {
    pub id: String,
    pub revision: String,
    pub kind: PullRequestCommentKind,
    pub author: Option<String>,
    pub body: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<PullRequestCommentLocation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullRequestCommentKind {
    Inline,
    Review,
    Conversation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestCommentLocation {
    pub path: String,
    pub side: Option<PullRequestCommentSide>,
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
    pub quote: Option<String>,
    pub resolved: bool,
    pub outdated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullRequestCommentSide {
    Old,
    New,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestCommentsDraft {
    pub revision: String,
    pub worktree: PathBuf,
    pub text: String,
}

/// The draft a successful session start should consume.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestCommentsDraftClaim {
    pub pull: PullKey,
    pub revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PullRequestCommentDelivery {
    Session { session: String, queued: bool },
    Draft { revision: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Answer, Ask, SessionStart};

    fn round_trip<
        T: serde::Serialize + serde::de::DeserializeOwned + std::fmt::Debug + PartialEq,
    >(
        message: T,
    ) {
        let wire = serde_json::to_value(&message).unwrap();
        let decoded = serde_json::from_value::<T>(wire).unwrap();
        assert_eq!(decoded, message);
    }

    #[test]
    fn comment_reads_sends_bridge_hints_delivery_answers_and_draft_starts_round_trip() {
        let pull = PullKey {
            repository: "o/r".into(),
            number: 42,
        };
        let read = Ask::ReadPullRequestComments { pull: pull.clone() };
        assert!(!read.mutates());
        round_trip(read);
        let send = Ask::SendPullRequestComments {
            pull: pull.clone(),
            entries: vec![PullRequestCommentSelection {
                id: "inline:abc".into(),
                revision: "v2".into(),
            }],
        };
        assert!(send.mutates());
        round_trip(send);
        round_trip(Ask::RefreshPullRequestComments {
            project: "project".into(),
            bot: "bot".into(),
            pull: pull.clone(),
        });
        round_trip(Answer::PullRequestComments {
            pending: vec![],
            draft: Some(PullRequestCommentsDraft {
                revision: "draft-1".into(),
                worktree: "/work".into(),
                text: "The selected feedback".into(),
            }),
            projects: vec!["project".into()],
            stale: false,
            send_unavailable: None,
        });
        for delivery in [
            PullRequestCommentDelivery::Session {
                session: "1".into(),
                queued: true,
            },
            PullRequestCommentDelivery::Draft {
                revision: "draft-1".into(),
            },
        ] {
            round_trip(Answer::PullRequestCommentsSent { delivery });
        }
        let start = SessionStart {
            pull_request_comments_draft: Some(PullRequestCommentsDraftClaim {
                pull,
                revision: "draft-1".into(),
            }),
            ..Default::default()
        };
        round_trip(Ask::StartSession(Box::new(start)));
        let ordinary = serde_json::to_value(SessionStart::default()).unwrap();
        assert!(ordinary.get("pull_request_comments_draft").is_none());
        round_trip(SessionStart::default());
    }
}
