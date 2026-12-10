//! Reading the change of a session without a window's repository sight.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tsumugi_model::repository::{DiffLine, Rev};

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
    File { scope: ReviewScope, path: String },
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileReviewPatch {
    pub lines: Vec<DiffLine>,
    /// Byte ranges aligned with each line's original diff text.
    pub words: Vec<Vec<(usize, usize)>>,
}
