//! The sessions waiting in Tsumugi's `wait` for a message, by their id in
//! the terminal host. The work host serves that call, so it knows a session
//! waits there when neither its program's report nor its screen can tell:
//! to both, a call held open reads as work, and one the agent moved behind
//! its turn as work in the background.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use tsumugi_model::State;

/// How many calls of `wait` each session holds open.
static WAITING: LazyLock<Mutex<HashMap<u128, usize>>> = LazyLock::new(Default::default);

/// A call of `wait` held open, counted for its session until it is dropped.
pub(crate) struct Held(Option<u128>);

/// Note that the session `terminal` waits in `wait` until what is returned
/// is dropped; nothing for a session the terminal host does not run.
pub(crate) fn hold(terminal: Option<u128>) -> Held {
    if let Some(id) = terminal {
        *WAITING.lock().expect("unpoisoned").entry(id).or_default() += 1;
    }
    Held(terminal)
}

impl Drop for Held {
    fn drop(&mut self) {
        let Some(id) = self.0 else { return };
        let mut waiting = WAITING.lock().expect("unpoisoned");
        if let Some(count) = waiting.get_mut(&id) {
            *count -= 1;
            if *count == 0 {
                waiting.remove(&id);
            }
        }
    }
}

/// Whether the session `terminal` waits in `wait` now.
pub(crate) fn waits(terminal: u128) -> bool {
    WAITING.lock().expect("unpoisoned").contains_key(&terminal)
}

/// How a session that stands as `state` stands while it does or does not
/// wait in `wait`: what reads as work, in its turn or behind it, is only
/// that wait.
pub(crate) fn standing(state: State, waits: bool) -> State {
    match state {
        State::Working | State::Background if waits => State::Awaiting,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_waiting_for_a_message_does_not_stand_as_working() {
        let held = hold(Some(7));
        for state in [State::Working, State::Background] {
            assert_eq!(standing(state, waits(7)), State::Awaiting);
        }
        assert_eq!(
            standing(State::Waiting(tsumugi_model::Wait::Input), waits(7)),
            State::Waiting(tsumugi_model::Wait::Input),
            "a question to the user still stands"
        );
        drop(held);
        assert_eq!(standing(State::Working, waits(7)), State::Working);
    }
}
