//! What the project sheet of either window works out without drawing
//! anything.
use tsumugi_core::project_secrets::kind_label;
use tsumugi_model::time::ago;
use tsumugi_protocol::{ProjectSecret, ProjectSecretKind};

/// The line under an entry's name: a variable's value, or whether a secret is
/// set and since when, and how many commands may use it.
pub fn summary(entry: &ProjectSecret, now: u64) -> String {
    let value = match entry.kind {
        ProjectSecretKind::Variable => entry.value.clone().unwrap_or_default(),
        ProjectSecretKind::Secret if entry.set => format!(
            "Set · updated {}",
            ago(now.saturating_sub(entry.updated_ms))
        ),
        ProjectSecretKind::Secret => "Not set".into(),
    };
    let count = entry.allowed_commands.len();
    let plural = if count == 1 { "" } else { "s" };
    format!(
        "{} · {value} · {count} allowed command{plural}",
        kind_label(entry.kind)
    )
}
