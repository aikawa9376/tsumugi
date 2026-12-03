//! Local integrations enter a Home Chat through its ordinary prompt.

use std::time::Duration;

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

fn marker(reference: &str) -> String {
    format!("External message [{reference}]")
}

fn external_prompt(reference: &str, text: &str) -> Result<String, String> {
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
    Ok(format!("{}\n\n{}", marker(reference), text.trim()))
}

pub(crate) async fn prompt(
    watched: &Watched,
    project: String,
    bot: String,
    text: &str,
) -> Result<Delivered, String> {
    let reference = SessionId::new().to_string();
    let text = external_prompt(&reference, text)?;
    let chat = super::enter_chat(watched, project, bot)
        .await
        .map_err(|error| error.message)?;
    let terminal = chat
        .terminal
        .ok_or("The Home Chat has no active terminal")?;
    let session = crate::sessions::hex(terminal);
    let agent = tokio::time::timeout(Duration::from_secs(25), ready(&session, chat.id))
        .await
        .map_err(|_| "The Home Chat did not become ready for an external message")??;
    match crate::asks::submit_prompt(&session, agent, &text, &[], None, true).await? {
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

pub(crate) async fn draft(
    watched: &Watched,
    project: String,
    bot: String,
    session: &str,
    reference: String,
) -> Result<Option<String>, String> {
    let bot = crate::delegation::app::with_store(&crate::delegation::app::root(), move |store| {
        super::addressed(store, &project, &bot)
    })
    .await
    .map_err(|error| error.message)?;
    let home = tsumugi_model::bot::home(&crate::projects::projects_root(), &bot.project, &bot.id);
    let chat = watched
        .host()
        .work()
        .tree()
        .sessions()
        .iter()
        .find(|s| s.id == session && s.started_in.as_ref().unwrap_or(&s.cwd) == &home)
        .cloned()
        .ok_or("The addressed Home Chat session is no longer listed")?;
    if !readable(&chat) {
        return Ok(None);
    }
    let context = crate::programs::of_session(&chat).await?;
    let reader =
        tsumugi_agents::adapter(chat.agent).transcript(&context, &crate::paths::home(), &chat);
    let Some(reader) = reader else {
        return Ok(None);
    };
    crate::environment::spawn_blocking(move || reply_text(&reader.messages(), &reference))
        .await
        .map_err(|error| error.to_string())
}

fn readable(chat: &Session) -> bool {
    !chat.session_id.is_empty()
        && (chat.rest.is_some()
            || matches!(chat.state, State::Idle | State::Done | State::Awaiting))
}

fn reply_text(messages: &[Message], reference: &str) -> Option<String> {
    let marker = marker(reference);
    let prompt = messages.iter().rposition(|message| {
        message.role == Role::User && message.text.lines().next() == Some(marker.as_str())
    })?;
    let prose = messages[prompt + 1..]
        .iter()
        .take_while(|message| message.role != Role::User)
        .filter(|message| {
            message.role == Role::Assistant && !message.thinking && message.tool.is_none()
        })
        .map(|message| message.text.trim())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>();
    (!prose.is_empty()).then(|| prose.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::conversation::Tool;

    fn message(role: Role, text: &str) -> Message {
        Message {
            role,
            text: text.into(),
            thinking: false,
            tool: None,
            at_ms: None,
        }
    }

    #[test]
    fn external_prompt_text_cannot_become_a_terminal_command_or_carry_control_keys() {
        let message = external_prompt("example", "!danger\n/text").unwrap();
        assert_eq!(message.lines().next(), Some("External message [example]"));
        assert!(message.ends_with("!danger\n/text"));
        for text in ["", "   ", "hi\u{1b}[201~", "hi\u{0}", "hi\rthere"] {
            assert!(external_prompt("example", text).is_err());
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
            reply_text(&messages, "example").as_deref(),
            Some("the first paragraph\n\nthe second paragraph")
        );
        assert_eq!(reply_text(&messages, "absent"), None);
    }
}
