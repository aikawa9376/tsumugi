//! A session whose program reports it working or waiting on the user while
//! its screen has contradicted that report for good: the report that ended
//! the turn or closed the dialog never came, and the session would stay
//! there for ever.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use tsumugi_model::State;

/// How long the screen must contradict a report of working or waiting, read
/// after read, before the report is taken as lost. A pause between two tools
/// shows the spinner again within a read or two, so this leaves no doubt.
const AFTER: Duration = Duration::from_secs(20);

/// What report each session's screen began to contradict, and when, by its
/// id in the terminal host.
static SINCE: LazyLock<Mutex<HashMap<u128, (State, Instant)>>> = LazyLock::new(Default::default);

fn contradicts(reported: &State, seen: Option<&State>, dialog: bool) -> bool {
    !dialog
        && match (reported, seen) {
            // Work running behind the turn shows no spinner either.
            (State::Working, Some(State::Idle | State::Background)) => true,
            (State::Waiting(_), Some(State::Idle | State::Background | State::Working)) => true,
            _ => false,
        }
}

/// How long the screen of the session `id`, whose program reports `reported`
/// while its screen reads `seen` (with `dialog` holding it), has
/// contradicted that report as of `now`, noted in `since`, once that is
/// `after` or more: the report is then taken as lost.
fn lost(
    since: &mut HashMap<u128, (State, Instant)>,
    id: u128,
    reported: &State,
    seen: Option<&State>,
    dialog: bool,
    now: Instant,
    after: Duration,
) -> Option<Duration> {
    if !contradicts(reported, seen, dialog) {
        since.remove(&id);
        return None;
    }
    let (held, began) = since.entry(id).or_insert_with(|| (reported.clone(), now));
    if *held != *reported {
        *held = reported.clone();
        *began = now;
    }
    let elapsed = now.duration_since(*began);
    (elapsed >= after).then_some(elapsed)
}

/// [`lost`] for a session as it is read now.
pub(crate) fn report_lost(
    id: u128,
    reported: &State,
    seen: Option<&State>,
    dialog: bool,
) -> Option<Duration> {
    let mut since = SINCE.lock().unwrap_or_else(|e| e.into_inner());
    lost(
        &mut since,
        id,
        reported,
        seen,
        dialog,
        Instant::now(),
        AFTER,
    )
}

