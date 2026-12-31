use super::*;
use tsumugi_model::Wait;

#[test]
fn auto_nudge_requires_continuous_idle_and_actionable_work_without_competing_wakes() {
    let ready = Guards::default();
    for state in [
        State::Starting,
        State::Working,
        State::Background,
        State::Awaiting,
        State::Waiting(Wait::Permission),
        State::Failed,
    ] {
        assert!(!ready.allows(&state, [Status::Pending]));
    }
    for guards in [
        Guards {
            asleep: true,
            ..ready
        },
        Guards {
            reply: true,
            ..ready
        },
        Guards {
            running: true,
            ..ready
        },
        Guards {
            queued: true,
            ..ready
        },
        Guards {
            scheduled: true,
            ..ready
        },
    ] {
        assert!(!guards.allows(&State::Idle, [Status::InProgress]));
    }
    assert!(!ready.allows(&State::Idle, []));
    assert!(!ready.allows(&State::Idle, [Status::Blocked, Status::Completed]));
    for status in [Status::Pending, Status::InProgress] {
        assert!(ready.allows(&State::Idle, [status]));
        assert!(ready.allows(&State::Done, [status]));
    }
}

#[test]
fn auto_nudge_resets_after_input_timeline_change_or_worker_start() {
    for next in ["2:1:1", "1:2:1", "1:1:2"] {
        let mut state = Counter {
            count: 2,
            since: Some(0),
            stamp: "1:1:1".into(),
        };
        assert_eq!(state.observe(next.into(), true, 60000, 1, 2), Action::Wait);
        assert_eq!((state.count, state.since), (0, Some(60000)));
        state.observe(next.into(), false, 90000, 1, 2);
        assert_eq!(state.since, None);
    }
}
