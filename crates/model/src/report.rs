//! What a scheduled run said at its end, kept to be read on its own.
use serde::{Deserialize, Serialize};

use crate::Session;
use crate::conversation::{Message, Role};

/// The longest a report's words are kept, in bytes.
pub const MAX_REPORT: usize = 64 * 1024;
/// How many reports each project keeps.
pub const KEPT_REPORTS: usize = 20;

/// A report without its words, which are read one report at a time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Never given to another report of the host.
    pub id: u64,
    pub title: String,
    /// When it was written.
    pub at_ms: u64,
    /// The project it belongs to, by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The name of the bot that wrote it, as it was then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    /// The local issue it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    /// The code of the session that wrote it, which a session brought back
    /// keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Its place in the activity Catch Up acknowledges.
    pub sequence: u64,
    /// Whether Catch Up has yet to be acknowledged past it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
}

impl Report {
    /// The session that wrote it, while it is among `sessions`.
    pub fn written_in<'a>(&self, sessions: &'a [Session]) -> Option<&'a Session> {
        let code = self.session.as_deref()?;
        sessions
            .iter()
            .find(|s| s.code.as_ref().is_some_and(|own| own.as_str() == code))
    }
}

/// A report with its words, in Markdown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportRead {
    pub report: Report,
    pub body: String,
}

/// The words a turn ended with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub text: String,
    pub at_ms: Option<u64>,
    /// Whether they are the last thing written, rather than followed by a
    /// call or a thought of the same turn.
    pub last: bool,
}

/// The agent's own summary, which may come amid a turn and quote its prompts.
fn compacted(message: &Message) -> bool {
    message.incoming.as_ref().is_some_and(|i| i.compaction)
}

/// A prompt that can begin a new report, including a tick in a notice.
fn asked(message: &Message) -> bool {
    (message.incoming.is_some() && !compacted(message))
        || (message.role == Role::User && message.tool.is_none() && !message.thinking)
}

/// Whether `message` is words addressed to the user.
fn said(message: &Message) -> bool {
    message.role == Role::Assistant
        && message.tool.is_none()
        && !message.thinking
        && !message.text.trim().is_empty()
}

/// What the turn `messages` begin with ended with: the last words addressed
/// to the user before they spoke again. None for a turn that ended in an
/// error, or without words.
fn ended_with(turn: &[Message]) -> Option<Answer> {
    if turn.last()?.turn_error {
        return None;
    }
    let at = turn.iter().rposition(said)?;
    Some(Answer {
        text: turn[at].text.trim().to_owned(),
        at_ms: turn[at].at_ms,
        last: turn[at + 1..].iter().all(compacted),
    })
}

/// The words that ended the turn a tick began, handed over at `since_ms`
/// with `marker` in it. An agent whose conversation does not show the tick
/// as words said to it tells the turn by when it was written.
pub fn turn_answer(messages: &[Message], marker: &str, since_ms: u64) -> Option<Answer> {
    let since = |m: &Message| m.at_ms.is_none_or(|at| at >= since_ms);
    let start = messages
        .iter()
        .rposition(|m| {
            let prompt = m
                .incoming
                .as_ref()
                .filter(|s| s.kind == crate::conversation::incoming::Kind::Schedule)
                .and(m.tool.as_ref())
                .and_then(|t| t.output.as_deref())
                .unwrap_or(&m.text);
            asked(m) && prompt.contains(marker) && since(m)
        })
        .or_else(|| {
            messages
                .iter()
                .position(|m| m.at_ms.is_some_and(|at| at >= since_ms))
        })?;
    let turn = &messages[start..];
    let turn = &turn[turn.iter().position(|m| !asked(m))?..];
    let end = turn.iter().position(asked).unwrap_or(turn.len());
    ended_with(&turn[..end])
}

/// The fullest of the words the turns of `messages` ended with, the latest
/// among equals: a task asks whether to close after its report, and may add a
/// word once told to. `last` says whether the conversation now ends in words.
pub fn fullest_answer(messages: &[Message]) -> Option<Answer> {
    let last = ended_with(messages.rsplit(asked).next()?).is_some_and(|a| a.last);
    messages
        .split(asked)
        .filter_map(ended_with)
        .max_by_key(|answer| answer.text.len())
        .map(|answer| Answer { last, ..answer })
}

