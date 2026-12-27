//! Which sessions whose turn ended wait for the user's reply, the others
//! having only reported: judged here, on the work host, from the end of
//! each conversation, so that every window and phone shows the same.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::delegation::app::{root, with_store};
use sha2::{Digest, Sha256};
use tsumugi_agents::ConversationReader;
use tsumugi_model::conversation::reply::awaits_reply;
use tsumugi_model::conversation::{Message, Role};
use tsumugi_model::{Session, State};

/// How long after a turn ended its conversation is read again. An agent
/// reports the end of a turn before it writes down the last of it.
const SETTLE: Duration = Duration::from_secs(30);

/// What the last look found of each session whose turn ended, by its id.
#[derive(Debug, Default)]
pub struct Replies {
    ended: BTreeMap<String, Ended>,
    turns: BTreeMap<String, (String, String)>,
}

#[derive(Debug)]
struct Ended {
    conversation: String,
    last_input_ms: Option<u64>,
    since: Instant,
    awaits: bool,
}

/// Whether a session's turn ended and nothing else rests on it: a session
/// that rests runs nothing to answer.
fn ended(session: &Session) -> bool {
    session.rest.is_none() && session.state == State::Done
}

impl Replies {
    /// Whether the last look found the turn of the session `id` ended waiting
    /// for a reply.
    pub fn awaits(&self, id: &str) -> bool {
        self.ended.get(id).is_some_and(|e| e.awaits)
    }

    fn previous(&self, session: &Session) -> Option<&Ended> {
        self.ended.get(&session.id).filter(|e| {
            e.conversation == session.session_id && e.last_input_ms == session.last_input_ms
        })
    }

    /// The sessions among `sessions` whose conversation is to be read, as
    /// their turn ended lately or was not judged yet.
    pub fn to_read<'a>(
        &self,
        sessions: impl IntoIterator<Item = &'a Session>,
        now: Instant,
    ) -> Vec<&'a Session> {
        sessions
            .into_iter()
            .filter(|s| ended(s))
            .filter(|s| {
                self.previous(s)
                    .is_none_or(|e| now.duration_since(e.since) < SETTLE)
            })
            .collect()
    }

    /// Look at `sessions` as listed now, with what reading the conversation
    /// of each `read` said: the sessions whose turn ended waiting for a
    /// reply. A session not read keeps what was found of it.
    pub fn look<'a>(
        &mut self,
        sessions: impl IntoIterator<Item = &'a Session>,
        read: &BTreeMap<String, bool>,
        now: Instant,
    ) -> BTreeSet<String> {
        let mut after = BTreeMap::new();
        for session in sessions.into_iter().filter(|s| ended(s)) {
            let before = self.previous(session);
            let awaits = read
                .get(&session.id)
                .copied()
                .or(before.map(|e| e.awaits))
                .unwrap_or(false);
            after.insert(
                session.id.clone(),
                Ended {
                    conversation: session.session_id.clone(),
                    last_input_ms: session.last_input_ms,
                    since: before.map_or(now, |e| e.since),
                    awaits,
                },
            );
        }
        self.ended = after;
        self.ended
            .iter()
            .filter(|(_, e)| e.awaits)
            .map(|(id, _)| id.clone())
            .collect()
    }
}

/// A conversation's reader, with the conversation it reads: the session may
/// go on in another.
type Held = (String, Box<dyn ConversationReader>);

/// The reader of each conversation read, by its session's id.
static READERS: LazyLock<Mutex<HashMap<String, Held>>> = LazyLock::new(Default::default);

// Keep a listing read before dismissal from publishing its old waits afterwards.
pub(crate) static PUBLISH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

static REPLIES: Mutex<Option<Replies>> = Mutex::new(None);

/// The sessions among `sessions` whose turn ended waiting for the user's
/// reply, judged by the end of their conversations.
pub async fn look(sessions: &[Session]) -> BTreeSet<String> {
    let to_read: Vec<Session> = REPLIES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Replies::default)
        .to_read(sessions, Instant::now())
        .into_iter()
        .cloned()
        .collect();
    let mut read = BTreeMap::new();
    let mut turns = BTreeMap::new();
    for session in &to_read {
        if let Some((awaits, key)) = judge(session).await {
            if awaits {
                turns.insert(session.id.clone(), (session.session_id.clone(), key));
            }
            read.insert(session.id.clone(), awaits);
        }
    }
    let kept: Vec<&str> = to_read.iter().map(|s| s.id.as_str()).collect();
    READERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|id, _| kept.contains(&id.as_str()));
    let mut state = REPLIES.lock().unwrap_or_else(|e| e.into_inner());
    let replies = state.get_or_insert_with(Replies::default);
    let waiting = replies.look(sessions, &read, Instant::now());
    replies.turns.retain(|id, _| waiting.contains(id));
    replies.turns.extend(turns);
    waiting
}

