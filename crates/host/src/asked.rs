//! The questions with options that sessions of Claude Code ask the user, as
//! the hook before the tool told the work host of them. Claude Code does not
//! always write a call that waits on the user into its conversation, so the
//! conversation the work host reads is completed with the call it was told of.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;
use tsumugi_model::conversation::Message;
use tsumugi_model::{Session, State, Wait};

/// How long a question may be told of before its session shows as waiting
/// on it: the hook runs ahead of the report that the session waits.
const GRACE: Duration = Duration::from_secs(5);

#[derive(Debug)]
struct Question {
    call: String,
    input: Value,
    told: Instant,
}

impl Question {
    fn over(&self, session: &Session, now: Instant) -> bool {
        session.rest.is_some()
            || (session.state != State::Waiting(Wait::Input)
                && now.duration_since(self.told) > GRACE)
    }
}

/// The question each session was last told of, by the session's id.
#[derive(Debug, Default)]
pub struct Asked {
    by_session: BTreeMap<String, Question>,
}

impl Asked {
    /// `session` asks the question `input` in the call `call`, as of `now`.
    pub fn ask(&mut self, session: &str, call: &str, input: Value, now: Instant) {
        self.by_session.insert(
            session.to_string(),
            Question {
                call: call.to_string(),
                input,
                told: now,
            },
        );
    }

    /// The call `call` of `session` returned; another call told of since is
    /// left.
    pub fn answered(&mut self, session: &str, call: &str) {
        if self.by_session.get(session).is_some_and(|q| q.call == call) {
            self.by_session.remove(session);
        }
    }

    /// `session` goes on without the question, as a prompt typed to it does.
    pub fn forget(&mut self, session: &str) {
        self.by_session.remove(session);
    }

    /// Add the call `session` asks to `messages`, the conversation as it is
    /// written, when it waits on the question and the conversation lacks the
    /// call. A question the conversation holds, or that its session stopped
    /// waiting on, is let go.
    pub fn complete(
        &mut self,
        session: &Session,
        messages: &mut Vec<Message>,
        now: Instant,
        at_ms: u64,
    ) {
        let Some(question) = self.by_session.get(&session.id) else {
            return;
        };
        let held = messages
            .iter()
            .filter_map(|m| m.tool.as_ref())
            .any(|t| t.id == question.call);
        if held || question.over(session, now) {
            self.by_session.remove(&session.id);
            return;
        }
        if session.state == State::Waiting(Wait::Input) {
            messages.push(tsumugi_agents::links::call_message(
                &question.call,
                tsumugi_agents::claude::ASKING_TOOL,
                &question.input,
                Some(at_ms),
            ));
        }
    }
}

static ASKED: Mutex<Option<Asked>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Asked) -> T) -> T {
    f(ASKED.lock().unwrap().get_or_insert_with(Asked::default))
}

/// `session` was told of the question `input` of the call `call`.
pub fn ask(session: &str, call: &str, input: Value) {
    with(|asked| asked.ask(session, call, input, Instant::now()));
}

/// The call `call` of `session` returned.
pub fn answered(session: &str, call: &str) {
    with(|asked| asked.answered(session, call));
}

/// The call and the input of the question `session` was last told of, while
/// it stands unanswered.
pub fn pending(session: &str) -> Option<(String, Value)> {
    with(|asked| {
        asked
            .by_session
            .get(session)
            .map(|question| (question.call.clone(), question.input.clone()))
    })
}

/// A hook question the transcript may need even when its file did not change.
pub(crate) fn for_transcript(session: &Session) -> Option<(String, Value)> {
    with(|asked| {
        let question = asked.by_session.get(&session.id)?;
        if question.over(session, Instant::now()) {
            asked.forget(&session.id);
            return None;
        }
        (session.state == State::Waiting(Wait::Input))
            .then(|| (question.call.clone(), question.input.clone()))
    })
}

/// `session` goes on without the question it asked.
pub fn forget(session: &str) {
    with(|asked| asked.forget(session));
}

