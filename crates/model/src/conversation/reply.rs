//! Whether a turn that ended waits for the user's reply, from what the
//! conversation says.

use super::{Message, Role};

/// The tool an agent calls to say the turn it ends waits for the user's
/// reply, as its agent names it: `mcp__tsumugi__await_reply` for Claude
/// Code, a prefix or a separator of the agent's own for the others.
pub const AWAIT_TOOL: &str = "await_reply";

/// The tool an agent calls to put a question to the session above it. A turn
/// that ends after it awaits that session's answer, not the user's reply,
/// unless [`AWAIT_TOOL`] was called after it.
pub const ASK_OPENER_TOOL: &str = "ask_opener";

/// Whether the turn `messages` end with waits for the user's reply: the
/// agent said so with [`AWAIT_TOOL`] in this turn, a call that went through, or the last paragraph of
/// its last words asks something. A turn whose last of the two calls is
/// [`ASK_OPENER_TOOL`], one that went through, waits for the session it asked
/// and not for the user, whatever its words end with. The turn is what
/// follows the user's last words; a call or words before them are of an
/// earlier turn.
pub fn awaits_reply(messages: &[Message]) -> bool {
    let mut last_words = None;
    for message in messages.iter().rev() {
        if message.role == Role::User && message.tool.is_none() && !message.thinking {
            if message.text.trim().is_empty() {
                continue;
            }
            break;
        }
        if message.role != Role::Assistant {
            continue;
        }
        if let Some(tool) = &message.tool {
            if calls(&tool.name, AWAIT_TOOL) && !tool.failed {
                return true;
            }
            if calls(&tool.name, ASK_OPENER_TOOL) && !tool.failed {
                return false;
            }
        } else if last_words.is_none() && !message.thinking && !message.text.trim().is_empty() {
            last_words = Some(message.text.as_str());
        }
    }
    last_words.is_some_and(asks)
}

/// Whether a tool named `name` is the tool `wanted`, under whatever server
/// prefix its agent puts before it.
fn calls(name: &str, wanted: &str) -> bool {
    name.strip_suffix(wanted)
        .is_some_and(|before| !before.ends_with(|c: char| c.is_alphanumeric()))
}

