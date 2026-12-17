//! Reading the change of a session without a window's repository sight.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tsumugi_model::repository::{DiffLine, Rev};

/// How much of a worktree's change a mobile review reads. Anything but the
/// default needs version 70 advertised, and is never sent to a host without it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewRange {
    /// The change every reader of the worktree takes by default: against the
    /// base it parted from, or its uncommitted changes where it has none.
    #[default]
    Worktree,
    /// What is not committed, whatever the base.
    Uncommitted,
}

impl ReviewRange {
    pub fn is_default(&self) -> bool {
        *self == Self::Worktree
    }
}

/// A selected session's change at the time it was opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewScope {
    pub worktree: PathBuf,
    pub rev: Rev,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MobileReviewRead {
    Count,
    Overview,
    File {
        scope: ReviewScope,
        path: String,
    },
    /// The shared reading position, answered as `ReviewResume`. Needs
    /// version 66 advertised, as do the next two.
    Resume,
    /// What changed since the confirmed review point, answered as
    /// `ReviewSince`.
    Since,
    /// The comments of the change with their history, answered as
    /// `ReviewCommentHistory`.
    Comments,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileReviewFile {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MobileReviewGeneration {
    Running,
    Failed { text: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileReviewOverview {
    pub scope: ReviewScope,
    pub files: Vec<MobileReviewFile>,
    pub generation: Option<MobileReviewGeneration>,
    /// The range this overview is of. Absent from a host without version 70.
    #[serde(default, skip_serializing_if = "ReviewRange::is_default")]
    pub range: ReviewRange,
    /// What the worktree's own change is compared with, whichever range this
    /// is of: none where it has no base and is its uncommitted changes alone.
    /// Absent from a host without version 70.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_base: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileReviewPatch {
    pub lines: Vec<DiffLine>,
    /// Byte ranges aligned with each line's original diff text.
    pub words: Vec<Vec<(usize, usize)>>,
}

impl crate::Ask {
    /// The range of a mobile review ask, `Worktree` for any other ask.
    pub fn review_range(&self) -> ReviewRange {
        match self {
            Self::ReadMobileReview { range, .. }
            | Self::StartMobileReviewGuide { range, .. }
            | Self::SendMobileReview { range, .. } => *range,
            _ => ReviewRange::Worktree,
        }
    }
}