/// Forgets every session but those `kept`.
pub(crate) fn keep_only(kept: &[u128]) {
    let mut since = SINCE.lock().unwrap_or_else(|e| e.into_inner());
    since.retain(|id, _| kept.contains(id));
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFTER: Duration = Duration::from_secs(20);

    #[test]
    fn a_report_of_working_under_an_idle_screen_is_lost_once_the_screen_stays_idle() {
        let (mut since, start) = (HashMap::new(), Instant::now());
        let mut at = |s: u64, reported: &State, seen: &State| {
            lost(
                &mut since,
                7,
                reported,
                Some(seen),
                false,
                start + Duration::from_secs(s),
                AFTER,
            )
            .is_some()
        };

        assert!(!at(0, &State::Working, &State::Idle));
        assert!(!at(19, &State::Working, &State::Idle));
        assert!(at(20, &State::Working, &State::Idle));
        assert!(at(40, &State::Working, &State::Idle));
    }

    #[test]
    fn a_spinner_seen_again_or_another_report_starts_the_time_anew() {
        let (mut since, start) = (HashMap::new(), Instant::now());
        let mut at = |s: u64, reported: &State, seen: Option<&State>| {
            lost(
                &mut since,
                7,
                reported,
                seen,
                false,
                start + Duration::from_secs(s),
                AFTER,
            )
            .is_some()
        };

        assert!(!at(0, &State::Working, Some(&State::Idle)));
        assert!(!at(15, &State::Working, Some(&State::Working)));
        assert!(!at(25, &State::Working, Some(&State::Idle)));
        assert!(!at(30, &State::Working, None), "an unreadable screen");
        assert!(!at(44, &State::Working, Some(&State::Idle)));
        assert!(!at(50, &State::Done, Some(&State::Idle)));
        assert!(!at(60, &State::Working, Some(&State::Idle)));
        assert!(at(80, &State::Working, Some(&State::Idle)));
    }

    #[test]
    fn work_running_behind_a_turn_reads_as_idle_under_a_report_of_working() {
        let (mut since, start) = (HashMap::new(), Instant::now());
        let behind = Some(&State::Background);
        let mut at = |s: u64| {
            lost(
                &mut since,
                7,
                &State::Working,
                behind,
                false,
                start + Duration::from_secs(s),
                AFTER,
            )
            .is_some()
        };

        assert!(!at(0));
        assert!(at(20));
    }

    #[test]
    fn a_report_taken_as_lost_tells_how_long_the_screen_has_read_idle() {
        let (mut since, start) = (HashMap::new(), Instant::now());
        let idle = Some(&State::Idle);
        let at = |since: &mut _, s| {
            lost(
                since,
                7,
                &State::Working,
                idle,
                false,
                start + Duration::from_secs(s),
                AFTER,
            )
        };

        assert_eq!(at(&mut since, 0), None);
        assert_eq!(at(&mut since, 23), Some(Duration::from_secs(23)));
    }

    #[test]
    fn a_session_is_judged_alone() {
        let (mut since, start) = (HashMap::new(), Instant::now());
        let idle = Some(&State::Idle);

        assert!(lost(&mut since, 1, &State::Working, idle, false, start, AFTER).is_none());
        assert!(
            !lost(
                &mut since,
                2,
                &State::Working,
                idle,
                false,
                start + AFTER,
                AFTER
            )
            .is_some()
        );
        assert!(
            lost(
                &mut since,
                1,
                &State::Working,
                idle,
                false,
                start + AFTER,
                AFTER
            )
            .is_some()
        );
    }

    #[test]
    fn a_report_of_waiting_under_a_screen_without_a_dialog_is_lost_after_the_threshold() {
        use tsumugi_model::Wait;
        for wait in [Wait::Permission, Wait::Input, Wait::Other("a login".into())] {
            let reported = State::Waiting(wait);
            for seen in [State::Idle, State::Working, State::Background] {
                let (mut since, start) = (HashMap::new(), Instant::now());
                let mut at = |s: u64, seen: &State| {
                    lost(
                        &mut since,
                        7,
                        &reported,
                        Some(seen),
                        false,
                        start + Duration::from_secs(s),
                        AFTER,
                    )
                    .is_some()
                };
                assert!(!at(0, &seen), "{reported:?} / {seen:?}");
                assert!(!at(19, &seen), "{reported:?} / {seen:?}");
                assert!(at(20, &seen), "{reported:?} / {seen:?}");
                assert!(at(40, &seen), "{reported:?} / {seen:?}");
            }
            let (mut since, start) = (HashMap::new(), Instant::now());
            assert!(
                lost(
                    &mut since,
                    7,
                    &reported,
                    Some(&State::Working),
                    false,
                    start,
                    AFTER
                )
                .is_none()
            );
            assert!(
                lost(
                    &mut since,
                    7,
                    &reported,
                    Some(&State::Idle),
                    false,
                    start + AFTER,
                    AFTER
                )
                .is_some()
            );
        }
    }

    #[test]
    fn a_dialog_an_undecided_screen_or_a_changed_report_starts_the_time_anew() {
        use tsumugi_model::Wait;
        let (mut since, start) = (HashMap::new(), Instant::now());
        let waiting = State::Waiting(Wait::Permission);
        let mut at = |s: u64, reported: &State, seen: Option<&State>, dialog: bool| {
            lost(
                &mut since,
                7,
                reported,
                seen,
                dialog,
                start + Duration::from_secs(s),
                AFTER,
            )
            .is_some()
        };

        assert!(!at(0, &waiting, Some(&State::Idle), false));
        assert!(
            !at(15, &waiting, Some(&State::Waiting(Wait::Input)), true),
            "a dialog seen on screen"
        );
        assert!(!at(25, &waiting, Some(&State::Idle), false));
        assert!(
            !at(35, &waiting, Some(&State::Idle), true),
            "dialog flag holds even if state read idle"
        );
        assert!(!at(40, &waiting, Some(&State::Idle), false));
        assert!(!at(50, &waiting, None, false), "undecided screen");
        assert!(!at(55, &State::Working, Some(&State::Idle), false));
        assert!(
            !at(70, &waiting, Some(&State::Idle), false),
            "Working -> Waiting starts the 20s anew"
        );
        assert!(!at(75, &waiting, Some(&State::Idle), false));
        assert!(!at(89, &waiting, Some(&State::Idle), false));
        assert!(at(90, &waiting, Some(&State::Idle), false));
    }
}