/// Whether the last paragraph of `text` ends with a question mark, past the
/// quotes, brackets and emphasis that may close it. A paragraph that is the
/// end of a code block asks nothing.
fn asks(text: &str) -> bool {
    let mut lines = text.lines().rev().skip_while(|line| line.trim().is_empty());
    let mut last: Option<&str> = None;
    for line in lines.by_ref() {
        if line.trim().is_empty() {
            break;
        }
        last.get_or_insert(line);
    }
    let Some(last) = last.map(str::trim_end) else {
        return false;
    };
    if last.trim_start().starts_with("```") {
        return false;
    }
    last.trim_end_matches(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '*' | '_'
                    | '~'
                    | '`'
                    | '"'
                    | '\''
                    | '’'
                    | '”'
                    | ')'
                    | ']'
                    | '）'
                    | '」'
                    | '』'
                    | '】'
            )
    })
    .ends_with(['?', '？'])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::Tool;

    fn said(role: Role, text: &str) -> Message {
        Message {
            role,
            text: text.into(),
            at_ms: None,
            thinking: false,
            incoming: None,
            turn_error: false,
            narration: false,
            tool: None,
        }
    }

    fn called(name: &str) -> Message {
        Message {
            role: Role::Assistant,
            text: String::new(),
            at_ms: None,
            thinking: false,
            incoming: None,
            turn_error: false,
            narration: false,
            tool: Some(Tool {
                id: "t".into(),
                name: name.into(),
                summary: String::new(),
                input: String::new(),
                output: None,
                failed: false,
                lines: None,
            }),
        }
    }

    fn turn(words: &str) -> Vec<Message> {
        vec![said(Role::User, "go"), said(Role::Assistant, words)]
    }

    #[test]
    fn a_turn_that_ends_asking_waits_for_a_reply() {
        for words in [
            "どちらにしますか？",
            "Which one?",
            "Done.\n\nShall I go on?",
            "Done.\n\nWant me to go on?\n",
            "Which?  ",
            "Is this right (A or B?)",
            "Do you want **the long one?**",
            "Do you want the \"long one?\"",
            "どれにしますか？」",
        ] {
            assert!(awaits_reply(&turn(words)), "{words:?}");
        }
    }

    #[test]
    fn a_turn_that_ends_with_a_report_waits_for_nothing() {
        for words in [
            "I fixed the bug.",
            "Fixed. Why it broke: the cache?\n\nIt is rebuilt now.",
            "完了しました。",
            "Which one?\n\nI chose the first.",
            "```\nwhat?\n```",
            "",
            "   \n\n",
        ] {
            assert!(!awaits_reply(&turn(words)), "{words:?}");
        }
    }

    #[test]
    fn a_turn_that_ends_with_a_call_of_the_await_tool_waits_whatever_it_said() {
        for name in [
            "mcp__tsumugi__await_reply",
            "await_reply",
            "tsumugi_await_reply",
            "tsumugi.await_reply",
        ] {
            let messages = vec![
                said(Role::User, "go"),
                called(name),
                said(Role::Assistant, "Pick one of the two."),
            ];
            assert!(awaits_reply(&messages), "{name}");
        }
    }

    #[test]
    fn a_refused_call_of_the_await_tool_does_not_wait() {
        let mut refused = called("mcp__tsumugi__await_reply");
        refused.tool.as_mut().unwrap().failed = true;
        let messages = vec![
            said(Role::User, "go"),
            refused,
            said(Role::Assistant, "Waiting for the worker's report."),
        ];
        assert!(!awaits_reply(&messages));
    }

    #[test]
    fn a_tool_that_only_ends_in_the_same_letters_is_not_the_await_tool() {
        let messages = vec![
            said(Role::User, "go"),
            called("mcp__other__reawait_reply"),
            said(Role::Assistant, "Done."),
        ];
        assert!(!awaits_reply(&messages));
    }

    #[test]
    fn what_was_said_or_called_before_the_users_last_words_is_of_an_earlier_turn() {
        let messages = vec![
            said(Role::User, "go"),
            called("mcp__tsumugi__await_reply"),
            said(Role::Assistant, "Which one?"),
            said(Role::User, "the first"),
            said(Role::Assistant, "Done."),
        ];
        assert!(!awaits_reply(&messages));
    }

    #[test]
    fn the_last_words_of_the_turn_decide_not_the_words_before_them() {
        let messages = vec![
            said(Role::User, "go"),
            said(Role::Assistant, "Which one?"),
            called("Bash"),
            said(Role::Assistant, "I chose the first."),
        ];
        assert!(!awaits_reply(&messages));
    }

    #[test]
    fn thinking_and_calls_after_the_last_words_do_not_hide_them() {
        let mut thought = said(Role::Assistant, "should I?");
        thought.thinking = true;
        let messages = vec![
            said(Role::User, "go"),
            said(Role::Assistant, "Which one?"),
            thought,
            called("Bash"),
        ];
        assert!(awaits_reply(&messages));
    }

    #[test]
    fn a_turn_that_asked_its_opener_waits_for_it_and_not_for_the_user_even_when_its_words_ask() {
        for name in [
            "mcp__tsumugi__ask_opener",
            "ask_opener",
            "tsumugi_ask_opener",
            "tsumugi.ask_opener",
        ] {
            let messages = vec![
                said(Role::User, "go"),
                called(name),
                said(Role::Assistant, "I asked the lead. Is that all right?"),
            ];
            assert!(!awaits_reply(&messages), "{name}");
        }
    }

    #[test]
    fn a_turn_that_called_the_await_tool_after_asking_its_opener_waits_for_the_user() {
        let messages = vec![
            said(Role::User, "go"),
            called("mcp__tsumugi__ask_opener"),
            called("mcp__tsumugi__await_reply"),
            said(Role::Assistant, "The lead has no answer; which one?"),
        ];
        assert!(awaits_reply(&messages));
        let before = vec![
            said(Role::User, "go"),
            called("mcp__tsumugi__await_reply"),
            called("mcp__tsumugi__ask_opener"),
            said(Role::Assistant, "Which one?"),
        ];
        assert!(!awaits_reply(&before));
    }

    #[test]
    fn a_question_to_the_opener_that_was_refused_leaves_the_turn_waiting_as_its_words_say() {
        let mut refused = called("mcp__tsumugi__ask_opener");
        refused.tool.as_mut().unwrap().failed = true;
        let messages = vec![
            say_user(),
            refused,
            said(Role::Assistant, "Asking you directly: which one?"),
        ];
        assert!(awaits_reply(&messages));
    }

    fn say_user() -> Message {
        said(Role::User, "go")
    }

    #[test]
    fn a_turn_the_user_has_not_yet_been_answered_in_waits_for_nothing() {
        assert!(!awaits_reply(&[said(Role::User, "Which one?")]));
        assert!(!awaits_reply(&[]));
    }
}