pub(crate) async fn dismiss(watched: &crate::watch::Watched, id: &str) -> Result<(), String> {
    let _publish = PUBLISH.lock().await;
    let refused = "The session is not waiting for your reply.";
    let expected = REPLIES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|r| r.turns.get(id))
        .cloned()
        .ok_or(refused)?;
    let (sessions, _) =
        crate::watch::read_sessions(&crate::daemon::daemon(), &Default::default()).await?;
    let session = sessions
        .iter()
        .find(|s| s.id == id && ended(s))
        .ok_or(refused)?;
    if session.session_id != expected.0
        || read(session, verdict).await != Some((true, expected.1.clone()))
    {
        return Err(refused.into());
    }
    let saved = id.to_owned();
    with_store(&root(), move |store| {
        store.dismiss_reply_wait(&saved, &expected.0, &expected.1)
    })
    .await
    .map_err(|e| e.to_string())?;
    if let Some(replies) = REPLIES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        replies.turns.remove(id);
        if let Some(turn) = replies.ended.get_mut(id) {
            turn.awaits = false;
        }
    }
    watched.record([tsumugi_protocol::TreeChange::Waits {
        waits: crate::waits::numbers(),
        replies: Some(awaiting()),
    }]);
    Ok(())
}

/// The sessions whose turn ended waiting for the user's reply, as the last
/// look found.
pub fn awaiting() -> BTreeSet<String> {
    REPLIES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|replies| {
            replies
                .ended
                .iter()
                .filter(|(_, e)| e.awaits)
                .map(|(id, _)| id.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// Whether the turn of the session of `id`, a tree session's id, ended
/// waiting for the user's reply, as the last look found.
pub fn awaits(id: &str) -> bool {
    REPLIES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|replies| replies.awaits(id))
}

/// Feedback must not answer a question the agent left at the end of its turn,
/// even if the session listing has not read that turn yet.
pub(crate) async fn holds_for_feedback(session: &Session) -> bool {
    ended(session) && (awaits(&session.id) || judge(session).await.is_some_and(|(waits, _)| waits))
}

/// The most of a reply a widget is sent.
const MOST_SAID: usize = 32 * 1024;

/// The latest thing the agent of `session` said; none where its
/// conversation cannot be read.
pub(crate) async fn latest_reply(session: &Session) -> Option<String> {
    read(session, |reader| last_said(&reader.messages())).await?
}

pub(crate) fn last_message(messages: &[Message]) -> Option<&Message> {
    messages.iter().rev().find(|m| {
        m.role == Role::Assistant
            && !m.thinking
            && m.tool.is_none()
            && !m.turn_error
            && !m.text.trim().is_empty()
    })
}

fn last_said(messages: &[Message]) -> Option<String> {
    let text = last_message(messages)?.text.trim();
    let mut end = text.len().min(MOST_SAID);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Some(text[..end].to_owned())
}

/// Whether the conversation of `session` ends waiting for a reply; none
/// where it cannot be read, which its agent may write down nowhere.
async fn judge(session: &Session) -> Option<(bool, String)> {
    let (waits, key) = read(session, verdict).await?;
    Some((waits && still_waits(&root(), session, &key).await, key))
}

async fn still_waits(path: &std::path::Path, session: &Session, key: &str) -> bool {
    let id = session.id.clone();
    let conversation = session.session_id.clone();
    match with_store(path, move |store| {
        store.dismissed_reply_wait(&id, &conversation)
    })
    .await
    {
        Ok(saved) => saved.as_deref() != Some(key),
        Err(error) => {
            tracing::warn!(%error, "cannot read dismissed reply wait");
            true
        }
    }
}

/// What `of` takes from the conversation of `session`, brought up to date.
async fn read<T: Send + 'static>(
    session: &Session,
    of: impl FnOnce(&dyn ConversationReader) -> T + Send + 'static,
) -> Option<T> {
    if session.session_id.is_empty() {
        return None;
    }
    let held = READERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&session.id)
        .filter(|(conversation, _)| *conversation == session.session_id);
    let reader = match held {
        Some((_, reader)) => reader,
        None => {
            let context = crate::programs::of_session(session).await.ok()?;
            tsumugi_agents::adapter(session.agent).transcript(
                &context,
                &crate::paths::home(),
                session,
            )?
        }
    };
    let (reader, taken, model) = crate::environment::spawn_blocking(move || {
        let mut reader = reader;
        reader.read();
        let taken = of(reader.as_ref());
        let model = reader.stats().model;
        (reader, taken, model)
    })
    .await
    .ok()?;
    crate::watch::models::note(&session.id, model.as_deref());
    READERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(session.id.clone(), (session.session_id.clone(), reader));
    Some(taken)
}

