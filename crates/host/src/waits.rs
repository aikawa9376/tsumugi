//! The waits of the sessions that wait on the user, each numbered as it
//! began, so that an answer can name the wait it answers and one sent after
//! another answered it is refused.

use std::collections::{BTreeMap, btree_map::Entry};
use std::sync::Mutex;

use tsumugi_model::{Session, State, Wait};
use tsumugi_protocol::QuestionRead;

use crate::questions::Active;

/// The waits as the last listing found them.
#[derive(Debug)]
pub struct Waits {
    next: u64,
    /// By the session's id: the state it waits in and its wait's number.
    current: BTreeMap<String, (State, u64)>,
    questions: BTreeMap<String, QuestionWait>,
}

#[derive(Debug)]
struct QuestionWait {
    active: Active,
    shown: bool,
    taken: bool,
}

impl Default for Waits {
    fn default() -> Self {
        Self {
            next: 1,
            current: BTreeMap::new(),
            questions: BTreeMap::new(),
        }
    }
}

/// Whether a session in `session`'s state waits on the user: it asks
/// something, or its turn ended. One that rests runs nothing to answer.
fn waits(session: &Session) -> bool {
    session.rest.is_none() && matches!(session.state, State::Waiting(_) | State::Done)
}

impl Waits {
    /// Look at `sessions` as listed now, numbering each that began to wait
    /// since the last look, or stands in another state it waits in: the
    /// waits there are, by the session's id.
    pub fn look<'a>(
        &mut self,
        sessions: impl IntoIterator<Item = &'a Session>,
    ) -> BTreeMap<String, u64> {
        let mut after = BTreeMap::new();
        for session in sessions.into_iter().filter(|s| waits(s)) {
            let number = match self.current.get(&session.id) {
                Some((state, number)) if *state == session.state => *number,
                _ => {
                    self.next += 1;
                    self.next - 1
                }
            };
            after.insert(session.id.clone(), (session.state.clone(), number));
        }
        self.questions.retain(|id, _| {
            after
                .get(id)
                .is_some_and(|(state, _)| *state == State::Waiting(Wait::Input))
        });
        self.current = after;
        self.numbers()
    }

    pub fn numbers(&self) -> BTreeMap<String, u64> {
        self.current
            .iter()
            .map(|(id, (_, number))| (id.clone(), *number))
            .collect()
    }

    /// Whether a prompt typed for the wait `number` of `session` answers
    /// it: the session still stands in that wait, its turn ended.
    pub fn answers(&self, session: &str, number: u64) -> bool {
        self.current
            .get(session)
            .is_some_and(|(state, n)| *n == number && *state == State::Done)
    }

    /// The current question wait and the question it can answer.
    pub(crate) fn observe_question(
        &mut self,
        session: &str,
        active: Option<Active>,
    ) -> Option<QuestionRead> {
        let (state, number) = self.current.get_mut(session)?;
        if *state != State::Waiting(Wait::Input) {
            return None;
        }
        let Some(active) = active else {
            if let Some(question) = self.questions.get_mut(session) {
                question.shown = false;
            }
            return None;
        };
        let fresh = || QuestionWait {
            active: active.clone(),
            shown: true,
            taken: false,
        };
        let question = match self.questions.entry(session.to_owned()) {
            Entry::Vacant(entry) => entry.insert(fresh()),
            Entry::Occupied(entry) => {
                let question = entry.into_mut();
                if question.active != active {
                    *question = fresh();
                } else if question.taken {
                    // A poll can see the same dialog for a while after keys
                    // were sent. Keep its wait listed so a phone keeps watching
                    // for the next question, with this one still taken.
                    return None;
                } else if question.shown {
                    return Some(QuestionRead {
                        wait: *number,
                        questions: question.active.questions.clone(),
                        secrets: question.active.secrets(),
                    });
                }
                question.shown = true;
                *number = self.next;
                self.next += 1;
                question
            }
        };
        Some(QuestionRead {
            wait: *number,
            questions: question.active.questions.clone(),
            secrets: question.active.secrets(),
        })
    }

    /// Whether the question is still available for an answer.
    fn asks(&self, session: &str, number: u64) -> bool {
        self.current
            .get(session)
            .is_some_and(|(state, n)| *n == number && *state == State::Waiting(Wait::Input))
            && self
                .questions
                .get(session)
                .is_some_and(|q| q.shown && !q.taken)
    }

    /// The number of the wait `session` stands in.
    pub fn number(&self, session: &str) -> Option<u64> {
        self.current.get(session).map(|(_, number)| *number)
    }

    /// Whether a key pressed for the wait `number` of `session` answers it:
    /// the session still stands in that wait, asking for a permission.
    pub fn permits(&self, session: &str, number: u64) -> bool {
        self.current
            .get(session)
            .is_some_and(|(state, n)| *n == number && *state == State::Waiting(Wait::Permission))
    }

    /// Take the permission wait `number` of `session` to be answered: whether
    /// it was there to take.
    pub fn take_permission(&mut self, session: &str, number: u64) -> bool {
        let permits = self.permits(session, number);
        if permits {
            self.current.remove(session);
        }
        permits
    }

    /// Take the question wait `number` of `session` to be answered: whether
    /// it was there to take.
    pub(crate) fn take_question(&mut self, session: &str, number: u64, active: &Active) -> bool {
        if !self.asks(session, number) {
            return false;
        }
        self.questions.get_mut(session).is_some_and(|question| {
            if question.active != *active {
                return false;
            }
            question.taken = true;
            true
        })
    }

    /// Take the wait `number` of `session` to be answered, so no other
    /// prompt answers it: whether it was there to take.
    pub fn take(&mut self, session: &str, number: u64) -> bool {
        let answers = self.answers(session, number);
        if answers {
            self.current.remove(session);
        }
        answers
    }

    /// The wait of `session` was answered, by a prompt that named none.
    pub fn answered(&mut self, session: &str) {
        self.current.remove(session);
        self.questions.remove(session);
    }
}

