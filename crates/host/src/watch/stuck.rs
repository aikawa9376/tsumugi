//! A session whose program reports it working while its screen has shown
//! the prompt for good: the report that its turn ended never came, and the
//! session would stay working, and its supervisor never be told, for ever.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use tsumugi_model::State;

/// How long the screen must read idle, read after read, under a report of
/// working before the report is taken as lost. A pause between two tools
/// shows the spinner again within a read or two, so this leaves no doubt.
const AFTER: Duration = Duration::from_secs(20);

/// When each session's screen began to read idle under a report of working,
/// by its id in the terminal host.
static SINCE: LazyLock<Mutex<HashMap<u128, Instant>>> = LazyLock::new(Default::default);

/// How long the screen of the session `id`, whose program reports
/// `reported` while its screen reads `seen`, has read idle (or with work
/// running behind it) under that report
/// as of `now`, noted in `since`, once that is `after` or more: the report
/// is then taken as lost.
fn lost(
    since: &mut HashMap<u128, Instant>,
    id: u128,
    reported: &State,
    seen: Option<&State>,
    now: Instant,
    after: Duration,
) -> Option<Duration> {
    // Work running behind the turn shows no spinner either.
    if *reported != State::Working || !matches!(seen, Some(State::Idle | State::Background)) {
        since.remove(&id);
        return None;
    }
    let idle = now.duration_since(*since.entry(id).or_insert(now));
    (idle >= after).then_some(idle)
}

/// [`lost`] for a session as it is read now.
pub(crate) fn working_report_lost(
    id: u128,
    reported: &State,
    seen: Option<&State>,
) -> Option<Duration> {
    let mut since = SINCE.lock().unwrap_or_else(|e| e.into_inner());
    lost(&mut since, id, reported, seen, Instant::now(), AFTER)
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

        assert!(lost(&mut since, 1, &State::Working, idle, start, AFTER).is_none());
        assert!(!lost(&mut since, 2, &State::Working, idle, start + AFTER, AFTER).is_some());
        assert!(lost(&mut since, 1, &State::Working, idle, start + AFTER, AFTER).is_some());
    }
}