/// Whether the latest turn `reader` read waits for the user's reply. One
/// begun without words of the user's does not keep the wait of the one before.
fn verdict(reader: &dyn ConversationReader) -> (bool, String) {
    let messages = reader.messages();
    let start = reader.turn_start().min(messages.len());
    (awaits_reply(&messages[start..]), turn_key(&messages, start))
}

// The final words can still change while the agent flushes its transcript.
fn turn_key(messages: &[Message], start: usize) -> String {
    let Some(first) = messages.get(start) else {
        return String::new();
    };
    let said = crate::mcp_servers::hex(&Sha256::digest(first.text.as_bytes()));
    // An agent may rewrite a compacted transcript, which moves what it keeps.
    match first.at_ms {
        Some(at) => format!("{at}:{said}"),
        None => format!("{start}:{said}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::Wait;
    use tsumugi_model::testing::session;

    #[tokio::test]
    async fn a_dismissed_reply_releases_feedback_during_settle_and_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let sessions = listed(&[("a", State::Done)]);
        let session = &sessions[0];
        let conversation = session.session_id.clone();
        with_store(root, move |store| {
            store.dismiss_reply_wait("a", &conversation, "first")
        })
        .await
        .unwrap();
        let now = Instant::now();
        for mut replies in [Replies::default(), Replies::default()] {
            for at in [now, now + SETTLE / 2] {
                let holds = still_waits(root, session, "first").await;
                assert!(!holds);
                assert!(
                    replies
                        .look(&sessions, &read(&[("a", holds)]), at)
                        .is_empty()
                );
            }
            assert!(still_waits(root, session, "next").await);
        }
    }

    fn listed(states: &[(&str, State)]) -> Vec<Session> {
        states
            .iter()
            .map(|(id, state)| session(*id).state(state.clone()).build())
            .collect()
    }

    fn read(verdicts: &[(&str, bool)]) -> BTreeMap<String, bool> {
        verdicts
            .iter()
            .map(|(id, v)| (id.to_string(), *v))
            .collect()
    }

    fn ids(replies: &BTreeSet<String>) -> Vec<&str> {
        replies.iter().map(String::as_str).collect()
    }

    #[test]
    fn only_a_turn_that_ended_waiting_for_a_reply_is_one_that_waits() {
        let mut replies = Replies::default();
        let sessions = listed(&[("a", State::Done), ("b", State::Done)]);

        let waits = replies.look(
            &sessions,
            &read(&[("a", true), ("b", false)]),
            Instant::now(),
        );

        assert_eq!(ids(&waits), ["a"]);
    }

    #[test]
    fn a_session_not_working_down_to_a_turn_that_ended_waits_for_no_reply() {
        let mut replies = Replies::default();
        let sessions = listed(&[
            ("working", State::Working),
            ("asking", State::Waiting(Wait::Input)),
            ("idle", State::Idle),
        ]);
        let all = read(&[("working", true), ("asking", true), ("idle", true)]);

        assert!(replies.look(&sessions, &all, Instant::now()).is_empty());
    }

    #[test]
    fn what_a_look_found_of_a_session_is_asked_by_its_id() {
        let mut replies = Replies::default();
        let sessions = listed(&[("a", State::Done), ("b", State::Done)]);
        replies.look(
            &sessions,
            &read(&[("a", true), ("b", false)]),
            Instant::now(),
        );

        assert!(replies.awaits("a"));
        assert!(!replies.awaits("b"));
        assert!(!replies.awaits("unknown"));
    }

    #[test]
    fn a_session_that_rests_waits_for_no_reply() {
        let mut replies = Replies::default();
        let sessions = vec![
            session("a")
                .state(State::Done)
                .rest(tsumugi_model::Rest::Hibernated)
                .build(),
        ];

        assert!(
            replies
                .look(&sessions, &read(&[("a", true)]), Instant::now())
                .is_empty()
        );
    }

    #[test]
    fn a_turn_not_read_yet_is_judged_not_to_wait_until_it_is() {
        let mut replies = Replies::default();
        let sessions = listed(&[("a", State::Done)]);
        let now = Instant::now();

        assert!(replies.look(&sessions, &read(&[]), now).is_empty());
        assert_eq!(replies.to_read(&sessions, now).len(), 1);
        assert_eq!(
            ids(&replies.look(&sessions, &read(&[("a", true)]), now)),
            ["a"]
        );
    }

    #[test]
    fn what_was_found_stays_while_the_conversation_is_not_read_again() {
        let mut replies = Replies::default();
        let sessions = listed(&[("a", State::Done)]);
        let now = Instant::now();
        replies.look(&sessions, &read(&[("a", true)]), now);

        let again = replies.look(&sessions, &read(&[]), now + SETTLE * 2);

        assert_eq!(ids(&again), ["a"]);
    }

    #[test]
    fn the_end_of_a_turn_is_read_again_until_it_settles() {
        let mut replies = Replies::default();
        let sessions = listed(&[("a", State::Done)]);
        let now = Instant::now();
        replies.look(&sessions, &read(&[("a", false)]), now);

        assert_eq!(replies.to_read(&sessions, now + SETTLE / 2).len(), 1);
        assert!(replies.to_read(&sessions, now + SETTLE * 2).is_empty());
        // What the last reading found is taken as it was found.
        let waits = replies.look(&sessions, &read(&[("a", true)]), now + SETTLE / 2);
        assert_eq!(ids(&waits), ["a"]);
    }

    #[test]
    fn a_turn_that_ran_between_listings_is_read_after_a_dismissal() {
        let mut replies = Replies::default();
        let mut sessions = listed(&[("a", State::Done)]);
        let now = Instant::now();
        replies.look(&sessions, &read(&[("a", false)]), now);
        let later = now + SETTLE * 3;
        sessions[0].last_input_ms = Some(101);
        assert_eq!(replies.to_read(&sessions, later).len(), 1);
        assert_eq!(
            ids(&replies.look(&sessions, &read(&[("a", true)]), later)),
            ["a"]
        );
        assert_eq!(replies.to_read(&sessions, later + SETTLE / 2).len(), 1);
    }

    #[test]
    fn a_turn_that_ends_again_after_working_is_judged_anew() {
        let mut replies = Replies::default();
        let now = Instant::now();
        let done = listed(&[("a", State::Done)]);
        replies.look(&done, &read(&[("a", true)]), now);
        replies.look(&listed(&[("a", State::Working)]), &read(&[]), now);

        let later = now + SETTLE * 3;
        assert!(replies.look(&done, &read(&[]), later).is_empty());
        assert_eq!(replies.to_read(&done, later).len(), 1);
    }

    #[test]
    fn judging_a_reader_slices_to_the_latest_non_user_turn_and_clamps_out_of_range_starts() {
        use tsumugi_model::conversation::{Message, Role, Tool};

        struct SliceReader {
            messages: Vec<Message>,
            start: usize,
        }
        impl ConversationReader for SliceReader {
            fn read(&mut self) -> tsumugi_agents::links::Links {
                Default::default()
            }
            fn messages(&self) -> Vec<Message> {
                self.messages.clone()
            }
            fn turn_start(&self) -> usize {
                self.start
            }
        }

        let await_call = Message {
            role: Role::Assistant,
            text: String::new(),
            at_ms: None,
            thinking: false,
            incoming: None,
            turn_error: false,
            narration: false,
            tool: Some(Tool {
                id: "t1".into(),
                name: "mcp__tsumugi__await_reply".into(),
                summary: String::new(),
                input: String::new(),
                output: Some("Noted".into()),
                failed: false,
                lines: None,
            }),
        };
        let said = |role: Role, text: &str| Message {
            role,
            text: text.into(),
            at_ms: None,
            thinking: false,
            incoming: None,
            turn_error: false,
            narration: false,
            tool: None,
        };

        let messages = vec![
            said(Role::User, "Start"),
            await_call,
            said(Role::Assistant, "Choose one."),
            said(Role::Assistant, "Notification handled."),
        ];
        let key = turn_key(&messages, 0);
        let mut longer = messages.clone();
        longer.push(said(Role::Assistant, "Anything else?"));
        assert_eq!(turn_key(&longer, 0), key);
        longer[0].at_ms = Some(42);
        assert_ne!(turn_key(&longer, 0), key);
        longer[0] = said(Role::User, "Different");
        assert_ne!(turn_key(&longer, 0), key);
        assert_ne!(turn_key(&messages, 3), key);
        assert!(
            verdict(&SliceReader {
                messages: messages.clone(),
                start: 0,
            })
            .0
        );
        assert!(
            !verdict(&SliceReader {
                messages: messages.clone(),
                start: 3,
            })
            .0
        );
        assert!(
            !verdict(&SliceReader {
                messages,
                start: 99,
            })
            .0
        );
    }

    #[test]
    fn the_latest_reply_is_the_last_thing_said_not_thought_or_done() {
        let said = |role, text: &str, thinking| Message {
            role,
            text: text.into(),
            thinking,
            at_ms: None,
            narration: false,
            turn_error: false,
            incoming: None,
            tool: None,
        };
        let messages = [
            said(Role::Assistant, "first", false),
            said(Role::Assistant, " done ", false),
            said(Role::Assistant, "hmm", true),
            said(Role::User, "thanks", false),
        ];
        assert_eq!(last_said(&messages), Some("done".into()));
        assert_eq!(last_said(&messages[2..]), None);
        let long = [said(Role::Assistant, &"é".repeat(MOST_SAID), false)];
        assert!(last_said(&long).unwrap().len() <= MOST_SAID);
    }
}
