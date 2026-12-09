//! How the hooks of Claude Code and Codex say a session stands: its turn
//! ended, it failed, or a dialog asks it for a permission. A hook tells the
//! work host as it runs, ahead of the program's report and the screen, which
//! are left to say what a hook cannot: a turn that began with no prompt, or
//! work running behind one that ended.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tsumugi_model::{State, Wait};

/// How long a dialog the hook told of may be missing from the screen before
/// it is taken as answered: the hook runs ahead of the dialog being drawn.
const GRACE: Duration = Duration::from_secs(3);

/// How long a hook may have told that the turn ended before the program's own
/// report of it not coming is worth a line in the log.
const LATE: Duration = Duration::from_secs(5);

/// What a hook told of how a session stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    /// Its turn ended.
    TurnEnded,
    /// Its turn ended in an error, a rate limit or an outage.
    Failed,
    /// A dialog asks it for a permission.
    Permission,
    /// A request asks it for input.
    Input,
}

impl Told {
    /// What the hook named `event` of Claude Code or Codex tells, as the
    /// notification of the kind `notification` where it is one; none for a
    /// hook that tells nothing of how the session stands.
    pub fn of(event: &str, notification: Option<&str>) -> Option<Self> {
        match (event, notification) {
            ("Stop", _) | ("Notification", Some("idle_prompt")) => Some(Self::TurnEnded),
            ("StopFailure", _) => Some(Self::Failed),
            ("PermissionRequest", _) | ("Notification", Some("permission_prompt")) => {
                Some(Self::Permission)
            }
            ("Notification", Some("elicitation_dialog")) => Some(Self::Input),
            _ => None,
        }
    }
}

/// How a session stands by what its hooks told, and whether the program's own
/// report of it has been late.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hooked {
    pub state: State,
    pub told: Told,
    /// The hook told long ago that the turn ended, and the program still
    /// reports it working; true once.
    pub late: Option<Duration>,
}

#[derive(Debug, Clone)]
struct Entry {
    told: Told,
    at: Instant,
    /// What the program or the screen showed when first read after the hook,
    /// so that another is known to be news, not what the hook was about.
    first: Option<State>,
    /// It showed otherwise since.
    moved: bool,
    logged: bool,
}

/// What each session's hooks last told, by the session's id.
#[derive(Debug, Default)]
pub struct Tells {
    by_session: BTreeMap<String, Entry>,
}

impl Tells {
    /// `session`'s hook told `told` as of `now`.
    pub fn tell(&mut self, session: &str, told: Told, now: Instant) {
        self.by_session.insert(
            session.to_string(),
            Entry {
                told,
                at: now,
                first: None,
                moved: false,
                logged: false,
            },
        );
    }

    /// `session` goes on: what its hooks told no longer stands.
    pub fn forget(&mut self, session: &str) {
        self.by_session.remove(session);
    }

    /// How `session` stands by what its hooks told, as its program reports
    /// `reported` and its screen reads as `seen`, as of `now`; none while its
    /// hooks tell nothing the report and the screen do not.
    pub fn adjust(
        &mut self,
        session: &str,
        reported: &State,
        seen: Option<&State>,
        now: Instant,
    ) -> Option<Hooked> {
        let entry = self.by_session.get_mut(session)?;
        if entry.first.get_or_insert_with(|| reported.clone()) != reported {
            entry.moved = true;
        }
        let told = entry.told;
        let carries = matches!(reported, State::Working | State::Done | State::Idle);
        let state = match told {
            // A report of anything else says more than the hook.
            Told::TurnEnded if !entry.moved && *reported == State::Working => Some(State::Done),
            Told::TurnEnded => None,
            // Stays through the report that the turn ended, until a turn
            // is reported again.
            Told::Failed if entry.moved && *reported == State::Working => None,
            Told::Failed => carries.then_some(State::Failed),
            Told::Permission | Told::Input => {
                let gone = seen.is_some_and(|seen| {
                    !matches!(seen, State::Waiting(_)) && now.duration_since(entry.at) > GRACE
                });
                let wait = match told {
                    Told::Permission => Wait::Permission,
                    _ => Wait::Input,
                };
                (!entry.moved && !gone && carries).then_some(State::Waiting(wait))
            }
        };
        let Some(state) = state else {
            // Said what the report says, or no longer stands: left as it is
            // for the next hook to replace, or the session to go on.
            if entry.moved || matches!(told, Told::Permission | Told::Input) {
                self.by_session.remove(session);
            }
            return None;
        };
        let held = now.duration_since(entry.at);
        let late = (told == Told::TurnEnded && held >= LATE && !entry.logged).then(|| {
            entry.logged = true;
            held
        });
        Some(Hooked { state, told, late })
    }
}

