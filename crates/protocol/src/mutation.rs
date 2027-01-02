//! Admission and results of changes whose replies may be lost.

use crate::{Answer, Ask, Request};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutationStamp {
    pub instance: String,
    pub work: String,
    pub terminal: String,
    pub epoch: u64,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum MutationState {
    Accepted,
    Result { answer: Box<Answer> },
    Unknown,
    Retired,
    Conflict,
    Full,
    Rejected { text: String },
}

impl Ask {
    pub fn mutates(&self) -> bool {
        !matches!(
            self,
            // These must travel on the live socket in order. An edit consumes
            // a connection-local hold and cannot be replayed after reconnect.
            Self::HoldQueued { .. } | Self::EditQueued { .. } | Self::ReleaseQueued { .. }
                | Self::BrowserResult { .. }
                | Self::ReadTerminalForeground { .. }
                | Self::LayoutResult { .. }
                | Self::TerminalHost
                | Self::PathEntries { .. }
                | Self::ReadObsidianVault
                | Self::ReadCatchUp
                | Self::ReadReport { .. }
                | Self::ReadEndedSession { .. }
                | Self::SummarizeEndedSession { .. }
                | Self::ReadMobileSettings
                | Self::ReadMobileReadiness { .. }
                | Self::PastPreview { .. }
                | Self::ReadBotTidy { .. }
                | Self::ReadBotConnectors { .. }
                | Self::ListProjectSecrets { .. }
                | Self::SaveProjectSecret { .. }
                | Self::AnswerSecrets { .. }
                | Self::DeleteProjectSecret { .. }
                | Self::ReadBotSlack { .. }
                | Self::ChangeBotSlack { .. }
                | Self::ReadMcpServers
                | Self::SaveMcpServers { .. }
                | Self::SearchMcpRegistry { .. }
                | Self::ProbeMcpServer { .. }
                | Self::McpOAuth { .. }
                | Self::DiscoverMcpServers
                | Self::SetBotConnectorClient { .. }
                | Self::StartBotConnectorLogin { .. }
                | Self::FinishBotConnectorLogin { .. }
                | Self::SignOutBotConnector { .. }
                | Self::ListSkills
                | Self::PreviewSkill { .. }
                | Self::SearchSkills { .. }
                | Self::CheckSkillUpdate { .. }
                | Self::ResolveExternalSkill { .. }
                | Self::ReadBotChat { .. }
                | Self::ReadBotLatestReply { .. }
                | Self::Drafts
                | Self::Review { .. }
                | Self::Readiness { .. }
                | Self::LineThreads { .. }
                | Self::Viewed { .. }
                | Self::ReviewGuide { .. }
                | Self::ReadMobileReview { .. }
                | Self::ReadReviewResume { .. }
                | Self::ReadReviewSince { .. }
                | Self::ReadReviewCommentHistory { .. }
                | Self::ReadPullRequestComments { .. }
                | Self::Written { .. }
                | Self::ReadBotDrawing { .. }
                | Self::ReadBotPicture { .. }
                | Self::ViewerChunk { .. }
                | Self::Picture { .. }
                | Self::DiffPicture { .. }
                | Self::DiffFile { .. }
                | Self::Compare { .. }
                | Self::LoginStanding { .. }
                | Self::UsageProfiles
                | Self::PhoneLogin(_)
                | Self::RefineVoiceInput { .. }
                | Self::InterruptSession { .. }
                | Self::ReadSessionScreen { .. }
                | Self::ReadTerminalScreen { .. }
                | Self::SendTerminalKeys { .. }
                // Console text stays stamped so replay cannot submit a command twice.
                | Self::SendSessionKeys { .. }
                | Self::Cloned { .. }
                | Self::Apply { .. }
                | Self::MutationStatus { .. }
                | Self::MutationEpoch
        )
    }
}

impl Request {
    pub fn mutates(&self) -> bool {
        match self {
            Self::Ask { ask, .. } => ask.mutates(),
            Self::Stop { .. }
            | Self::Kill { .. }
            | Self::Rename { .. }
            | Self::HandBackName { .. }
            | Self::Release { .. }
            | Self::EndIdleShell { .. }
            | Self::EndTerminal { .. }
            | Self::RenameTerminal { .. }
            | Self::SetTerminalFloating { .. }
            | Self::KeepWorkspace { .. }
            | Self::DropWorkspace { .. } => true,
            _ => false,
        }
    }
}

#[cfg(test)]
#[test]
fn obsidian_vault_selection_and_clear_are_mutations_but_reading_is_not() {
    use crate::ObsidianVaultEdit;

    let read = Ask::ReadObsidianVault;
    let select = Ask::SetObsidianVault {
        edit: ObsidianVaultEdit::Select {
            path: "/work/My Vault".into(),
        },
    };
    let clear = Ask::SetObsidianVault {
        edit: ObsidianVaultEdit::Clear,
    };
    for (ask, mutates) in [(read, false), (select, true), (clear, true)] {
        assert_eq!(ask.mutates(), mutates);
        assert_eq!(crate::decode::<Ask>(&crate::encode(&ask)).unwrap(), ask);
    }
    assert!(crate::decode::<Ask>(r#"{"type":"set_obsidian_vault"}"#).is_err());
}

#[cfg(test)]
#[test]
fn catch_up_wire_carries_the_read_boundary_and_acknowledgment_result() {
    use tsumugi_model::Wait;
    use tsumugi_model::catch_up::{
        Acknowledged, Boundary, Group, Question, QuestionKind, Snapshot,
    };

    let read = Ask::ReadCatchUp;
    let acknowledge = Ask::AcknowledgeCatchUp { through: 12 };
    assert!(!read.mutates());
    assert!(acknowledge.mutates());
    for ask in [read, acknowledge] {
        assert_eq!(crate::decode::<Ask>(&crate::encode(&ask)).unwrap(), ask);
    }
    let answers = [
        Answer::CatchUp(Snapshot {
            checkpoint: 8,
            through: 12,
            coverage_started_at_ms: 100,
            acknowledged_at_ms: Some(101),
            snapshot_at_ms: Some(120),
            lost_through: Some(Boundary {
                sequence: 9,
                at_ms: 110,
            }),
            projects: vec![Group {
                project: None,
                questions: vec![Question {
                    session: "session".into(),
                    name: "Waiting session".into(),
                    kind: QuestionKind::Dialog { wait: Wait::Input },
                }],
                reports: vec![],
                previous_replies: vec![tsumugi_model::catch_up::PreviousReply {
                    bot: "Reviewer".into(),
                    at_ms: 113,
                    text: "Done".into(),
                    tidy: true,
                    code: "k7f3".parse().unwrap(),
                }],
                lessons: vec![],
                events: vec![],
            }],
        }),
        Answer::CatchUpAcknowledged(Acknowledged {
            checkpoint: 12,
            through: 13,
        }),
        Answer::Failed {
            text: "cannot read".into(),
        },
    ];
    for answer in answers {
        assert_eq!(
            crate::decode::<Answer>(&crate::encode(&answer)).unwrap(),
            answer
        );
    }
}

#[cfg(test)]
#[test]
fn correcting_dictation_is_no_mutation_and_leaves_an_empty_draft_out() {
    let ask = |existing_text: &str| Ask::RefineVoiceInput {
        session: "7".into(),
        raw_text: "ワークツリーを\n作って".into(),
        existing_text: existing_text.into(),
    };
    for ask in [ask(""), ask("まず")] {
        assert!(!ask.mutates());
        assert_eq!(crate::decode::<Ask>(&crate::encode(&ask)).unwrap(), ask);
    }
    assert!(!crate::encode(&ask("")).contains("existing_text"));
}
