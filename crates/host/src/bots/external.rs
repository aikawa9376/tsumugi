//! Local integrations enter a Home Chat through its ordinary prompt.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tsumugi_agents::ConversationReader;

use tsumugi_model::conversation::incoming::{self, marker, slack_marker};
use tsumugi_model::conversation::{Message, Role};
use tsumugi_model::{Session, SessionId, State};
use tsumugi_protocol::Answer;

use crate::watch::Watched;

pub(crate) const MAX_MESSAGE: usize = 16 * 1024;

#[derive(serde::Serialize)]
pub(crate) struct Delivered {
    pub(crate) session: String,
    pub(crate) code: tsumugi_model::SessionCode,
    pub(crate) reference: String,
}

fn external_prompt(reference: &str, text: &str, slack_reply: bool) -> Result<String, String> {
    let text = text.replace("\r\n", "\n");
    if text.len() > MAX_MESSAGE || text.trim().is_empty() {
        return Err("Supply a text message of up to 16 KiB on standard input".into());
    }
    if text
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t'))
    {
        return Err("The external message contains control characters".into());
    }
    Ok(incoming::external(reference, text.trim(), slack_reply))
}

/// How an error starts that leaves the Home Chat as it was, to be asked again.
pub(super) const NOT_READY: &str = "The Home Chat did not become ready";

pub(crate) async fn prompt(
    watched: &Watched,
    project: String,
    bot: String,
    text: &str,
    slack_reply: bool,
    before_typing: impl AsyncFnOnce() -> Result<(), String>,
) -> Result<Delivered, String> {
    let reference = SessionId::new().to_string();
    let text = external_prompt(&reference, text, slack_reply)?;
    let chat = super::enter_chat(watched, project, bot)
        .await
        .map_err(|error| error.message)?;
    let terminal = chat
        .terminal
        .ok_or("The Home Chat has no active terminal")?;
    let session = crate::sessions::hex(terminal);
    let agent = tokio::time::timeout(Duration::from_secs(25), ready(&session, chat.id))
        .await
        .map_err(|_| format!("{NOT_READY} for an external message"))??;
    before_typing().await?;
    // An error, unlike an unconfirmed answer, came before anything was typed.
    match crate::asks::submit_prompt(&session, agent, &text, &[], None, true)
        .await
        .map_err(|error| format!("{NOT_READY}: {error}"))?
    {
        Answer::Done => Ok(Delivered {
            session,
            code: chat.code,
            reference,
        }),
        Answer::Unconfirmed { text } => {
            Err(format!("The prompt's delivery is unconfirmed: {text}"))
        }
        _ => Err("The prompt's delivery is unconfirmed".into()),
    }
}

/// The user's own words to the bot at this address, typed or queued, whose
/// Home Chat is started or resumed when none runs. Answers with its session.
pub(crate) async fn prompt_user(
    watched: &Watched,
    project: String,
    bot: String,
    text: &str,
) -> Result<Answer, String> {
    let text = user_prompt(text)?;
    let chat = super::enter_chat(watched, project, bot)
        .await
        .map_err(|error| error.message)?;
    let terminal = chat
        .terminal
        .ok_or("The Home Chat has no active terminal")?;
    let session = crate::sessions::hex(terminal);
    let agent = tokio::time::timeout(Duration::from_secs(25), started(&session, chat.id))
        .await
        .map_err(|_| "The Home Chat did not become ready for a message")??;
    Ok(
        match crate::queue::submit(&session, agent, &text, &[], None).await? {
            Answer::Done => Answer::BotChat { session },
            other => other,
        },
    )
}

fn user_prompt(text: &str) -> Result<String, String> {
    let text = text.replace("\r\n", "\n");
    let text = text.trim();
    if text.is_empty() || text.len() > MAX_MESSAGE {
        return Err("A message of up to 16 KiB is needed".into());
    }
    if text
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t'))
    {
        return Err("The message contains control characters".into());
    }
    Ok(text.into())
}

/// Whether a Home Chat in `state` can be typed into now; an error where only
/// its user can move it on.
fn takes_user_prompt(state: &State) -> Result<bool, &'static str> {
    match state {
        State::Starting => Ok(false),
        State::Waiting(_) => Err("The Home Chat waits for you; answer it first"),
        _ => Ok(true),
    }
}

