//! The model each session runs, as far as the host has learned it: what a
//! conversation reported when it was read, which a profile that leaves the
//! model to its agent never says beforehand.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// The model each session's conversation last reported, by the session's id.
#[derive(Default)]
struct Seen(Mutex<HashMap<String, String>>);

/// The one the host shares. Tests build a [`Seen`] of their own: a test that
/// forgets sessions through this one clears what a parallel test just noted.
static SEEN: LazyLock<Seen> = LazyLock::new(Default::default);

impl Seen {
    fn note(&self, session: &str, model: Option<&str>) {
        let Some(model) = model.map(str::trim).filter(|model| !model.is_empty()) else {
            return;
        };
        let mut seen = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if seen.get(session).is_none_or(|known| known != model) {
            seen.insert(session.to_owned(), model.to_owned());
        }
    }

    fn of(&self, session: &str, started_with: &str) -> String {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(session)
            .cloned()
            .unwrap_or_else(|| started_with.trim().to_owned())
    }

    fn keep_only(&self, kept: &[String]) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|session, _| kept.contains(session));
    }
}

/// Remember that the conversation of `session` reported `model`; a blank one
/// says nothing.
pub(crate) fn note(session: &str, model: Option<&str>) {
    SEEN.note(session, model);
}

/// The model `session` runs: the one its conversation reported, else
/// `started_with`, which is empty for a session left to its agent's default.
pub(crate) fn of(session: &str, started_with: &str) -> String {
    SEEN.of(session, started_with)
}

/// Forgets every session but those `kept`.
pub(crate) fn keep_only(kept: &[String]) {
    SEEN.keep_only(kept);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_conversation_reported_wins_over_what_the_session_started_with() {
        let seen = Seen::default();
        assert_eq!(seen.of("a", "opus"), "opus");
        assert_eq!(seen.of("a", ""), "");
        seen.note("a", Some("claude-opus-5-5"));
        assert_eq!(seen.of("a", "opus"), "claude-opus-5-5");
        seen.note("a", Some("claude-sonnet-5-5"));
        assert_eq!(seen.of("a", ""), "claude-sonnet-5-5");
    }

    #[test]
    fn a_blank_report_changes_nothing_and_a_session_gone_is_forgotten() {
        let seen = Seen::default();
        seen.note("b", Some("gpt-5"));
        seen.note("b", Some("  "));
        seen.note("b", None);
        assert_eq!(seen.of("b", ""), "gpt-5");
        seen.keep_only(&["other".to_owned()]);
        assert_eq!(seen.of("b", ""), "");
    }
}
