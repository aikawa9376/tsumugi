//! Pausing a session and reading the screen of its console, as the phone's
//! screens use them. The core judges what may be sent and what came of it;
//! the screens only draw the rows and press the buttons.

use tsumugi_model::Agent;
use tsumugi_protocol::{Answer, SessionKey, SessionScreen};

use crate::manage::Reached;

/// What the phone says of a work machine that does not take the asks.
pub(crate) const TOO_OLD: &str =
    "The work machine is too old to pause a session or show its screen; update it";

/// A key the console view sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ConsoleKey {
    Esc,
    Up,
    Down,
    Left,
    Right,
    Tab,
    Enter,
    /// Stops what the program runs. The screen asks for a confirmation before
    /// it sends this one.
    CtrlC,
    Backspace,
    Space,
    BackTab,
    CtrlD,
}

pub(crate) fn needs_console_input(key: SessionKey) -> bool {
    !matches!(
        key,
        SessionKey::Esc
            | SessionKey::Up
            | SessionKey::Down
            | SessionKey::Tab
            | SessionKey::Enter
            | SessionKey::CtrlC
    )
}

#[uniffi::export]
pub fn console_key_allowed(key: ConsoleKey, extended: bool) -> bool {
    extended || !needs_console_input(key.into())
}

#[uniffi::export]
pub fn console_text_allowed(text: String, extended: bool) -> bool {
    extended && tsumugi_protocol::validate_session_text(&text).is_ok()
}

impl From<ConsoleKey> for SessionKey {
    fn from(key: ConsoleKey) -> Self {
        match key {
            ConsoleKey::Esc => SessionKey::Esc,
            ConsoleKey::Up => SessionKey::Up,
            ConsoleKey::Down => SessionKey::Down,
            ConsoleKey::Left => SessionKey::Left,
            ConsoleKey::Right => SessionKey::Right,
            ConsoleKey::Tab => SessionKey::Tab,
            ConsoleKey::Enter => SessionKey::Enter,
            ConsoleKey::Backspace => SessionKey::Backspace,
            ConsoleKey::Space => SessionKey::Space,
            ConsoleKey::BackTab => SessionKey::BackTab,
            ConsoleKey::CtrlD => SessionKey::CtrlD,
            ConsoleKey::CtrlC => SessionKey::CtrlC,
        }
    }
}

/// Whether a session of the agent `agent_key` in the state `state` (as the
/// session list words it) can be paused: it works, and its agent has a key
/// that stops a turn and nothing more. Whether the work machine takes the ask
/// is [`crate::WorkWatch::console_supported`]'s to say.
#[uniffi::export]
pub fn can_interrupt_session(agent_key: String, state: String) -> bool {
    state == "working"
        && Agent::parse(&agent_key).is_some_and(|agent| agent.interrupt_key().is_some())
}

/// What the panel listing a session's queued messages says and offers.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct QueuePanelWords {
    /// Whether **Send now** is offered: the agent has a key that stops a turn
    /// and nothing more.
    pub send_now: bool,
    /// When the agent takes the messages in.
    pub note: String,
}

/// The panel of the queue of a session of the agent `agent_key`.
#[uniffi::export]
pub fn queue_panel(agent_key: String) -> QueuePanelWords {
    let words = tsumugi_model::queue_words(Agent::parse(&agent_key));
    QueuePanelWords {
        send_now: words.send_now,
        note: words.note,
    }
}

/// A run of equally styled text in a row of the console. A colour is `0xRRGGBB`
/// and none means the console's own.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct ConsoleSpan {
    pub text: String,
    pub foreground: Option<u32>,
    pub background: Option<u32>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    /// Drawn with its foreground and background exchanged.
    pub inverse: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct ConsoleLine {
    pub spans: Vec<ConsoleSpan>,
}

/// The rows of a console as the work machine drew them, in the console's own
/// size.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConsoleScreen {
    pub lines: Vec<ConsoleLine>,
    /// When the work machine read them, in milliseconds since the Unix epoch.
    pub captured_at_ms: u64,
    pub exit: Option<i32>,
    pub title: Option<String>,
}

