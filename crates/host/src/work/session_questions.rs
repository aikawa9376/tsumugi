//! Active choice questions kept for subscribers to the session-state stream.

use tokio::sync::watch;
use tsumugi_model::{Session, State, Wait};
use tsumugi_protocol::{Event, QUESTION_STATES, QuestionRead, SessionState, Version};

use super::{Host, Sent};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QuestionTarget {
    pub session: Session,
    pub wait: u64,
    revision: u64,
}

#[derive(Debug)]
pub(super) struct SessionQuestion {
    target: QuestionTarget,
    question: Option<QuestionRead>,
    pending: bool,
}

impl Host {
    pub(super) fn reads_session_questions(&self) -> bool {
        self.session_watchers
            .values()
            .any(|v| *v >= QUESTION_STATES)
    }

    pub(crate) fn question_reads(&self) -> watch::Receiver<u64> {
        self.question_reads.subscribe()
    }

    /// Keep one read per changed input, including a read that found no question.
    pub(super) fn refresh_session_questions(&mut self) {
        let revision = *self.question_reads.borrow() + 1;
        let tree = self.work.tree();
        let mut previous = std::mem::take(&mut self.session_questions);
        let mut queued = false;
        for session in tree.sessions().iter().filter(|session| {
            session.state == State::Waiting(Wait::Input)
                && session.rest.is_none()
                && crate::questions::supported(session.agent)
        }) {
            let Some(&wait) = tree.waits.get(&session.id) else {
                continue;
            };
            let entry = match previous.remove(&session.id) {
                Some(mut old)
                    if old.target.session == *session
                        && (old.target.wait == wait
                            || old.question.as_ref().is_some_and(|q| q.wait == wait)) =>
                {
                    // The listed waits can catch up to a newly numbered question.
                    if old.pending && old.target.wait != wait {
                        old.target.revision = revision;
                        queued = true;
                    }
                    old.target.wait = wait;
                    old
                }
                old => {
                    let from_conversation = || {
                        self.work
                            .details()
                            .sessions
                            .get(&session.id)?
                            .question
                            .as_ref()
                            .filter(|q| q.wait == wait)
                            .cloned()
                    };
                    let (question, pending) = match old {
                        None => {
                            let question = from_conversation();
                            let pending = question.is_none();
                            (question, pending)
                        }
                        Some(old) => {
                            let question = old.question.filter(|q| {
                                q.wait == wait
                                    && old.target.session.agent == session.agent
                                    && old.target.session.session_id == session.session_id
                            });
                            (question, true)
                        }
                    };
                    queued |= pending;
                    SessionQuestion {
                        target: QuestionTarget {
                            session: session.clone(),
                            wait,
                            revision,
                        },
                        question,
                        pending,
                    }
                }
            };
            self.session_questions.insert(session.id.clone(), entry);
        }
        if queued {
            self.question_reads.send_replace(revision);
        }
    }

    /// A hook can report a replacement while the session keeps its input state.
    pub(crate) fn refresh_session_question(&mut self, session: &str) {
        if let Some(entry) = self.session_questions.get_mut(session) {
            let revision = *self.question_reads.borrow() + 1;
            entry.target.revision = revision;
            entry.pending = true;
            self.question_reads.send_replace(revision);
        }
    }

    pub(crate) fn pending_session_questions(&self) -> Vec<QuestionTarget> {
        self.session_questions
            .values()
            .filter(|entry| entry.pending)
            .map(|entry| entry.target.clone())
            .collect()
    }

    pub(crate) fn needs_session_question(&self, target: &QuestionTarget) -> bool {
        self.session_questions
            .get(&target.session.id)
            .is_some_and(|entry| entry.pending && entry.target == *target)
    }

    pub(super) fn reuse_session_question(
        &mut self,
        session: &str,
        question: Option<&QuestionRead>,
    ) {
        if let Some(entry) = self.session_questions.get_mut(session)
            && question.is_none_or(|q| q.wait >= entry.target.wait)
        {
            entry.question = question.cloned();
            entry.pending = false;
        }
    }

    /// Apply the read only while the session still asks for it. A conversation
    /// watch may have supplied the result in the meantime.
    pub(crate) fn record_session_question(
        &mut self,
        target: &QuestionTarget,
        observe: impl FnOnce() -> Option<Option<QuestionRead>>,
    ) -> Vec<Sent> {
        if !self.needs_session_question(target) {
            return Vec::new();
        }
        let Some(question) = observe() else {
            return Vec::new();
        };
        let before = self.session_states(QUESTION_STATES);
        self.reuse_session_question(&target.session.id, question.as_ref());
        self.session_state_updates(before)
    }

    pub(super) fn session_states(&self, version: Version) -> Option<Vec<SessionState>> {
        let mut states = self.work.session_states()?;
        if version >= QUESTION_STATES {
            for state in &mut states {
                if let Some(entry) = self.session_questions.get(&state.id)
                    && let Some(question) = &entry.question
                {
                    state.question = Some(question.clone());
                    state.question_agent = Some(entry.target.session.agent);
                }
            }
        }
        Some(states)
    }

    pub(super) fn session_state_updates(&self, before: Option<Vec<SessionState>>) -> Vec<Sent> {
        let after = self.session_states(QUESTION_STATES);
        if before == after {
            return Vec::new();
        }
        let legacy = if self.session_watchers.values().any(|v| *v < QUESTION_STATES) {
            let mut before = before;
            for state in before.iter_mut().flatten() {
                state.question = None;
                state.question_agent = None;
            }
            let after = self.work.session_states();
            (before != after).then_some(Event::SessionStates { sessions: after })
        } else {
            None
        };
        let current = Event::SessionStates { sessions: after };
        self.session_watchers
            .iter()
            .filter_map(|(&id, &version)| {
                let event = if version >= QUESTION_STATES {
                    &current
                } else {
                    legacy.as_ref()?
                };
                Some((id, event.clone()))
            })
            .collect()
    }
}
