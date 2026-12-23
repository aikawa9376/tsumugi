//! Lessons: what the work host draws from a task's end for the user to keep.

use serde::{Deserialize, Serialize};

/// Whether the work host looks for lesson candidates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LessonsSettings {
    /// Look for a lesson when a task's worker or leader reports its end and
    /// when a commit passes the gate after a failure, by one run of the model
    /// that corrects dictation. A lesson found waits in Catch Up and is
    /// written only where you approve it.
    pub enabled: bool,
}

impl Default for LessonsSettings {
    fn default() -> Self {
        Self { enabled: true }
    }
}
