//! What a phone sends to the console of a session and reads of its screen:
//! the keys it may send and the rows it reads back.

use serde::{Deserialize, Serialize};

/// The most keys one [`crate::Ask::SendSessionKeys`] carries.
pub const MAX_SESSION_KEYS: usize = 8;

pub fn validate_session_text(text: &str) -> Result<(), &'static str> {
    if text.is_empty() || text.len() > 4096 {
        return Err("Send between 1 and 4096 bytes of console text");
    }
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err("Console text may contain only tabs and newlines as control characters");
    }
    Ok(())
}

/// A key a phone may send to a session's console.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKey {
    Esc,
    Up,
    Down,
    Left,
    Right,
    Tab,
    Enter,
    /// Stops what the program runs; the phone confirms it before it sends it.
    CtrlC,
    Backspace,
    Space,
    BackTab,
    CtrlD,
}

/// The screen of a session's console, as the work host read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionScreen {
    /// The rows of the screen from the top, in the console's own size, each
    /// with its styles as escape sequences.
    pub rows: Vec<String>,
    /// When the host read them, in milliseconds since the Unix epoch.
    pub captured_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalScreen {
    pub rows: Vec<String>,
    pub captured_at_ms: u64,
    pub exit: Option<i32>,
    pub title: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Answer, Ask, Request, decode, encode};

    fn asks() -> Vec<Ask> {
        vec![
            Ask::InterruptSession {
                session: "a".into(),
            },
            Ask::ReadSessionScreen {
                session: "a".into(),
            },
            Ask::SendSessionKeys {
                session: "a".into(),
                keys: vec![
                    SessionKey::Esc,
                    SessionKey::Up,
                    SessionKey::Down,
                    SessionKey::Left,
                    SessionKey::Right,
                    SessionKey::Tab,
                    SessionKey::Enter,
                    SessionKey::CtrlC,
                ],
            },
        ]
    }

    #[test]
    fn every_console_ask_round_trips_alone_and_as_a_request() {
        for ask in asks() {
            assert_eq!(decode::<Ask>(&encode(&ask)).unwrap(), ask);
            let request = Request::Ask {
                asked: 4,
                ask: Box::new(ask),
            };
            assert_eq!(decode::<Request>(&encode(&request)).unwrap(), request);
        }
    }

    #[test]
    fn the_console_asks_are_not_mutations_so_none_is_kept_in_the_journal() {
        for ask in asks() {
            assert!(!ask.mutates(), "{ask:?}");
            assert!(
                !Request::Ask {
                    asked: 1,
                    ask: Box::new(ask)
                }
                .mutates()
            );
        }
    }

    #[test]
    fn the_screen_answer_round_trips_with_its_rows_and_time() {
        let answer = Answer::SessionScreen {
            screen: SessionScreen {
                rows: vec!["\u{1b}[1mhello\u{1b}[0m".into(), String::new()],
                captured_at_ms: 1_765_000_000_123,
            },
        };
        assert_eq!(decode::<Answer>(&encode(&answer)).unwrap(), answer);
    }

    #[test]
    fn keys_are_written_by_name_and_a_tag_never_collides_with_a_field() {
        let ask = Ask::SendSessionKeys {
            session: "a".into(),
            keys: vec![SessionKey::Esc, SessionKey::CtrlC],
        };
        assert_eq!(
            encode(&ask),
            "{\"type\":\"send_session_keys\",\"session\":\"a\",\"keys\":[\"esc\",\"ctrl_c\"]}\n"
        );
        let answer = Answer::SessionScreen {
            screen: SessionScreen {
                rows: Vec::new(),
                captured_at_ms: 1,
            },
        };
        assert_eq!(
            encode(&answer),
            "{\"type\":\"session_screen\",\"screen\":{\"rows\":[],\"captured_at_ms\":1}}\n"
        );
    }

    #[test]
    fn a_key_outside_the_set_is_not_read() {
        let line = r#"{"type":"send_session_keys","session":"a","keys":["delete"]}"#;
        assert!(decode::<Ask>(line).is_err());
        let line = r#"{"type":"send_session_keys","session":"a","keys":["ctrl_a"]}"#;
        assert!(decode::<Ask>(line).is_err());
    }
}

#[test]
fn console_text_is_a_mutation_and_counts_utf8_bytes() {
    use crate::{Ask, decode, encode};
    let ask = Ask::SendSessionText {
        session: "a".into(),
        text: crate::Secret::new("日本語"),
        submit: true,
    };
    assert!(ask.mutates());
    assert_eq!(decode::<Ask>(&encode(&ask)).unwrap(), ask);
    assert!(validate_session_text(&"字".repeat(1365)).is_ok());
    assert!(validate_session_text(&"x".repeat(4096)).is_ok());
    for bad in ["", "\r", "\x1b", "\x7f", "\u{85}", &"字".repeat(1366)] {
        assert!(validate_session_text(bad).is_err());
    }
    assert!(validate_session_text("a\tb\n").is_ok());
}

#[test]
fn terminal_console_round_trips_wide_ids_and_only_stamps_redacted_text() {
    use crate::{Answer, Ask, Request, Secret, decode, encode};
    let id = u128::MAX;
    for (ask, stamped) in [
        (Ask::ReadTerminalScreen { id }, false),
        (
            Ask::SendTerminalKeys {
                id,
                keys: vec![SessionKey::CtrlD],
            },
            false,
        ),
        (
            Ask::SendTerminalText {
                id,
                text: Secret::new("hidden-input"),
                submit: true,
            },
            true,
        ),
        (
            Ask::SendSessionText {
                session: "a".into(),
                text: Secret::new("hidden-input"),
                submit: false,
            },
            true,
        ),
    ] {
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        };
        assert_eq!(request.mutates(), stamped);
        assert!(!format!("{request:?}").contains("hidden-input"));
        assert_eq!(decode::<Request>(&encode(&request)).unwrap(), request);
    }
    let answer = Answer::TerminalScreen {
        screen: TerminalScreen {
            rows: vec!["output".into()],
            captured_at_ms: 42,
            exit: Some(3),
            title: Some("build".into()),
        },
    };
    assert_eq!(decode::<Answer>(&encode(&answer)).unwrap(), answer);
}
