//! The model each session runs, as far as the host has learned it: what a
//! conversation reported when it was read, which a profile that leaves the
//! model to its agent never says beforehand.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// The model each session's conversation last reported, by the session's id.
static SEEN: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);

/// Remember that the conversation of `session` reported `model`; a blank one
/// says nothing.
pub(crate) fn note(session: &str, model: Option<&str>) {
    let Some(model) = model.map(str::trim).filter(|model| !model.is_empty()) else {
        return;
    };
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.get(session).is_none_or(|known| known != model) {
        seen.insert(session.to_owned(), model.to_owned());
    }
}

/// The model `session` runs: the one its conversation reported, else
/// `started_with`, which is empty for a session left to its agent's default.
pub(crate) fn of(session: &str, started_with: &str) -> String {
    SEEN.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(session)
        .cloned()
        .unwrap_or_else(|| started_with.trim().to_owned())
}

/// Forgets every session but those `kept`.
pub(crate) fn keep_only(kept: &[String]) {
    SEEN.lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|session, _| kept.contains(session));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_conversation_reported_wins_over_what_the_session_started_with() {
        assert_eq!(of("models-a", "opus"), "opus");
        assert_eq!(of("models-a", ""), "");
        note("models-a", Some("claude-opus-5-5"));
        assert_eq!(of("models-a", "opus"), "claude-opus-5-5");
        note("models-a", Some("claude-sonnet-5-5"));
        assert_eq!(of("models-a", ""), "claude-sonnet-5-5");
    }

    #[test]
    fn a_blank_report_changes_nothing_and_a_session_gone_is_forgotten() {
        note("models-b", Some("gpt-5"));
        note("models-b", Some("  "));
        note("models-b", None);
        assert_eq!(of("models-b", ""), "gpt-5");
        keep_only(&["models-other".to_owned()]);
        assert_eq!(of("models-b", ""), "");
    }
}