/// `text` as a report keeps it: whole, or cut on a character with a note.
pub fn kept_report(text: &str) -> String {
    const NOTE: &str = "\n\n*(This report was cut because it is longer than 64 KiB.)*";
    if text.len() <= MAX_REPORT {
        return text.to_owned();
    }
    let end = text.floor_char_boundary(MAX_REPORT - NOTE.len());
    format!("{}{NOTE}", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::Tool;

    fn message(role: Role, text: &str, at_ms: u64) -> Message {
        Message {
            role,
            text: text.into(),
            at_ms: Some(at_ms),
            thinking: false,
            narration: false,
            incoming: None,
            turn_error: false,
            tool: None,
        }
    }

    fn user(text: &str, at_ms: u64) -> Message {
        message(Role::User, text, at_ms)
    }

    fn agent(text: &str, at_ms: u64) -> Message {
        message(Role::Assistant, text, at_ms)
    }

    fn call(at_ms: u64) -> Message {
        Message {
            tool: Some(Tool {
                id: "1".into(),
                name: "shell".into(),
                summary: String::new(),
                input: String::new(),
                output: None,
                failed: false,
                lines: None,
            }),
            ..agent("", at_ms)
        }
    }

    const TICK: &str = "schedule: #3 ";

    fn text(answer: Option<Answer>) -> Option<String> {
        answer.map(|a| a.text)
    }

    #[test]
    fn a_home_chat_run_gives_the_last_words_of_its_own_turn_and_not_of_the_turns_around_it() {
        let shown = [
            user("schedule_tick\nschedule: #3 Brief", 10),
            agent("Yesterday's brief", 11),
            user("schedule_tick\nschedule: #3 Brief", 100),
            agent("Reading the news first", 101),
            call(102),
            agent("# Today\n\nAll well.", 103),
            user("Thanks", 110),
            agent("You are welcome, any time you like.", 111),
        ];
        assert_eq!(
            text(turn_answer(&shown, TICK, 90)).as_deref(),
            Some("# Today\n\nAll well.")
        );
        // An agent may be handed its tick without a word of it in its
        // conversation: the turn is then the one written since.
        let hidden: Vec<_> = shown
            .iter()
            .filter(|m| !m.text.contains(TICK))
            .cloned()
            .collect();
        assert_eq!(
            text(turn_answer(&hidden, TICK, 90)).as_deref(),
            Some("# Today\n\nAll well.")
        );
        assert_eq!(turn_answer(&shown[..2], TICK, 90), None);
        assert_eq!(turn_answer(&shown[..3], TICK, 90), None);
        assert!(!turn_answer(&shown[..5], TICK, 90).unwrap().last);
        assert!(turn_answer(&shown[..6], TICK, 90).unwrap().last);
    }

    #[test]
    fn incoming_schedule_keeps_its_answer_even_without_timestamps() {
        use crate::conversation::incoming::{parse, schedule};
        let tick = parse(
            &schedule("schedule_tick\nschedule: #3 Brief\n\nreport"),
            None,
        )
        .unwrap();
        assert_eq!(tick.tool.as_ref().unwrap().summary, "#3 Brief");
        let messages = [
            tick,
            agent("done", 1),
            parse(&schedule("other"), None).unwrap(),
            agent("later", 2),
        ];
        assert_eq!(
            text(turn_answer(&messages, "schedule: #3 ", 90)).as_deref(),
            Some("done")
        );
    }

    #[test]
    fn an_issue_run_gives_the_fullest_words_a_turn_ended_with() {
        let messages = [
            user("Research the market", 1),
            agent(
                "A long plan of how the market is to be looked at, in steps",
                2,
            ),
            call(3),
            agent("# The market\n\nIt went up a little.", 4),
            user("Close it", 5),
            agent("Closed.", 6),
        ];
        let answer = fullest_answer(&messages).unwrap();
        assert_eq!(answer.text, "# The market\n\nIt went up a little.");
        assert_eq!(answer.at_ms, Some(4));
        assert!(answer.last);
        assert!(!fullest_answer(&messages[..3]).unwrap().last);
    }

    #[test]
    fn a_failed_turn_and_a_turn_without_words_give_no_report() {
        let failed = Message {
            turn_error: true,
            ..agent("API error", 3)
        };
        let messages = [user(TICK, 1), agent("Looking", 2), failed];
        assert_eq!(turn_answer(&messages, TICK, 1), None);
        assert_eq!(fullest_answer(&messages), None);
        assert_eq!(fullest_answer(&[user("Go", 1), call(2)]), None);
        assert_eq!(fullest_answer(&[]), None);
    }

    #[test]
    fn a_long_report_is_cut_on_a_character_and_says_so() {
        assert_eq!(kept_report("短い"), "短い");
        let cut = kept_report(&"あ".repeat(MAX_REPORT));
        assert!(cut.len() <= MAX_REPORT);
        assert!(cut.starts_with("ああ"));
        assert!(cut.ends_with("64 KiB.)*"));
    }

    #[test]
    fn a_report_finds_its_session_by_the_code_a_restart_keeps() {
        let session = Session {
            code: Some("abcd".parse().unwrap()),
            ..Session::default()
        };
        let mut report = Report {
            id: 1,
            title: "Brief".into(),
            at_ms: 1,
            project: None,
            bot: None,
            issue: None,
            session: Some("abcd".into()),
            sequence: 1,
            unread: true,
        };
        let listed = [Session::default(), session];
        assert_eq!(report.written_in(&listed), Some(&listed[1]));
        report.session = None;
        assert_eq!(report.written_in(&listed), None);
    }
}
