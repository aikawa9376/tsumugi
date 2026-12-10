//! What a permission dialog of Claude Code asks about, and how it is answered.

use serde::{Deserialize, Serialize};

/// What the permission dialog a session waits on asks about, as its hook told
/// the work host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRequest {
    /// The number the host gave the request. An answer names it, so one
    /// meant for another dialog of the session is not taken for this one's.
    pub id: u64,
    /// The tool the agent asks to run, as the agent names it.
    pub tool: String,
    /// What the call acts on: the command, the path or the address; empty
    /// where the tool names none.
    pub target: String,
    /// What else the call is given, whole up to a limit.
    #[serde(default)]
    pub text: String,
    /// The dialog offers to allow the same for the rest of the session.
    pub offers_session: bool,
    /// The host judges the call destructive, so that it is never allowed for
    /// the session and is confirmed twice.
    pub dangerous: bool,
}

/// How a permission dialog is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionAnswer {
    /// Allow this call.
    Allow,
    /// Allow this call and the same for the rest of the session.
    AllowSession,
    /// Refuse this call.
    Deny,
}