static WAITS: Mutex<Option<Waits>> = Mutex::new(None);

/// Look at `sessions` as listed now; the waits there are.
pub fn look<'a>(sessions: impl IntoIterator<Item = &'a Session>) -> BTreeMap<String, u64> {
    WAITS
        .lock()
        .unwrap()
        .get_or_insert_with(Waits::default)
        .look(sessions)
}

/// Take the wait `number` of `session` to be answered now: whether it
/// stood to be.
pub fn take(session: &str, number: u64) -> bool {
    WAITS
        .lock()
        .unwrap()
        .as_mut()
        .is_some_and(|waits| waits.take(session, number))
}

/// Take the question wait `number` of `session` to be answered now: whether
/// it stood to be.
pub(crate) fn take_question(session: &str, number: u64, active: &Active) -> bool {
    WAITS
        .lock()
        .unwrap()
        .as_mut()
        .is_some_and(|waits| waits.take_question(session, number, active))
}

pub(crate) fn observe_question(session: &str, active: Option<Active>) -> Option<QuestionRead> {
    WAITS
        .lock()
        .unwrap()
        .as_mut()?
        .observe_question(session, active)
}

/// Observe an async read only in the wait that was current when it started.
pub(crate) fn observe_question_at(
    session: &str,
    wait: u64,
    active: Option<Active>,
) -> Option<Option<QuestionRead>> {
    let mut held = WAITS.lock().unwrap();
    let waits = held.as_mut()?;
    (waits.number(session) == Some(wait)).then(|| waits.observe_question(session, active))
}

/// The number of the wait `session` stands in, if any.
pub fn current(session: &str) -> Option<u64> {
    WAITS.lock().unwrap().as_ref()?.number(session)
}

/// Whether the permission wait `number` of `session` still stands.
pub fn permits(session: &str, number: u64) -> bool {
    WAITS
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|waits| waits.permits(session, number))
}

