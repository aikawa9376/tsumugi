//! The approvals that connector proxies wait on. A proxy asks the work host
//! through its session's credential and keeps the request open; the host
//! holds the question here, shows the session as waiting on it whatever its
//! agent is, and hands the user's answer to the waiting request. Nothing is
//! typed into the agent's terminal.
//!
//! A question lives as long as its guard: the request ending for any reason,
//! the proxy disconnecting among them, withdraws it.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::oneshot;
use tsumugi_model::{State, Wait};
use tsumugi_protocol::ChoiceQuestion;

use crate::questions::{Active, Source};

struct Held {
    id: String,
    question: ChoiceQuestion,
    answer: oneshot::Sender<u8>,
}

/// The questions each session waits on, by the session's id, oldest first.
static HELD: Mutex<BTreeMap<String, Vec<Held>>> = Mutex::new(BTreeMap::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

fn held() -> std::sync::MutexGuard<'static, BTreeMap<String, Vec<Held>>> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// A question held for its session until it is dropped.
pub(crate) struct Guard {
    session: String,
    id: String,
    changed: Box<dyn Fn() + Send + Sync>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let mut held = held();
        if let Some(questions) = held.get_mut(&self.session) {
            questions.retain(|question| question.id != self.id);
            if questions.is_empty() {
                held.remove(&self.session);
            }
        }
        drop(held);
        (self.changed)();
    }
}

/// Hold `question` for `session`: the receiver gets the number of the option
/// the user picks, counted from 1. `changed` is called when the question
/// appears and again when it is gone, so the sessions can be listed anew.
pub(crate) fn hold(
    session: &str,
    question: ChoiceQuestion,
    changed: impl Fn() + Send + Sync + 'static,
) -> (Guard, oneshot::Receiver<u8>) {
    let id = format!("connector-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let (answer, receiver) = oneshot::channel();
    held().entry(session.to_owned()).or_default().push(Held {
        id: id.clone(),
        question,
        answer,
    });
    changed();
    (
        Guard {
            session: session.to_owned(),
            id,
            changed: Box::new(changed),
        },
        receiver,
    )
}

/// Whether `session` waits on a proxy's question.
pub(crate) fn holds(session: &str) -> bool {
    held().contains_key(session)
}

/// How a session that stands as `state` stands while its proxy waits on a
/// question: waiting for an answer, unless something else already makes it
/// wait on the user or it ended.
pub(crate) fn standing(state: State, session: &str) -> State {
    match state {
        State::Working | State::Background | State::Awaiting | State::Idle | State::Done
            if holds(session) =>
        {
            State::Waiting(Wait::Input)
        }
        other => other,
    }
}

/// The question `session` is asked now: the oldest of those held.
pub(crate) fn active(session: &str) -> Option<Active> {
    let held = held();
    let first = held.get(session)?.first()?;
    Some(Active {
        source: Source::ConnectorProxy(first.id.clone()),
        questions: vec![first.question.clone()],
    })
}

/// Hand the user's pick to the proxy waiting on the question `id` of
/// `session`.
pub(crate) fn answer(session: &str, id: &str, picked: u8) -> Result<(), String> {
    let mut held = held();
    let questions = held
        .get_mut(session)
        .ok_or("the proxy no longer waits for an answer")?;
    let at = questions
        .iter()
        .position(|question| question.id == id)
        .ok_or("the proxy no longer waits for an answer")?;
    let question = questions.remove(at);
    if questions.is_empty() {
        held.remove(session);
    }
    // A proxy that went away between the check and the send has withdrawn it.
    question
        .answer
        .send(picked)
        .map_err(|_| "the proxy no longer waits for an answer".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    use tsumugi_protocol::ChoiceOption;

    fn question(text: &str) -> ChoiceQuestion {
        ChoiceQuestion {
            header: "Google Drive".into(),
            text: text.into(),
            options: ["Allow once", "Don't allow"]
                .into_iter()
                .map(|label| ChoiceOption {
                    label: label.into(),
                    about: String::new(),
                })
                .collect(),
            multiple: false,
            allows_own: false,
        }
    }

    #[test]
    fn a_session_waits_on_the_question_its_proxy_holds_until_the_guard_is_dropped() {
        let changes = Arc::new(AtomicUsize::new(0));
        let counted = changes.clone();
        let (guard, _receiver) = hold("approval-a", question("Trash it?"), move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        assert!(holds("approval-a"));
        let active = active("approval-a").unwrap();
        assert!(matches!(active.source, Source::ConnectorProxy(_)));
        assert_eq!(active.questions, [question("Trash it?")]);
        assert_eq!(changes.load(Ordering::SeqCst), 1);
        drop(guard);
        assert!(!holds("approval-a"));
        assert!(super::active("approval-a").is_none());
        // Listed anew when it appeared and when it went.
        assert_eq!(changes.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn the_answer_reaches_the_waiting_request_once_and_the_question_is_gone() {
        let (guard, mut receiver) = hold("approval-b", question("Trash it?"), || {});
        let Some(Active {
            source: Source::ConnectorProxy(id),
            ..
        }) = active("approval-b")
        else {
            panic!("no question");
        };
        answer("approval-b", &id, 2).unwrap();
        assert_eq!(receiver.try_recv().unwrap(), 2);
        assert!(!holds("approval-b"));
        assert!(answer("approval-b", &id, 1).is_err());
        drop(guard);
    }

    #[test]
    fn a_question_the_proxy_withdrew_cannot_be_answered() {
        let (guard, receiver) = hold("approval-c", question("Trash it?"), || {});
        let Some(Active {
            source: Source::ConnectorProxy(id),
            ..
        }) = active("approval-c")
        else {
            panic!("no question");
        };
        drop(receiver);
        assert!(answer("approval-c", &id, 1).is_err());
        drop(guard);
        assert!(answer("approval-c", &id, 1).is_err());
    }

    #[test]
    fn a_session_whose_proxy_waits_stands_as_waiting_for_an_answer_whatever_its_agent_reports() {
        let (guard, _receiver) = hold("approval-e", question("Trash it?"), || {});
        for state in [State::Working, State::Background, State::Done, State::Idle] {
            assert_eq!(standing(state, "approval-e"), State::Waiting(Wait::Input));
        }
        // What already waits on the user, or ended in failure, stands.
        assert_eq!(
            standing(State::Waiting(Wait::Permission), "approval-e"),
            State::Waiting(Wait::Permission)
        );
        assert_eq!(standing(State::Failed, "approval-e"), State::Failed);
        assert_eq!(standing(State::Working, "approval-other"), State::Working);
        drop(guard);
        assert_eq!(standing(State::Working, "approval-e"), State::Working);
    }

    #[test]
    fn several_calls_of_one_session_are_asked_one_after_another_oldest_first() {
        let (first, _a) = hold("approval-d", question("first"), || {});
        let (second, _b) = hold("approval-d", question("second"), || {});
        assert_eq!(active("approval-d").unwrap().questions[0].text, "first");
        drop(first);
        assert_eq!(active("approval-d").unwrap().questions[0].text, "second");
        drop(second);
        assert!(!holds("approval-d"));
    }
}