/// What came of reading a console.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ConsoleReadOutcome {
    Screen {
        screen: ConsoleScreen,
    },
    /// The work machine does not take the ask; nothing was sent.
    Unsupported {
        why: String,
    },
    /// Nothing was read, and why: the connection, or the work machine's
    /// refusal.
    Failed {
        why: String,
    },
}

/// What came of a pause or of keys sent to a console.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ConsoleSendOutcome {
    Sent,
    /// The work machine does not take the ask; nothing was sent.
    Unsupported {
        why: String,
    },
    /// Nothing reached the console, and why.
    NotSent {
        why: String,
    },
    /// The work machine refused, and says why.
    Refused {
        why: String,
    },
    /// The keys may or may not have reached the console.
    Unconfirmed {
        why: String,
    },
}

pub(crate) fn finish_read(reached: Reached) -> ConsoleReadOutcome {
    match reached {
        Reached::Answer(Answer::SessionScreen { screen }) => ConsoleReadOutcome::Screen {
            screen: screen_of(&screen),
        },
        Reached::Answer(Answer::TerminalScreen { screen }) => ConsoleReadOutcome::Screen {
            screen: ConsoleScreen {
                lines: screen.rows.iter().map(|row| line_of(row)).collect(),
                captured_at_ms: screen.captured_at_ms,
                exit: screen.exit,
                title: screen.title,
            },
        },
        Reached::Answer(Answer::Failed { text }) => ConsoleReadOutcome::Failed { why: text },
        Reached::Answer(_) => ConsoleReadOutcome::Failed {
            why: "The work machine answered something else".into(),
        },
        Reached::Unsupported => ConsoleReadOutcome::Unsupported {
            why: TOO_OLD.into(),
        },
        Reached::Failed(why) | Reached::Lost(why) => ConsoleReadOutcome::Failed { why },
    }
}

pub(crate) fn finish_send(reached: Reached) -> ConsoleSendOutcome {
    match reached {
        Reached::Answer(Answer::Done) => ConsoleSendOutcome::Sent,
        Reached::Answer(Answer::Unconfirmed { text }) => {
            ConsoleSendOutcome::Unconfirmed { why: text }
        }
        Reached::Answer(Answer::Failed { text }) => ConsoleSendOutcome::Refused { why: text },
        Reached::Answer(_) => ConsoleSendOutcome::Unconfirmed {
            why: "The work machine answered something else".into(),
        },
        Reached::Unsupported => ConsoleSendOutcome::Unsupported {
            why: TOO_OLD.into(),
        },
        Reached::Failed(why) => ConsoleSendOutcome::NotSent { why },
        Reached::Lost(why) => ConsoleSendOutcome::Unconfirmed { why },
    }
}

fn screen_of(screen: &SessionScreen) -> ConsoleScreen {
    ConsoleScreen {
        lines: screen.rows.iter().map(|row| line_of(row)).collect(),
        captured_at_ms: screen.captured_at_ms,
        exit: None,
        title: None,
    }
}

/// The styled row `row`, whose styles are escape sequences, as runs of text.
/// Every sequence but the styles is dropped.
pub(crate) fn line_of(row: &str) -> ConsoleLine {
    let mut spans: Vec<ConsoleSpan> = Vec::new();
    let mut style = ConsoleSpan::default();
    let mut text = String::new();
    let mut chars = row.chars().peekable();
    let flush = |text: &mut String, style: &ConsoleSpan, spans: &mut Vec<ConsoleSpan>| {
        if text.is_empty() {
            return;
        }
        match spans.last_mut() {
            Some(last) if same_style(last, style) => last.text.push_str(text),
            _ => spans.push(ConsoleSpan {
                text: text.clone(),
                ..style.clone()
            }),
        }
        text.clear();
    };
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            if !c.is_control() {
                text.push(c);
            }
            continue;
        }
        match chars.peek() {
            Some('[') => {
                chars.next();
                let mut params = String::new();
                let mut last = None;
                for c in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&c) {
                        last = Some(c);
                        break;
                    }
                    params.push(c);
                }
                if last == Some('m') {
                    flush(&mut text, &style, &mut spans);
                    sgr(&mut style, &params);
                }
            }
            Some(']') => {
                chars.next();
                // An operating system command ends with BEL or ESC \.
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' {
                        chars.next();
                        break;
                    }
                }
            }
            Some('(' | ')' | '*' | '+' | '#' | '%') => {
                // A character set or a mode takes one more character.
                chars.next();
                chars.next();
            }
            Some(_) => {
                chars.next();
            }
            None => {}
        }
    }
    flush(&mut text, &style, &mut spans);
    ConsoleLine { spans }
}