/// Take the permission wait `number` of `session` to be answered now: whether
/// it stood to be.
pub fn take_permission(session: &str, number: u64) -> bool {
    WAITS
        .lock()
        .unwrap()
        .as_mut()
        .is_some_and(|waits| waits.take_permission(session, number))
}

/// The wait of `session`, if any, was answered.
pub fn answered(session: &str) {
    if let Some(waits) = WAITS.lock().unwrap().as_mut() {
        waits.answered(session);
    }
}

pub(crate) fn numbers() -> BTreeMap<String, u64> {
    WAITS
        .lock()
        .unwrap()
        .as_ref()
        .map(Waits::numbers)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::testing::session;
    use tsumugi_model::{Rest, Wait};

    fn listed(states: &[(&str, State)]) -> Vec<Session> {
        states
            .iter()
            .map(|(id, state)| session(*id).state(state.clone()).build())
            .collect()
    }

    #[test]
    fn sessions_waiting_when_first_looked_at_are_numbered_too() {
        let mut waits = Waits::default();

        let numbers = waits.look(&listed(&[("a", State::Done), ("b", State::Working)]));

        assert_eq!(numbers.keys().collect::<Vec<_>>(), ["a"]);
    }

    #[test]
    fn a_session_keeps_its_wait_while_it_stands_in_it() {
        let mut waits = Waits::default();
        let first = waits.look(&listed(&[("a", State::Done)]))["a"];

        let again = waits.look(&listed(&[("a", State::Done)]))["a"];

        assert_eq!(first, again);
    }

    #[test]
    fn a_session_that_waits_again_after_working_has_a_new_wait() {
        let mut waits = Waits::default();
        let first = waits.look(&listed(&[("a", State::Done)]))["a"];
        assert!(waits.look(&listed(&[("a", State::Working)])).is_empty());

        let second = waits.look(&listed(&[("a", State::Done)]))["a"];

        assert_ne!(first, second);
    }

    #[test]
    fn a_session_that_comes_to_wait_on_something_else_has_a_new_wait() {
        let mut waits = Waits::default();
        let asked = waits.look(&listed(&[("a", State::Waiting(Wait::Input))]))["a"];

        let done = waits.look(&listed(&[("a", State::Done)]))["a"];

        assert_ne!(asked, done);
    }

    #[test]
    fn no_two_sessions_share_a_wait() {
        let mut waits = Waits::default();

        let numbers = waits.look(&listed(&[("a", State::Done), ("b", State::Done)]));

        assert_ne!(numbers["a"], numbers["b"]);
    }

    #[test]
    fn a_session_that_rests_does_not_wait() {
        let mut waits = Waits::default();
        let resting = session("a")
            .state(State::Done)
            .rest(Rest::Hibernated)
            .build();

        assert!(waits.look([&resting]).is_empty());
    }

    #[test]
    fn only_a_prompt_for_the_current_wait_of_a_turn_that_ended_answers_it() {
        let mut waits = Waits::default();
        let numbers = waits.look(&listed(&[
            ("done", State::Done),
            ("asking", State::Waiting(Wait::Permission)),
        ]));

        assert!(waits.answers("done", numbers["done"]));
        assert!(!waits.answers("done", numbers["done"] + 100));
        assert!(!waits.answers("asking", numbers["asking"]));
        assert!(!waits.answers("gone", numbers["done"]));
    }

    #[test]
    fn a_wait_is_answered_once_however_soon_a_second_prompt_follows() {
        let mut waits = Waits::default();
        let number = waits.look(&listed(&[("a", State::Done)]))["a"];

        assert!(waits.take("a", number));
        assert!(!waits.take("a", number));
    }

    #[test]
    fn a_wait_answered_by_a_prompt_that_named_none_answers_no_other() {
        let mut waits = Waits::default();
        let number = waits.look(&listed(&[("a", State::Done)]))["a"];

        waits.answered("a");

        assert!(!waits.take("a", number));
    }

    #[test]
    fn a_session_still_waiting_after_its_wait_was_answered_waits_anew() {
        let mut waits = Waits::default();
        let number = waits.look(&listed(&[("a", State::Done)]))["a"];
        waits.take("a", number);

        let again = waits.look(&listed(&[("a", State::Done)]))["a"];

        assert_ne!(again, number);
    }

    #[test]
    fn a_prompt_for_a_wait_answered_meanwhile_does_not_answer() {
        let mut waits = Waits::default();
        let number = waits.look(&listed(&[("a", State::Done)]))["a"];
        waits.look(&listed(&[("a", State::Working)]));

        assert!(!waits.answers("a", number));
    }

    #[test]
    fn only_a_key_for_the_current_wait_of_a_session_asking_for_a_permission_answers_it_and_once() {
        let mut waits = Waits::default();
        let numbers = waits.look(&listed(&[
            ("asking", State::Waiting(Wait::Input)),
            ("permission", State::Waiting(Wait::Permission)),
        ]));

        assert!(!waits.permits("asking", numbers["asking"]));
        assert!(!waits.permits("permission", numbers["permission"] + 100));
        assert_eq!(waits.number("permission"), Some(numbers["permission"]));
        assert!(waits.take_permission("permission", numbers["permission"]));
        assert!(!waits.take_permission("permission", numbers["permission"]));
        assert_eq!(waits.number("permission"), None);
    }

    #[test]
    fn only_a_choice_for_the_current_question_of_a_session_asking_one_answers_it() {
        let mut waits = Waits::default();
        let numbers = waits.look(&listed(&[
            ("asking", State::Waiting(Wait::Input)),
            ("permission", State::Waiting(Wait::Permission)),
            ("done", State::Done),
        ]));

        waits.observe_question("asking", Some(a_question("choice")));
        assert!(waits.asks("asking", numbers["asking"]));
        assert!(!waits.asks("asking", numbers["asking"] + 100));
        assert!(!waits.asks("permission", numbers["permission"]));
        assert!(!waits.asks("done", numbers["done"]));
    }

    #[test]
    fn a_question_answered_once_takes_no_second_answer() {
        let mut waits = Waits::default();
        let number = waits.look(&listed(&[("a", State::Waiting(Wait::Input))]))["a"];

        let active = a_question("choice");
        waits.observe_question("a", Some(active.clone()));
        assert!(waits.take_question("a", number, &active));
        assert!(!waits.take_question("a", number, &active));
    }

    fn a_question(id: &str) -> Active {
        Active {
            source: crate::questions::Source::ClaudeCall(id.into()),
            questions: vec![],
        }
    }

    #[test]
    fn a_changed_question_gets_its_own_wait_even_while_input_keeps_waiting() {
        let session = session("a").state(State::Waiting(Wait::Input)).build();
        let mut waits = Waits::default();
        waits.look(std::slice::from_ref(&session));
        let first = waits
            .observe_question("a", Some(a_question("first")))
            .unwrap()
            .wait;
        let next = waits
            .observe_question("a", Some(a_question("next")))
            .unwrap()
            .wait;
        assert_ne!(first, next);
        assert!(!waits.take_question("a", first, &a_question("first")));
        assert!(!waits.take_question("a", next, &a_question("first")));
        assert!(waits.take_question("a", next, &a_question("next")));
        assert_eq!(waits.look(std::slice::from_ref(&session))["a"], next);
        assert!(waits.observe_question("a", None).is_none());
        assert!(
            waits
                .observe_question("a", Some(a_question("next")))
                .is_none()
        );
        assert!(!waits.take_question("a", next, &a_question("next")));
    }

    #[test]
    fn a_question_is_dropped_once_the_session_stops_waiting_for_input() {
        let waiting = session("a").state(State::Waiting(Wait::Input)).build();
        let mut waits = Waits::default();
        let number = waits.look(std::slice::from_ref(&waiting))["a"];
        assert!(waits.observe_question("a", Some(a_question("q"))).is_some());
        let working = session("a").state(State::Working).build();
        waits.look(std::slice::from_ref(&working));
        assert!(waits.observe_question("a", Some(a_question("q"))).is_none());
        assert!(!waits.take_question("a", number, &a_question("q")));
    }
}