async fn started(session: &str, record: SessionId) -> Result<tsumugi_model::Agent, String> {
    let daemon = crate::daemon::daemon();
    loop {
        let listed = daemon.sessions().await.map_err(|error| error.to_string())?;
        let actual = crate::sessions::agents(&listed)
            .find(|s| s.id == session && s.delegation == Some(record))
            .ok_or("The Home Chat session no longer exists")?;
        if takes_user_prompt(&actual.state)? {
            return Ok(actual.agent);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Whether the bot's Home Chat is seen at work or waiting for an answer, so
/// that a prompt would only wait.
pub(super) fn occupied(watched: &Watched, project: &str, bot: &str) -> bool {
    let home = tsumugi_model::bot::home(&crate::projects::projects_root(), project, bot);
    occupies(watched.host().work().tree().sessions(), &home, bot)
}

fn occupies(sessions: &[Session], home: &std::path::Path, bot: &str) -> bool {
    sessions.iter().any(|s| {
        s.rest.is_none()
            && s.started_as.is_none()
            && s.home_chat
                .as_deref()
                .map_or_else(|| s.started_dir() == home, |id| id == bot)
            && !accepts_external_prompt(&s.state)
    })
}

pub(crate) fn accepts_external_prompt(state: &State) -> bool {
    matches!(state, State::Idle | State::Done)
}

async fn ready(session: &str, record: SessionId) -> Result<tsumugi_model::Agent, String> {
    let daemon = crate::daemon::daemon();
    loop {
        let listed = daemon.sessions().await.map_err(|error| error.to_string())?;
        let actual = crate::sessions::agents(&listed)
            .find(|s| s.id == session && s.delegation == Some(record))
            .ok_or("The Home Chat session no longer exists")?;
        if accepts_external_prompt(&actual.state) {
            return Ok(actual.agent);
        }
        if matches!(actual.state, State::Waiting(_)) {
            return Err("Answer the Home Chat at a window before sending a message".into());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

pub(super) enum Draft {
    Pending,
    Ready(String),
    Settled,
}

impl Draft {
    fn text(self) -> Option<String> {
        match self {
            Self::Ready(text) => Some(text),
            Self::Pending | Self::Settled => None,
        }
    }
}

pub(super) async fn automatic_draft(
    watched: &Watched,
    project: String,
    bot: String,
    session: &str,
    reference: String,
) -> Result<Draft, String> {
    read_draft(watched, project, bot, session, reference, true, true).await
}

pub(crate) async fn draft(
    watched: &Watched,
    project: String,
    bot: String,
    session: &str,
    reference: String,
    slack_reply: bool,
) -> Result<Option<String>, String> {
    read_draft(
        watched,
        project,
        bot,
        session,
        reference,
        slack_reply,
        false,
    )
    .await
    .map(Draft::text)
}

// A switch can remove the terminal between Slack polls, even before the
// first poll has opened a reader. Keep the address of the saved transcript.
#[derive(Default)]
pub(super) struct RecentChats(Mutex<VecDeque<(Instant, Session)>>);

impl RecentChats {
    const GRACE: Duration = Duration::from_secs(60);

    pub(super) fn remember(&self, chat: &Session, now: Instant) {
        if chat.session_id.is_empty() {
            return;
        }
        let mut recent = self.0.lock().unwrap_or_else(|e| e.into_inner());
        recent.retain(|(at, _)| now.duration_since(*at) < Self::GRACE);
        recent.push_front((now, chat.clone()));
    }

    fn find(
        &self,
        shown: &[Session],
        home: &std::path::Path,
        session: &str,
        automatic: bool,
        now: Instant,
    ) -> Option<Session> {
        let matches =
            |s: &Session| s.id == session && s.started_in.as_ref().unwrap_or(&s.cwd) == home;
        if let Some(chat) = shown.iter().find(|s| matches(s)) {
            return Some(chat.clone());
        }
        if !automatic {
            return None;
        }
        let mut recent = self.0.lock().unwrap_or_else(|e| e.into_inner());
        recent.retain(|(at, _)| now.duration_since(*at) < Self::GRACE);
        let mut chat = recent.iter().find(|(_, s)| matches(s))?.1.clone();
        // Keep polling an incomplete export for the full grace period.
        // A rested chat would settle an incomplete draft immediately.
        chat.state = State::Done;
        Some(chat)
    }
}

async fn read_draft(
    watched: &Watched,
    project: String,
    bot: String,
    session: &str,
    reference: String,
    slack_reply: bool,
    automatic: bool,
) -> Result<Draft, String> {
    let bot = crate::delegation::app::with_store(&crate::delegation::app::root(), move |store| {
        super::addressed(store, &project, &bot)
    })
    .await
    .map_err(|error| error.message)?;
    let home = tsumugi_model::bot::home(&crate::projects::projects_root(), &bot.project, &bot.id);
    let chat = watched.slack.recent.find(
        watched.host().work().tree().sessions(),
        &home,
        session,
        automatic,
        Instant::now(),
    );
    let Some(chat) = chat else {
        if !automatic {
            return Err("The addressed Home Chat session is no longer listed".into());
        }
        // The watch tree can lag a newly opened Home Chat.
        let listed = crate::daemon::daemon()
            .sessions()
            .await
            .map_err(|error| error.to_string())?;
        return Ok(
            if crate::sessions::agents(&listed).any(|s| s.id == session && s.started_dir() == home)
            {
                Draft::Pending
            } else {
                Draft::Settled
            },
        );
    };
    // It can have answered just before its program left.
    let ended = automatic && chat.rest.is_some();
    if !readable(&chat, slack_reply) {
        return Ok(if ended {
            Draft::Settled
        } else {
            Draft::Pending
        });
    }
    let context = crate::programs::of_session(&chat).await?;
    crate::environment::spawn_blocking(move || {
        let key = (&chat.id, &chat.session_id, &reference);
        let pending = slack_reply
            .then(|| {
                let mut held = PENDING.lock().unwrap_or_else(|e| e.into_inner());
                held.retain(|p| p.at.elapsed() < Duration::from_secs(60));
                let index = held
                    .iter()
                    .position(|p| (&p.session, &p.conversation, &p.reference) == key)?;
                held.remove(index).map(|p| p.reader)
            })
            .flatten();
        let Some(mut reader) = pending.or_else(|| {
            tsumugi_agents::adapter(chat.agent).transcript(&context, &crate::paths::home(), &chat)
        }) else {
            return Draft::Pending;
        };
        let answer = draft_from_reader(reader.as_mut(), chat.agent, &reference, slack_reply);
        if slack_reply && matches!(answer, Draft::Pending) {
            let mut held = PENDING.lock().unwrap_or_else(|e| e.into_inner());
            held.truncate(3);
            held.push_front(Pending {
                session: chat.id,
                conversation: chat.session_id,
                reference,
                reader,
                at: Instant::now(),
            });
        }
        answer
    })
    .await
    .map(|draft| match draft {
        Draft::Pending if ended => Draft::Settled,
        draft => draft,
    })
    .map_err(|error| error.to_string())
}

// Slack retries while the transcript catches up. Keep a few outstanding
// readers so a retry can resume a tail or collect a slow export.
static PENDING: Mutex<VecDeque<Pending>> = Mutex::new(VecDeque::new());

struct Pending {
    session: String,
    conversation: String,
    reference: String,
    reader: Box<dyn ConversationReader>,
    at: Instant,
}

fn draft_from_reader(
    reader: &mut dyn ConversationReader,
    agent: tsumugi_model::Agent,
    reference: &str,
    slack_reply: bool,
) -> Draft {
    let start = Instant::now();
    loop {
        reader.read();
        let messages = reader.messages();
        if agent != tsumugi_model::Agent::OpenCode || !messages.is_empty() {
            return classify(&messages, reference, slack_reply);
        }
        if start.elapsed() >= Duration::from_secs(3) {
            return Draft::Pending;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn readable(chat: &Session, slack_reply: bool) -> bool {
    if chat.session_id.is_empty() {
        return false;
    }
    if slack_reply {
        return chat.rest.is_some() || matches!(chat.state, State::Idle | State::Done);
    }
    chat.rest.is_some() || matches!(chat.state, State::Idle | State::Done | State::Awaiting)
}

fn classify(messages: &[Message], reference: &str, slack_reply: bool) -> Draft {
    let marker = marker(reference);
    let Some(prompt) = messages.iter().rposition(|message| {
        (message.role == Role::User && message.text.lines().next() == Some(marker.as_str()))
            || (message
                .incoming
                .as_ref()
                .is_some_and(|source| source.kind == incoming::Kind::Slack)
                && message
                    .tool
                    .as_ref()
                    .is_some_and(|tool| tool.id == reference))
    }) else {
        return Draft::Pending;
    };
    let tail = &messages[prompt + 1..];
    let end = tail
        .iter()
        .position(|message| message.role == Role::User || message.incoming.is_some())
        .unwrap_or(tail.len());
    let turn = &tail[..end];
    if slack_reply
        && end == tail.len()
        && !turn.last().is_some_and(|m| {
            m.role == Role::Assistant
                && !m.thinking
                && m.tool.is_none()
                && !m.text.trim().is_empty()
        })
    {
        return Draft::Pending;
    }
    let prose = turn
        .iter()
        .filter(|message| {
            message.role == Role::Assistant && !message.thinking && message.tool.is_none()
        })
        .map(|message| message.text.trim())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>();
    if slack_reply {
        if let Some((first, body)) = prose.last().and_then(|text| text.split_once(['\n', '\r']))
            && first.trim_end() == slack_marker(reference)
            && !body.trim().is_empty()
        {
            return Draft::Ready(body.trim().into());
        }
        return Draft::Settled;
    }
    if prose.is_empty() {
        Draft::Pending
    } else {
        Draft::Ready(prose.join("\n\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::json;
    use tsumugi_agents::AgentContext;
    use tsumugi_model::Agent;

    #[test]
    fn only_an_answered_slack_turn_can_settle_without_a_designated_reply() {
        let mut chat = tsumugi_model::testing::session("chat")
            .session_id("saved")
            .build();
        chat.state = State::Working;
        assert!(!readable(&chat, true));
        let prompt = external_prompt("example", "hello", true).unwrap();
        let mut messages = vec![message(Role::User, &prompt)];
        assert!(matches!(
            classify(&messages, "example", true),
            Draft::Pending
        ));
        messages.push(message(Role::Assistant, "private"));
        for state in [State::Idle, State::Done] {
            chat.state = state;
            assert!(readable(&chat, true));
            assert!(matches!(
                classify(&messages, "example", true),
                Draft::Settled
            ));
        }
        assert!(matches!(
            classify(&messages, "missing", true),
            Draft::Pending
        ));
    }

    fn reply_text(messages: &[Message], reference: &str, slack_reply: bool) -> Option<String> {
        classify(messages, reference, slack_reply).text()
    }

    fn saved_draft(slack: bool, answer: &str) -> Option<String> {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let mut context = AgentContext::builtin(Agent::Claude);
        context.home = Some(home.into());
        let mut chat = tsumugi_model::testing::session("chat")
            .session_id("saved")
            .build();
        chat.cwd = home.into();
        let path = tsumugi_agents::claude::places::transcript(
            &context,
            home,
            chat.started_dir(),
            &chat.session_id,
        );
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let prompt = external_prompt("example", &incoming::slack("U123", "hello"), slack).unwrap();
        let user = json!({"type":"user","message":{"role":"user","content":prompt}});
        let reply = json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":answer}]}});
        std::fs::write(path, format!("{user}\n{reply}\n")).unwrap();
        let mut reader = tsumugi_agents::adapter(Agent::Claude)
            .transcript(&context, home, &chat)
            .unwrap();
        draft_from_reader(reader.as_mut(), Agent::Claude, "example", slack).text()
    }

    #[test]
    fn a_slack_retry_can_read_the_previous_home_chat_after_a_switch() {
        let home = std::path::Path::new("/bots/b");
        let old = tsumugi_model::testing::session("old")
            .cwd(home)
            .session_id("saved")
            .state(State::Done)
            .build();
        let new = tsumugi_model::testing::session("new")
            .cwd(home)
            .session_id("next")
            .build();
        let chats = RecentChats::default();
        let now = Instant::now();
        chats.remember(&old, now);
        let shown = [new];
        let lookup = |automatic, at| chats.find(&shown, home, "old", automatic, at);
        assert!(lookup(false, now).is_none());
        assert!(
            chats
                .find(&shown, &home.join("other"), "old", true, now)
                .is_none()
        );
        for seconds in [1, 59] {
            let chat = lookup(true, now + Duration::from_secs(seconds)).unwrap();
            assert_eq!(chat.session_id, "saved");
            assert!(chat.rest.is_none());
            assert!(readable(&chat, true));
        }
        assert!(lookup(true, now + Duration::from_secs(60)).is_none());
    }

    #[test]
    fn a_slack_draft_reads_the_designated_answer_from_a_saved_conversation() {
        assert_eq!(
            saved_draft(true, "Slack reply [example]\nhello").as_deref(),
            Some("hello")
        );
    }

    #[test]
    fn a_local_draft_reads_assistant_prose_from_a_saved_conversation() {
        assert_eq!(
            saved_draft(false, "local answer").as_deref(),
            Some("local answer")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_draft_waits_briefly_for_the_first_opencode_export() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let mut context = AgentContext::builtin(Agent::OpenCode);
        let mut chat = tsumugi_model::testing::session("chat")
            .session_id("ses_a")
            .build();
        chat.cwd = home.into();
        let export = json!({"messages":[
            {"type":"user","text":external_prompt("example","hello",false).unwrap()},
            {"type":"assistant","content":[{"type":"text","text":"exported answer"}]}
        ]});
        std::fs::write(home.join("conversation.json"), export.to_string()).unwrap();
        context.launch.command = vec!["sh".into(), "-c".into(), "cat conversation.json".into()];
        let mut reader = tsumugi_agents::adapter(Agent::OpenCode)
            .transcript(&context, home, &chat)
            .unwrap();
        assert_eq!(
            draft_from_reader(reader.as_mut(), Agent::OpenCode, "example", false)
                .text()
                .as_deref(),
            Some("exported answer")
        );
    }

    #[test]
    fn a_home_chat_takes_the_users_words_unless_it_starts_or_waits_for_them() {
        use tsumugi_model::Wait;
        for state in [State::Idle, State::Done, State::Working, State::Background] {
            assert_eq!(takes_user_prompt(&state), Ok(true), "{state:?}");
        }
        assert_eq!(takes_user_prompt(&State::Starting), Ok(false));
        assert!(takes_user_prompt(&State::Waiting(Wait::Input)).is_err());
        assert!(takes_user_prompt(&State::Waiting(Wait::Permission)).is_err());
    }

    #[test]
    fn the_users_words_are_typed_as_written_within_the_bound() {
        assert_eq!(user_prompt(" go\r\non ").unwrap(), "go\non");
        assert!(user_prompt("  ").is_err());
        assert!(user_prompt("a\u{1b}b").is_err());
        assert!(user_prompt(&"x".repeat(MAX_MESSAGE + 1)).is_err());
    }
    use tsumugi_model::conversation::Tool;

    fn message(role: Role, text: &str) -> Message {
        Message {
            role,
            text: text.into(),
            thinking: false,
            incoming: None,
            turn_error: false,
            narration: false,
            tool: None,
            at_ms: None,
        }
    }

    #[test]
    fn slack_reads_a_rested_home_chat_and_ignores_side_chats_and_tidy() {
        use tsumugi_model::Rest;
        let home = std::path::Path::new("/bots/b");
        let mut chat = tsumugi_model::testing::session("chat")
            .cwd(home)
            .session_id("saved")
            .state(State::Working)
            .build();
        let busy = |chat: &Session| occupies(std::slice::from_ref(chat), home, "b");
        assert!(busy(&chat));
        assert!(!readable(&chat, true));
        chat.started_as = Some("b".into());
        assert!(!busy(&chat));
        chat.started_as = None;
        chat.home_chat = Some("other".into());
        assert!(!busy(&chat));
        chat.home_chat = Some("b".into());
        assert!(busy(&chat));
        for rest in [Rest::Exited, Rest::Hibernated] {
            chat.rest = Some(rest);
            assert!(readable(&chat, true));
            assert!(readable(&chat, false));
            assert!(!busy(&chat));
        }
        chat.rest = None;
        chat.state = State::Awaiting;
        assert!(!readable(&chat, true));
        assert!(readable(&chat, false));
    }

    #[test]
    fn a_home_chat_at_work_or_waiting_is_occupied_and_a_resting_one_is_not() {
        let home = std::path::Path::new("/bots/b");
        let chat = |state| {
            let mut chat = tsumugi_model::testing::session("chat").state(state).build();
            chat.cwd = home.into();
            chat
        };
        assert!(occupies(&[chat(State::Working)], home, "b"));
        assert!(!occupies(
            &[chat(State::Working)],
            std::path::Path::new("/bots/c"),
            "b"
        ));
        assert!(!occupies(
            &[chat(State::Idle), chat(State::Done)],
            home,
            "b"
        ));
        let mut asleep = chat(State::Working);
        asleep.rest = Some(tsumugi_model::Rest::Hibernated);
        assert!(!occupies(&[asleep], home, "b"));
    }

    #[test]
    fn external_prompt_text_cannot_become_a_terminal_command_or_carry_control_keys() {
        let message = external_prompt("example", "!danger\n/text", false).unwrap();
        assert_eq!(message.lines().next(), Some("External message [example]"));
        assert!(message.ends_with("!danger\n/text"));
        for text in ["", "   ", "hi\u{1b}[201~", "hi\u{0}", "hi\rthere"] {
            assert!(external_prompt("example", text, false).is_err());
        }
    }

    #[test]
    fn a_reply_draft_stays_within_the_referenced_turn_and_contains_only_assistant_prose() {
        let mut thinking = message(Role::Assistant, "thought");
        thinking.thinking = true;
        let mut tool = message(Role::Assistant, "tool text");
        tool.tool = Some(Tool {
            id: String::new(),
            name: "shell".into(),
            summary: String::new(),
            input: String::new(),
            output: Some("private tool output".into()),
            failed: false,
            lines: None,
        });
        let messages = [
            message(Role::User, "External message [other]\n\nother question"),
            message(Role::Assistant, "other answer"),
            message(Role::User, "External message [example]\n\nquestion"),
            thinking,
            tool,
            message(Role::Assistant, "the first paragraph"),
            message(Role::Assistant, "the second paragraph"),
            message(Role::User, "another question"),
            message(Role::Assistant, "another answer"),
        ];
        assert_eq!(
            reply_text(&messages, "example", false).as_deref(),
            Some("the first paragraph\n\nthe second paragraph")
        );
        assert_eq!(reply_text(&messages, "absent", false), None);
    }

    #[test]
    fn incoming_slack_preserves_the_draft_reference_and_hides_instructions() {
        use tsumugi_model::conversation::incoming::{parse, slack};
        for auto in [false, true] {
            let raw = external_prompt("example", &slack("U123", "hello"), auto).unwrap();
            let m = parse(&raw, None).unwrap();
            assert_eq!(m.tool.as_ref().unwrap().output.as_deref(), Some("hello"));
            let answer = if auto {
                "Slack reply [example]\nok"
            } else {
                "ok"
            };
            let messages = [
                m,
                message(Role::Assistant, answer),
                parse(&slack("U456", "next"), None).unwrap(),
                message(Role::Assistant, "later"),
            ];
            assert_eq!(
                reply_text(&messages, "example", auto).as_deref(),
                Some("ok")
            );
            assert_eq!(reply_text(&messages, "other", auto), None);
        }
    }

    #[test]
    fn an_automatic_slack_draft_contains_only_the_last_answer_designated_for_its_own_request() {
        let prompt = external_prompt("example", "What is finished?", true).unwrap();
        assert!(prompt.contains("Slack reply [example]\n"));
        let mut messages = vec![
            message(Role::User, &prompt),
            message(Role::Assistant, "private intermediate context"),
            message(Role::Assistant, "Slack reply [other]\nwrong address"),
        ];
        assert_eq!(reply_text(&messages, "example", true), None);
        messages.push(message(
            Role::Assistant,
            "Slack reply [example]\nThe build is finished.",
        ));
        messages.push(message(Role::User, "another request"));
        messages.push(message(
            Role::Assistant,
            "Slack reply [example]\nunrelated answer",
        ));
        assert_eq!(
            reply_text(&messages, "example", true).as_deref(),
            Some("The build is finished.")
        );
        messages.insert(4, message(Role::Assistant, "private final context"));
        assert_eq!(reply_text(&messages, "example", true), None);
    }
}