static TELLS: Mutex<Option<Tells>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Tells) -> T) -> T {
    f(TELLS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Tells::default))
}

/// `session`'s hook told `told`.
pub fn tell(session: &str, told: Told) {
    with(|tells| tells.tell(session, told, Instant::now()));
}

/// `session` goes on, and what its hooks told no longer stands.
pub fn forget(session: &str) {
    with(|tells| tells.forget(session));
}

/// What [`adjust`] would say, with nothing noted: to explain, not to follow.
pub fn peek(session: &str, reported: &State, seen: Option<&State>) -> Option<Hooked> {
    with(|tells| {
        let entry = tells.by_session.get(session)?.clone();
        let mut scratch = Tells::default();
        scratch.by_session.insert(session.to_string(), entry);
        scratch.adjust(session, reported, seen, Instant::now())
    })
}

/// [`Tells::adjust`] for a session as it is read now.
pub fn adjust(session: &str, reported: &State, seen: Option<&State>) -> Option<Hooked> {
    with(|tells| tells.adjust(session, reported, seen, Instant::now()))
}

/// Forgets every session but those `kept`.
pub fn keep_only(kept: &[String]) {
    with(|tells| tells.by_session.retain(|id, _| kept.contains(id)));
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "s1";
    const PERMISSION: State = State::Waiting(Wait::Permission);

    fn secs(start: Instant, s: u64) -> Instant {
        start + Duration::from_secs(s)
    }

    fn state(hooked: Option<Hooked>) -> Option<State> {
        hooked.map(|hooked| hooked.state)
    }

    #[test]
    fn a_hook_names_what_it_tells_and_the_rest_tell_nothing() {
        assert_eq!(Told::of("Stop", None), Some(Told::TurnEnded));
        assert_eq!(Told::of("StopFailure", None), Some(Told::Failed));
        assert_eq!(Told::of("PermissionRequest", None), Some(Told::Permission));
        assert_eq!(
            Told::of("Notification", Some("idle_prompt")),
            Some(Told::TurnEnded)
        );
        assert_eq!(
            Told::of("Notification", Some("permission_prompt")),
            Some(Told::Permission)
        );
        assert_eq!(
            Told::of("Notification", Some("elicitation_dialog")),
            Some(Told::Input)
        );
        assert_eq!(Told::of("Notification", Some("auth_success")), None);
        assert_eq!(Told::of("Notification", None), None);
        assert_eq!(Told::of("PreToolUse", None), None);
    }

    #[test]
    fn a_turn_the_hook_ended_shows_as_done_under_a_report_of_working() {
        let (mut tells, now) = (Tells::default(), Instant::now());
        tells.tell(S, Told::TurnEnded, now);

        let hooked = tells.adjust(S, &State::Working, None, now);

        assert_eq!(state(hooked), Some(State::Done));
    }

    #[test]
    fn a_turn_the_hook_ended_adds_nothing_to_a_report_that_says_so() {
        let (mut tells, now) = (Tells::default(), Instant::now());
        tells.tell(S, Told::TurnEnded, now);

        assert_eq!(tells.adjust(S, &State::Done, None, now), None);
        assert_eq!(tells.adjust(S, &State::Idle, None, now), None);
    }

    #[test]
    fn a_report_that_changed_after_the_hook_is_news_and_ends_what_the_hook_told() {
        let (mut tells, start) = (Tells::default(), Instant::now());
        tells.tell(S, Told::TurnEnded, start);
        assert!(tells.adjust(S, &State::Working, None, start).is_some());

        assert_eq!(tells.adjust(S, &State::Done, None, secs(start, 1)), None);
        // A turn that begins after it is working, not done.
        assert_eq!(tells.adjust(S, &State::Working, None, secs(start, 2)), None);
    }

    #[test]
    fn a_turn_ended_hook_and_a_prompt_after_it_leave_the_session_working() {
        let (mut tells, now) = (Tells::default(), Instant::now());
        tells.tell(S, Told::TurnEnded, now);
        tells.forget(S);

        assert_eq!(tells.adjust(S, &State::Working, None, now), None);
    }

    #[test]
    fn a_hook_that_told_of_a_session_is_never_taken_for_another() {
        let (mut tells, now) = (Tells::default(), Instant::now());
        tells.tell(S, Told::TurnEnded, now);

        assert_eq!(tells.adjust("s2", &State::Working, None, now), None);
    }

    #[test]
    fn a_dialog_the_hook_told_of_shows_as_waiting_on_a_permission() {
        let (mut tells, now) = (Tells::default(), Instant::now());
        tells.tell(S, Told::Permission, now);

        let hooked = tells.adjust(S, &State::Working, None, now).unwrap();

        assert_eq!(hooked.state, PERMISSION);
        assert_eq!(hooked.told, Told::Permission);
    }

    #[test]
    fn a_dialog_stands_while_the_screen_shows_it_and_ends_once_it_does_not() {
        let (mut tells, start) = (Tells::default(), Instant::now());
        tells.tell(S, Told::Permission, start);
        let at = |tells: &mut Tells, s, seen: Option<&State>| {
            state(tells.adjust(S, &State::Working, seen, secs(start, s)))
        };

        // Not drawn yet.
        assert_eq!(at(&mut tells, 1, Some(&State::Working)), Some(PERMISSION));
        assert_eq!(at(&mut tells, 30, Some(&PERMISSION)), Some(PERMISSION));
        assert_eq!(at(&mut tells, 31, None), Some(PERMISSION), "unreadable");
        assert_eq!(at(&mut tells, 32, Some(&State::Working)), None);
        assert_eq!(at(&mut tells, 33, Some(&PERMISSION)), None, "told once");
    }

    #[test]
    fn a_request_for_input_shows_as_waiting_for_input() {
        let (mut tells, now) = (Tells::default(), Instant::now());
        tells.tell(S, Told::Input, now);

        let hooked = tells.adjust(S, &State::Done, None, now);

        assert_eq!(state(hooked), Some(State::Waiting(Wait::Input)));
    }

    #[test]
    fn a_failure_shows_as_failed_through_the_report_that_the_turn_ended() {
        let (mut tells, start) = (Tells::default(), Instant::now());
        tells.tell(S, Told::Failed, start);
        let at = |tells: &mut Tells, s, reported: &State| {
            state(tells.adjust(S, reported, None, secs(start, s)))
        };

        assert_eq!(at(&mut tells, 0, &State::Working), Some(State::Failed));
        assert_eq!(at(&mut tells, 1, &State::Idle), Some(State::Failed));
        assert_eq!(at(&mut tells, 60, &State::Done), Some(State::Failed));
        assert_eq!(at(&mut tells, 61, &State::Working), None, "a new turn");
    }

    #[test]
    fn a_failure_is_left_to_a_report_that_is_not_about_the_turn() {
        let (mut tells, now) = (Tells::default(), Instant::now());
        tells.tell(S, Told::Failed, now);

        assert_eq!(tells.adjust(S, &PERMISSION, None, now), None);
    }

    #[test]
    fn a_turn_the_hook_ended_and_the_report_does_not_is_late_once() {
        let (mut tells, start) = (Tells::default(), Instant::now());
        tells.tell(S, Told::TurnEnded, start);
        let late = |tells: &mut Tells, s| {
            tells
                .adjust(S, &State::Working, None, secs(start, s))
                .unwrap()
                .late
        };

        assert_eq!(late(&mut tells, 1), None);
        assert_eq!(late(&mut tells, 6), Some(Duration::from_secs(6)));
        assert_eq!(late(&mut tells, 8), None);
    }

    #[test]
    fn only_the_sessions_kept_are_remembered() {
        let (mut tells, now) = (Tells::default(), Instant::now());
        tells.tell(S, Told::TurnEnded, now);
        tells.tell("s2", Told::TurnEnded, now);
        tells.by_session.retain(|id, _| id == "s2");

        assert_eq!(tells.adjust(S, &State::Working, None, now), None);
        assert!(tells.adjust("s2", &State::Working, None, now).is_some());
    }
}
