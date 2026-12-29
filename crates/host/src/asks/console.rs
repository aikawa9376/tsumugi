//! Pausing a working session, reading the screen of its console and sending
//! it a few keys, for a phone that cannot reach the console itself.
//!
//! The console is never resized: the screen is read as it is drawn for the
//! window that shows it.

use tsumugi_model::time::now_ms;
use tsumugi_model::{Session, State};
use tsumugi_protocol::{Answer, MAX_SESSION_KEYS, SessionKey, SessionScreen};
use tsumugi_term::{Input, Key};

use crate::{daemon, sessions};

/// The session `session` names, and its id in the terminal host, when it is
/// an agent session of tsumugi's at no rest.
async fn reach(session: &str) -> Result<(u128, Session), String> {
    let id = sessions::id_of(session).ok_or("invalid session ID")?;
    let listed = daemon::daemon()
        .sessions()
        .await
        .map_err(|e| e.to_string())?;
    let actual = sessions::agents(&listed)
        .find(|s| s.id == session)
        .ok_or("the session no longer exists")?;
    at_no_rest(&actual)?;
    Ok((id, actual))
}

fn at_no_rest(session: &Session) -> Result<(), String> {
    match session.rest {
        None => Ok(()),
        Some(_) => Err("the session is at rest, with no console to reach".into()),
    }
}

/// The key that stops the turn of `session`, whose console shows `screen`,
/// or why none is sent.
pub(super) fn interrupt(session: &Session, screen: &[String]) -> Result<Key, String> {
    at_no_rest(session)?;
    if session.state != State::Working {
        return Err("the session is not working".into());
    }
    let key = session
        .agent
        .interrupt_key()
        .ok_or("this agent has no key that only pauses it; use the console")?;
    // The key would answer a dialog, not pause anything.
    if tsumugi_agents::adapter(session.agent).dialog_open(screen) {
        return Err("a dialog of the agent holds the keys; answer it first".into());
    }
    Ok(key)
}

/// What the key `key` presses, as a console takes it.
fn key_of(key: SessionKey) -> Key {
    match key {
        SessionKey::Esc => Key::new("Escape"),
        SessionKey::Up => Key::new("ArrowUp"),
        SessionKey::Down => Key::new("ArrowDown"),
        SessionKey::Left => Key::new("ArrowLeft"),
        SessionKey::Right => Key::new("ArrowRight"),
        SessionKey::Tab => Key::new("Tab"),
        SessionKey::Enter => Key::new("Enter"),
        SessionKey::Backspace => Key::new("Backspace"),
        SessionKey::Space => Key::new(" "),
        SessionKey::BackTab => Key::new("Tab").shift(),
        SessionKey::CtrlD => Key::new("d").ctrl(),
        SessionKey::CtrlC => Key::new("c").ctrl(),
    }
}

/// The input that presses `keys` in order, or why they are not sent.
pub(super) fn presses(keys: &[SessionKey]) -> Result<Vec<Input>, String> {
    if keys.is_empty() {
        return Err("no key to send".into());
    }
    if keys.len() > MAX_SESSION_KEYS {
        return Err(format!("at most {MAX_SESSION_KEYS} keys are sent at once"));
    }
    Ok(keys.iter().map(|key| Input::Key(key_of(*key))).collect())
}

/// Send the key that pauses `session`.
pub(super) async fn interrupt_session(session: &str) -> Result<Answer, String> {
    let (id, actual) = reach(session).await?;
    let daemon = daemon::daemon();
    let screen = daemon.visible(id).await.map_err(|e| e.to_string())?;
    let key = interrupt(&actual, &screen)?;
    Ok(sent(daemon.input(id, &[Input::Key(key)]).await))
}

/// The rows of `session`'s console as drawn now.
pub(super) async fn read_screen(session: &str) -> Result<Answer, String> {
    let (id, _) = reach(session).await?;
    let rows = daemon::daemon()
        .visible_styled(id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Answer::SessionScreen {
        screen: SessionScreen {
            rows,
            captured_at_ms: now_ms(),
        },
    })
}

/// Send `keys` to `session`'s console.
pub(super) async fn send_keys(session: &str, keys: &[SessionKey]) -> Result<Answer, String> {
    let input = presses(keys)?;
    let (id, _) = reach(session).await?;
    Ok(sent(daemon::daemon().input(id, &input).await))
}

fn text_input(text: String, submit: bool) -> Result<Vec<Input>, String> {
    tsumugi_protocol::validate_session_text(&text)?;
    // A dialog takes `y` or `1` as a key pressed and ignores a paste.
    let pressed = text.len() == 1 && text.as_bytes()[0].is_ascii_graphic();
    let mut input = vec![if pressed {
        Input::Key(Key::new(&text))
    } else {
        Input::Paste(text)
    }];
    if submit {
        input.push(Input::Key(key_of(SessionKey::Enter)));
    }
    Ok(input)
}

pub(super) async fn send_text(session: &str, text: String, submit: bool) -> Result<Answer, String> {
    let input = text_input(text, submit)?;
    let (id, _) = reach(session).await?;
    Ok(sent(daemon::daemon().input(id, &input).await))
}