/// Add the question `session` asks to `messages` when its conversation
/// lacks it.
pub fn complete(session: &Session, messages: &mut Vec<Message>) {
    let at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    with(|asked| asked.complete(session, messages, Instant::now(), at_ms));
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tsumugi_model::Rest;
    use tsumugi_model::conversation::Role;
    use tsumugi_model::testing::session;

    use super::*;

    fn input() -> Value {
        json!({"questions": [{"question": "Which?", "header": "Pick",
            "options": [{"label": "A", "description": "a"}, {"label": "B", "description": "b"}],
            "multiSelect": false}]})
    }

    fn waiting() -> Session {
        session("s1").state(State::Waiting(Wait::Input)).build()
    }

    fn written(call: &str) -> Message {
        tsumugi_agents::links::call_message(call, "AskUserQuestion", &input(), None)
    }

    #[test]
    fn the_question_a_session_was_told_of_is_read_until_it_is_answered() {
        ask("pending-s", "toolu_p", input());
        assert_eq!(pending("pending-s"), Some(("toolu_p".into(), input())));

        answered("pending-s", "toolu_p");

        assert_eq!(pending("pending-s"), None);
    }

    #[test]
    fn a_question_the_conversation_lacks_is_added_as_its_last_message_while_it_waits() {
        let mut asked = Asked::default();
        let now = Instant::now();
        asked.ask("s1", "toolu_q", input(), now);
        let mut messages = vec![Message {
            role: Role::User,
            text: "hi".into(),
            at_ms: None,
            thinking: false,
            incoming: None,
            turn_error: false,
            narration: false,
            tool: None,
        }];
        asked.complete(&waiting(), &mut messages, now, 7);
        assert_eq!(messages.len(), 2);
        let tool = messages[1].tool.as_ref().unwrap();
        assert_eq!(
            (tool.id.as_str(), tool.name.as_str()),
            ("toolu_q", "AskUserQuestion")
        );
        assert!(tool.asks_still());
        assert_eq!(tool.questions().unwrap()[0].options.len(), 2);
        assert_eq!(messages[1].at_ms, Some(7));
    }

    #[test]
    fn a_question_the_conversation_holds_is_not_added_again_and_is_let_go() {
        let mut asked = Asked::default();
        let now = Instant::now();
        asked.ask("s1", "toolu_q", input(), now);
        let mut messages = vec![written("toolu_q")];
        asked.complete(&waiting(), &mut messages, now, 0);
        assert_eq!(messages.len(), 1);
        let mut later = Vec::new();
        asked.complete(&waiting(), &mut later, now, 0);
        assert!(later.is_empty());
    }

    #[test]
    fn a_question_answered_or_forgotten_is_not_added() {
        let now = Instant::now();
        let mut asked = Asked::default();
        asked.ask("s1", "toolu_q", input(), now);
        asked.answered("s1", "toolu_other");
        let mut messages = Vec::new();
        asked.complete(&waiting(), &mut messages, now, 0);
        assert_eq!(messages.len(), 1);
        asked.answered("s1", "toolu_q");
        let mut messages = Vec::new();
        asked.complete(&waiting(), &mut messages, now, 0);
        assert!(messages.is_empty());
        asked.ask("s1", "toolu_q", input(), now);
        asked.forget("s1");
        asked.complete(&waiting(), &mut messages, now, 0);
        assert!(messages.is_empty());
    }

    #[test]
    fn a_later_question_replaces_the_one_before() {
        let now = Instant::now();
        let mut asked = Asked::default();
        asked.ask("s1", "toolu_1", input(), now);
        asked.ask("s1", "toolu_2", input(), now);
        let mut messages = Vec::new();
        asked.complete(&waiting(), &mut messages, now, 0);
        assert_eq!(messages[0].tool.as_ref().unwrap().id, "toolu_2");
    }

    #[test]
    fn a_hook_question_updates_the_transcript_as_waiting_starts_and_ends() {
        let id = "waiting-transcript";
        let session = session(id).state(State::Waiting(Wait::Input)).build();
        let working = Session {
            state: State::Working,
            ..session.clone()
        };
        ask(id, "toolu_transcript", input());
        assert_eq!(for_transcript(&working), None);
        assert_eq!(
            for_transcript(&session),
            Some(("toolu_transcript".into(), input()))
        );
        answered(id, "toolu_transcript");
        assert_eq!(for_transcript(&session), None);
    }

    #[test]
    fn a_session_that_does_not_wait_on_the_question_gets_none_and_loses_it_after_a_while() {
        let now = Instant::now();
        let mut asked = Asked::default();
        asked.ask("s1", "toolu_q", input(), now);
        let working = session("s1").state(State::Working).build();
        let mut messages = Vec::new();
        // Told ahead of the report that the session waits.
        asked.complete(&working, &mut messages, now, 0);
        assert!(messages.is_empty());
        asked.complete(&waiting(), &mut messages, now, 0);
        assert_eq!(messages.len(), 1);
        // Never waited on, or no longer: the question is let go.
        asked.complete(&working, &mut Vec::new(), now + GRACE * 2, 0);
        let mut messages = Vec::new();
        asked.complete(&waiting(), &mut messages, now + GRACE * 2, 0);
        assert!(messages.is_empty());
    }

    #[test]
    fn a_session_at_rest_and_another_session_get_none() {
        let now = Instant::now();
        let mut asked = Asked::default();
        asked.ask("s1", "toolu_q", input(), now);
        let other = session("s2").state(State::Waiting(Wait::Input)).build();
        let mut messages = Vec::new();
        asked.complete(&other, &mut messages, now, 0);
        assert!(messages.is_empty());
        let exited = session("s1")
            .state(State::Waiting(Wait::Input))
            .rest(Rest::Exited)
            .build();
        asked.complete(&exited, &mut messages, now, 0);
        assert!(messages.is_empty());
        asked.complete(&waiting(), &mut messages, now, 0);
        assert!(messages.is_empty(), "let go with the session at rest");
    }
}
