//! The starts the usage guard keeps waiting, as the window shows them.

use tsumugi_protocol::{HeldStart, WorkSnapshot};

/// The start of the issue `issue` that `work` tells is held.
pub fn of_issue<'a>(work: Option<&'a WorkSnapshot>, issue: &str) -> Option<&'a HeldStart> {
    work?
        .tree
        .held_starts
        .iter()
        .find(|held| held.issue.as_deref() == Some(issue))
}

/// The starts the session `session` asked for that wait for the user, the
/// oldest first.
pub fn asked_by<'a>(
    work: Option<&'a WorkSnapshot>,
    session: &str,
) -> impl Iterator<Item = &'a HeldStart> {
    work.into_iter()
        .flat_map(|work| &work.tree.held_starts)
        .filter(move |held| held.opener.as_deref() == Some(session))
}

/// What a start is held for at `now`, as `Main · Session 14% left · resets in
/// 1 h 51 min`.
pub fn about(held: &HeldStart, now: u64) -> String {
    let mut about = format!("{} · {}", held.profile, held.reading());
    if let Some(resets) = held.resets_ms.and_then(|at| at.checked_sub(now)) {
        about.push_str(" · resets ");
        about.push_str(&crate::details::until(resets));
    }
    about
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tsumugi_model::Agent;
    use tsumugi_model::usage::Window;
    use tsumugi_protocol::QuestionRead;

    pub(crate) fn held(key: u64, issue: Option<&str>, opener: Option<&str>) -> HeldStart {
        HeldStart {
            id: HeldStart::id_of(&key.to_string()),
            name: "Fix the login".into(),
            issue: issue.map(Into::into),
            opener: opener.map(Into::into),
            profile: "Main".into(),
            agent: Agent::Claude,
            window: Window::Session,
            left: 14,
            resets_ms: Some(6_660_000),
            paused: false,
            no_configured_fallbacks: false,
            question: QuestionRead {
                wait: key,
                questions: Vec::new(),
                secrets: Vec::new(),
            },
        }
    }

    #[test]
    fn a_held_start_is_found_by_its_issue_and_by_its_opener() {
        let mut work = WorkSnapshot::default();
        work.tree.held_starts = vec![held(1, Some("i"), None), held(2, None, Some("s"))];
        let work = Some(&work);
        assert_eq!(of_issue(work, "i").unwrap().id, "held-1");
        assert_eq!(of_issue(work, "other"), None);
        assert_eq!(asked_by(work, "s").count(), 1);
        assert_eq!(asked_by(None, "s").count(), 0);
    }

    #[test]
    fn a_held_start_says_its_profile_what_is_left_and_when_that_resets() {
        let held = held(1, None, None);
        assert_eq!(
            about(&held, 0),
            "Main · Session 14% left · resets in 1 h 51 min"
        );
        assert_eq!(about(&held, 6_660_001), "Main · Session 14% left");
    }
}