fn sent<E: std::fmt::Display>(sent: Result<(), E>) -> Answer {
    match sent {
        Ok(()) => Answer::Done,
        Err(error) => Answer::Unconfirmed {
            text: error.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::testing::session;
    use tsumugi_model::{Agent, Rest, Wait};

    const ORIGINAL: [SessionKey; 8] = [
        SessionKey::Esc,
        SessionKey::Up,
        SessionKey::Down,
        SessionKey::Left,
        SessionKey::Right,
        SessionKey::Tab,
        SessionKey::Enter,
        SessionKey::CtrlC,
    ];

    fn working(agent: Agent) -> Session {
        session("a").agent(agent).state(State::Working).build()
    }

    #[test]
    fn a_working_session_of_an_agent_that_stops_on_escape_is_sent_escape() {
        let screen = vec!["thinking…".to_string()];
        for agent in [Agent::Claude, Agent::Codex, Agent::OpenCode, Agent::Pi] {
            assert_eq!(
                interrupt(&working(agent), &screen).unwrap(),
                Key::new("Escape"),
                "{agent:?}"
            );
        }
    }

    #[test]
    fn a_session_that_is_not_working_is_not_interrupted() {
        for state in [
            State::Idle,
            State::Done,
            State::Failed,
            State::Starting,
            State::Background,
            State::Awaiting,
            State::Waiting(Wait::Input),
            State::Waiting(Wait::Permission),
        ] {
            let idle = session("a")
                .agent(Agent::Claude)
                .state(state.clone())
                .build();
            assert!(interrupt(&idle, &[]).is_err(), "{state:?}");
        }
    }

    #[test]
    fn a_session_at_rest_is_not_interrupted_nor_reached() {
        for rest in [Rest::Exited, Rest::Hibernated] {
            let resting = session("a")
                .agent(Agent::Claude)
                .state(State::Working)
                .rest(rest)
                .build();
            assert!(interrupt(&resting, &[]).is_err(), "{rest:?}");
            assert!(at_no_rest(&resting).is_err(), "{rest:?}");
        }
    }

    #[test]
    fn an_agent_with_no_safe_key_is_not_interrupted() {
        for agent in [Agent::Cursor, Agent::Generic] {
            assert!(interrupt(&working(agent), &[]).is_err(), "{agent:?}");
        }
    }

    #[test]
    fn a_dialog_that_holds_the_keys_is_not_answered_by_a_pause() {
        let screen: Vec<String> = [
            &"─".repeat(60),
            "WARNING: Loading development channels",
            "❯ 1. I am using this for local development",
            "  2. Exit",
            "Enter to confirm · Esc to cancel",
        ]
        .map(String::from)
        .into();
        assert!(tsumugi_agents::adapter(Agent::Claude).dialog_open(&screen));
        assert!(interrupt(&working(Agent::Claude), &screen).is_err());
    }

    #[test]
    fn every_key_of_the_set_is_named_as_a_console_takes_it() {
        // `tsumugi_term`'s own tests pin these names to keys that reach a program.
        let named: Vec<_> = ORIGINAL.iter().map(|key| key_of(*key).key).collect();
        assert_eq!(
            named,
            [
                "Escape",
                "ArrowUp",
                "ArrowDown",
                "ArrowLeft",
                "ArrowRight",
                "Tab",
                "Enter",
                "c"
            ]
        );
        assert!(key_of(SessionKey::CtrlC).ctrl);
        assert!(ORIGINAL.iter().filter(|key| key_of(**key).ctrl).count() == 1);
    }

    #[test]
    fn keys_are_pressed_in_the_order_they_came() {
        let input = presses(&[SessionKey::Down, SessionKey::Down, SessionKey::Enter]).unwrap();
        assert_eq!(
            input,
            [
                Input::Key(Key::new("ArrowDown")),
                Input::Key(Key::new("ArrowDown")),
                Input::Key(Key::new("Enter")),
            ]
        );
    }

    #[test]
    fn no_key_and_more_keys_than_one_ask_may_carry_are_refused() {
        assert!(presses(&[]).is_err());
        assert!(presses(&ORIGINAL).is_ok());
        assert_eq!(ORIGINAL.len(), MAX_SESSION_KEYS);
        let many = vec![SessionKey::Tab; MAX_SESSION_KEYS + 1];
        assert!(presses(&many).is_err());
    }
}

#[test]
fn console_input_preserves_paste_and_optional_enter() {
    assert_eq!(key_of(SessionKey::BackTab), Key::new("Tab").shift());
    assert_eq!(key_of(SessionKey::Backspace), Key::new("Backspace"));
    assert_eq!(key_of(SessionKey::Space), Key::new(" "));
    assert_eq!(key_of(SessionKey::CtrlD), Key::new("d").ctrl());
    assert_eq!(
        text_input("y".into(), false).unwrap(),
        [Input::Key(Key::new("y"))]
    );
    for text in ["日本語", "yes", "/compact", "a\nb\t"] {
        let paste = Input::Paste(text.into());
        assert_eq!(
            text_input(text.into(), false).unwrap(),
            std::slice::from_ref(&paste)
        );
        assert_eq!(
            text_input(text.into(), true).unwrap(),
            [paste, Input::Key(Key::new("Enter"))]
        );
    }
    assert!(text_input("\x03".into(), true).is_err());
}
