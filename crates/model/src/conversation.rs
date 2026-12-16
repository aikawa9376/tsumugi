//! The human conversation, apart from the tools and instructions it ran with.

pub mod reply;
pub mod runs;
pub mod tools;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub text: String,
    pub at_ms: Option<u64>,
    /// The provider recorded thinking rather than text addressed to the user.
    pub thinking: bool,
    /// The tool the assistant called, when this message is that call rather
    /// than words: `text` is then empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<Tool>,
}

/// One tool call and what it returned, as the provider recorded them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tool {
    /// The provider's id for the call, which its result is found by.
    pub id: String,
    pub name: String,
    /// The call in one line: the command run, the file touched.
    pub summary: String,
    /// What the call was given, as far as is worth reading.
    pub input: String,
    /// What it returned, once it did.
    pub output: Option<String>,
    pub failed: bool,
}

/// How much of a call's input or output is kept.
pub const KEPT: usize = 4000;

/// `text` cut to [`KEPT`] characters, saying so when it was cut.
pub fn kept(text: &str) -> String {
    match text.char_indices().nth(KEPT) {
        Some((end, _)) => format!("{}\n… cut", &text[..end]),
        None => text.to_string(),
    }
}

/// A question the assistant asked the user, with the options it offered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub header: String,
    pub text: String,
    /// Each option's label and what it means.
    pub options: Vec<(String, String)>,
    pub multiple: bool,
}

impl Tool {
    /// The questions a call asked the user, when it asked them.
    pub fn questions(&self) -> Option<Vec<Question>> {
        if !self.name.eq_ignore_ascii_case("AskUserQuestion") {
            return None;
        }
        let input: serde_json::Value = serde_json::from_str(&self.input).ok()?;
        let text = |v: &serde_json::Value, k: &str| {
            v.get(k)
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let asked: Vec<Question> = input
            .get("questions")
            .and_then(serde_json::Value::as_array)?
            .iter()
            .map(|q| Question {
                header: text(q, "header"),
                text: text(q, "question"),
                options: q
                    .get("options")
                    .and_then(serde_json::Value::as_array)
                    .map(|o| {
                        o.iter()
                            .map(|o| (text(o, "label"), text(o, "description")))
                            .collect()
                    })
                    .unwrap_or_default(),
                multiple: q
                    .get("multiSelect")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false),
            })
            .collect();
        (!asked.is_empty()).then_some(asked)
    }

    /// Whether the call asked questions and has no answer yet.
    pub fn asks_still(&self) -> bool {
        self.output.is_none() && !self.failed && self.questions().is_some()
    }
}

/// The question still asked among the calls a conversation ends with: an
/// agent may call other tools beside its question in the same turn, and
/// those calls may come after it.
pub fn asking_now(messages: &[Message]) -> Option<&Tool> {
    messages
        .iter()
        .rev()
        .map_while(|m| m.tool.as_ref())
        .find(|t| t.asks_still())
}

/// The answers the user gave, each to its question, as Claude Code records
/// them: `"question"="answer"`.
pub fn answers(output: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = output;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find("\"=\"") else {
            break;
        };
        let question = &after[..end];
        let tail = &after[end + 3..];
        let Some(close) = tail.find('"') else {
            break;
        };
        out.push((question.to_string(), tail[..close].to_string()));
        rest = &tail[close + 1..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asking(input: &str) -> Tool {
        Tool {
            id: "q".into(),
            name: "AskUserQuestion".into(),
            summary: String::new(),
            input: input.into(),
            output: None,
            failed: false,
        }
    }

    #[test]
    fn a_call_to_ask_the_user_lists_its_questions_with_their_options() {
        let tool = asking(
            r#"{"questions":[{"header":"Way","question":"Which way?","multiSelect":true,
            "options":[{"label":"Fast","description":"quick"},{"label":"Slow"}]}]}"#,
        );
        let asked = tool.questions().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].text, "Which way?");
        assert!(asked[0].multiple);
        assert_eq!(
            asked[0].options,
            [
                ("Fast".to_string(), "quick".to_string()),
                ("Slow".to_string(), String::new())
            ]
        );
    }

    #[test]
    fn no_other_call_and_no_unreadable_input_asks_anything() {
        let mut other = asking(r#"{"questions":[{"question":"?"}]}"#);
        other.name = "Bash".into();
        assert!(other.questions().is_none());
        assert!(asking("{cut").questions().is_none());
        assert!(asking(r#"{"questions":[]}"#).questions().is_none());
    }

    #[test]
    fn a_question_asks_still_until_it_is_answered_or_dismissed() {
        let mut tool = asking(r#"{"questions":[{"question":"?"}]}"#);
        assert!(tool.asks_still());
        tool.output = Some(r#""?"="yes""#.into());
        assert!(!tool.asks_still());
        tool.output = None;
        tool.failed = true;
        assert!(!tool.asks_still());
    }

    #[test]
    fn a_question_is_still_asked_with_other_calls_after_it_but_not_after_words() {
        let call = |tool: Tool| Message {
            role: Role::Assistant,
            text: String::new(),
            at_ms: None,
            thinking: false,
            tool: Some(tool),
        };
        let question = asking(r#"{"questions":[{"question":"?"}]}"#);
        let mut other = asking("{}");
        other.name = "await_reply".into();
        let mut messages = vec![call(question.clone()), call(other)];
        assert_eq!(asking_now(&messages), Some(&question));
        messages.push(Message {
            role: Role::Assistant,
            text: "done".into(),
            at_ms: None,
            thinking: false,
            tool: None,
        });
        assert_eq!(asking_now(&messages), None);
    }

    #[test]
    fn the_answers_are_read_back_by_the_question_they_answer() {
        assert_eq!(
            answers(r#"User has answered: "A?"="x", "B?"="y, z". Go on."#),
            [
                ("A?".to_string(), "x".to_string()),
                ("B?".to_string(), "y, z".to_string())
            ]
        );
    }
}