fn same_style(a: &ConsoleSpan, b: &ConsoleSpan) -> bool {
    ConsoleSpan {
        text: String::new(),
        ..a.clone()
    } == ConsoleSpan {
        text: String::new(),
        ..b.clone()
    }
}

/// `style` after the parameters `params` of a select-graphic-rendition.
fn sgr(style: &mut ConsoleSpan, params: &str) {
    let numbers: Vec<Option<u32>> = params
        .split([';', ':'])
        .map(|p| p.parse::<u32>().ok())
        .collect();
    let mut at = 0;
    while at < numbers.len() {
        let n = numbers[at].unwrap_or(0);
        at += 1;
        match n {
            0 => *style = ConsoleSpan::default(),
            1 => style.bold = true,
            2 => style.dim = true,
            3 => style.italic = true,
            4 => style.underline = true,
            7 => style.inverse = true,
            22 => {
                style.bold = false;
                style.dim = false;
            }
            23 => style.italic = false,
            24 => style.underline = false,
            27 => style.inverse = false,
            30..=37 => style.foreground = Some(indexed(n - 30)),
            38 | 48 => {
                let colour = match numbers.get(at).copied().flatten() {
                    Some(5) => {
                        let colour = numbers.get(at + 1).copied().flatten().map(indexed);
                        at += 2;
                        colour
                    }
                    Some(2) => {
                        let rgb: Vec<u32> = (1..=3)
                            .map(|i| numbers.get(at + i).copied().flatten().unwrap_or(0).min(255))
                            .collect();
                        at += 4;
                        Some(rgb[0] << 16 | rgb[1] << 8 | rgb[2])
                    }
                    _ => None,
                };
                if n == 38 {
                    style.foreground = colour;
                } else {
                    style.background = colour;
                }
            }
            39 => style.foreground = None,
            40..=47 => style.background = Some(indexed(n - 40)),
            49 => style.background = None,
            90..=97 => style.foreground = Some(indexed(n - 90 + 8)),
            100..=107 => style.background = Some(indexed(n - 100 + 8)),
            _ => {}
        }
    }
}

/// The colour of entry `n` of the 256-colour palette.
fn indexed(n: u32) -> u32 {
    const BASE: [u32; 16] = [
        0x000000, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5, 0x666666,
        0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xffffff,
    ];
    match n {
        0..=15 => BASE[n as usize],
        16..=231 => {
            let step = |i: u32| if i == 0 { 0 } else { 55 + 40 * i };
            let n = n - 16;
            step(n / 36) << 16 | step(n / 6 % 6) << 8 | step(n % 6)
        }
        232..=255 => {
            let grey = 8 + 10 * (n - 232);
            grey << 16 | grey << 8 | grey
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(line: &ConsoleLine) -> String {
        line.spans.iter().map(|span| span.text.as_str()).collect()
    }

    #[test]
    fn a_row_without_styles_is_one_run_of_its_text() {
        let line = line_of("$ cargo test");
        assert_eq!(
            line.spans,
            [ConsoleSpan {
                text: "$ cargo test".into(),
                ..ConsoleSpan::default()
            }]
        );
        assert_eq!(line_of("").spans, []);
    }

    #[test]
    fn styles_start_runs_and_a_reset_ends_them() {
        let line = line_of("a\u{1b}[1;31mb\u{1b}[0mc");
        assert_eq!(plain(&line), "abc");
        assert_eq!(line.spans.len(), 3);
        assert!(line.spans[1].bold);
        assert_eq!(line.spans[1].foreground, Some(0xcd3131));
        assert_eq!(
            line.spans[2],
            ConsoleSpan {
                text: "c".into(),
                ..ConsoleSpan::default()
            }
        );
    }

    #[test]
    fn neighbouring_runs_of_one_style_are_one_run() {
        let line = line_of("a\u{1b}[0mb\u{1b}[1m\u{1b}[1mc");
        assert_eq!(line.spans.len(), 2);
        assert_eq!(line.spans[0].text, "ab");
    }

    #[test]
    fn indexed_and_true_colours_of_both_layers_are_read() {
        let line = line_of("\u{1b}[38;5;196;48;2;1;2;3mx\u{1b}[39;49my\u{1b}[92;104mz");
        assert_eq!(line.spans[0].foreground, Some(0xff0000));
        assert_eq!(line.spans[0].background, Some(0x010203));
        assert_eq!(line.spans[1].foreground, None);
        assert_eq!(line.spans[1].background, None);
        assert_eq!(line.spans[2].foreground, Some(0x23d18b));
        assert_eq!(line.spans[2].background, Some(0x3b8eea));
    }

    #[test]
    fn grey_and_cube_entries_follow_the_256_colour_table() {
        assert_eq!(indexed(16), 0x000000);
        assert_eq!(indexed(21), 0x0000ff);
        assert_eq!(indexed(231), 0xffffff);
        assert_eq!(indexed(232), 0x080808);
        assert_eq!(indexed(255), 0xeeeeee);
    }

    #[test]
    fn modes_are_set_and_cleared_one_by_one() {
        let line = line_of("\u{1b}[1;2;3;4;7ma\u{1b}[22;23;24;27mb");
        let on = &line.spans[0];
        assert!(on.bold && on.dim && on.italic && on.underline && on.inverse);
        let off = &line.spans[1];
        assert!(!off.bold && !off.dim && !off.italic && !off.underline && !off.inverse);
    }

    #[test]
    fn what_is_not_a_style_is_dropped_and_never_shown() {
        let line = line_of("a\u{1b}[2Kb\u{1b}]0;title\u{7}c\u{1b}]8;;url\u{1b}\\d\u{1b}(Be\u{7}");
        assert_eq!(plain(&line), "abcde");
    }

    #[test]
    fn a_style_cut_short_or_unknown_never_panics() {
        for row in [
            "\u{1b}",
            "\u{1b}[",
            "\u{1b}[38;5",
            "\u{1b}[38;2;1m",
            "\u{1b}[999mx",
            "\u{1b}[;;m",
        ] {
            let _ = line_of(row);
        }
    }

    #[test]
    fn a_screen_keeps_its_rows_in_order_and_the_time_it_was_read() {
        let screen = screen_of(&SessionScreen {
            rows: vec!["one".into(), "\u{1b}[1mtwo".into()],
            captured_at_ms: 77,
        });
        assert_eq!(screen.captured_at_ms, 77);
        assert_eq!(plain(&screen.lines[0]), "one");
        assert!(screen.lines[1].spans[0].bold);
    }

    #[test]
    fn only_a_working_session_of_an_agent_with_a_safe_key_can_be_paused() {
        let can = |agent: &str, state: &str| can_interrupt_session(agent.into(), state.into());
        for agent in ["claude", "codex", "antigravity", "opencode", "pi"] {
            assert!(can(agent, "working"), "{agent}");
            for state in ["idle", "waiting", "done", "failed", "exited", "sleeping"] {
                assert!(!can(agent, state), "{agent} {state}");
            }
        }
        assert!(!can("cursor", "working"));
        assert!(!can("generic", "working"));
        assert!(!can("unknown", "working"));
    }

    #[test]
    fn the_queue_panel_names_the_agent_and_offers_send_now_only_where_it_can_stop_a_turn() {
        let claude = queue_panel("claude".into());
        assert!(claude.send_now);
        assert!(
            claude
                .note
                .starts_with("Claude Code takes these in at its next step.")
        );
        for (key, name) in [
            ("codex", "Codex"),
            ("antigravity", "Antigravity"),
            ("opencode", "OpenCode"),
            ("pi", "Pi"),
        ] {
            let panel = queue_panel(key.into());
            assert!(panel.send_now, "{key}");
            assert!(
                panel.note.contains(&format!("sent to {name} one a turn")),
                "{key}"
            );
            assert!(panel.note.contains("Send now"), "{key}");
        }
        let cursor = queue_panel("cursor".into());
        assert!(!cursor.send_now);
        assert!(cursor.note.contains("sent to Cursor CLI one a turn"));
        assert!(!cursor.note.contains("Send now"));
        assert!(!queue_panel("unknown".into()).send_now);
    }

    #[test]
    fn every_key_the_screen_offers_is_one_the_protocol_names() {
        for (key, sent) in [
            (ConsoleKey::Esc, SessionKey::Esc),
            (ConsoleKey::Up, SessionKey::Up),
            (ConsoleKey::Down, SessionKey::Down),
            (ConsoleKey::Left, SessionKey::Left),
            (ConsoleKey::Right, SessionKey::Right),
            (ConsoleKey::Tab, SessionKey::Tab),
            (ConsoleKey::Enter, SessionKey::Enter),
            (ConsoleKey::CtrlC, SessionKey::CtrlC),
        ] {
            assert_eq!(SessionKey::from(key), sent);
        }
    }

    #[test]
    fn what_the_work_machine_says_of_a_send_is_told_as_it_stands() {
        let said = |reached| finish_send(reached);
        assert_eq!(
            said(Reached::Answer(Answer::Done)),
            ConsoleSendOutcome::Sent
        );
        assert_eq!(
            said(Reached::Answer(Answer::Failed { text: "no".into() })),
            ConsoleSendOutcome::Refused { why: "no".into() }
        );
        assert_eq!(
            said(Reached::Answer(Answer::Unconfirmed {
                text: "late".into()
            })),
            ConsoleSendOutcome::Unconfirmed { why: "late".into() }
        );
        assert_eq!(
            said(Reached::Unsupported),
            ConsoleSendOutcome::Unsupported {
                why: TOO_OLD.into()
            }
        );
        assert_eq!(
            said(Reached::Failed("offline".into())),
            ConsoleSendOutcome::NotSent {
                why: "offline".into()
            }
        );
        assert_eq!(
            said(Reached::Lost("gone".into())),
            ConsoleSendOutcome::Unconfirmed { why: "gone".into() }
        );
    }

    #[test]
    fn what_the_work_machine_says_of_a_read_is_a_screen_or_a_reason() {
        let screen = Answer::SessionScreen {
            screen: SessionScreen {
                rows: vec!["a".into()],
                captured_at_ms: 1,
            },
        };
        assert!(matches!(
            finish_read(Reached::Answer(screen)),
            ConsoleReadOutcome::Screen { .. }
        ));
        assert_eq!(
            finish_read(Reached::Answer(Answer::Failed {
                text: "the session is at rest".into()
            })),
            ConsoleReadOutcome::Failed {
                why: "the session is at rest".into()
            }
        );
        assert!(matches!(
            finish_read(Reached::Unsupported),
            ConsoleReadOutcome::Unsupported { .. }
        ));
        assert!(matches!(
            finish_read(Reached::Lost("gone".into())),
            ConsoleReadOutcome::Failed { .. }
        ));
    }
}

#[test]
fn console_input_on_older_hosts_keeps_only_the_original_six_buttons() {
    use ConsoleKey::*;
    for key in [Esc, Up, Down, Tab, Enter, CtrlC] {
        assert!(console_key_allowed(key, false));
    }
    for key in [Left, Right, BackTab, Space, Backspace, CtrlD] {
        assert!(!console_key_allowed(key, false));
        assert!(console_key_allowed(key, true));
    }
    assert!(!console_text_allowed("y".into(), false));
    assert!(!console_text_allowed("\x04".into(), true));
    assert!(console_text_allowed("/compact".into(), true));
}

#[test]
fn terminal_screen_keeps_the_program_title_exit_and_styled_rows() {
    let answer = Answer::TerminalScreen {
        screen: tsumugi_protocol::TerminalScreen {
            rows: vec!["\x1b[1mfinished".into()],
            captured_at_ms: 23,
            exit: Some(2),
            title: Some("build".into()),
        },
    };
    let ConsoleReadOutcome::Screen { screen } = finish_read(Reached::Answer(answer)) else {
        panic!()
    };
    assert_eq!(screen.exit, Some(2));
    assert_eq!(screen.title.as_deref(), Some("build"));
    assert_eq!(screen.captured_at_ms, 23);
    assert!(screen.lines[0].spans[0].bold);
}
