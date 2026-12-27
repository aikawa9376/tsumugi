//! The human conversation, apart from the tools and instructions it ran with.

pub mod incoming;
pub mod reply;
pub mod runs;
pub mod tools;

use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    /// Of `thinking`, the summary of progress an agent wrote before a tool
    /// call, which is words to the user and not thought to fold away. Left
    /// out when false, so a peer that does not know it reads plain thinking.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub narration: bool,
    /// The text is the diagnostic that ended the turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_error: bool,
    /// Sender of a notice. Its tool holds the summary and the full body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incoming: Option<incoming::Incoming>,
    /// The tool the assistant called, when this message is that call rather
    /// than words: `text` is then empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<Tool>,
}

impl Message {
    /// Session references shown as inline code, including an incoming card's sender.
    pub fn quoted_codes(&self) -> impl Iterator<Item = crate::SessionCode> {
        let incoming = self.incoming.as_ref();
        let sender = incoming
            .and_then(|source| source.code.as_ref())
            .and_then(|code| code.parse().ok());
        let text = incoming
            .and(self.tool.as_ref())
            .and_then(|tool| tool.output.as_deref())
            .unwrap_or(&self.text);
        sender.into_iter().chain(crate::quoted_codes(text))
    }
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
    /// The lines an edit added and removed, counted from the whole of its
    /// input, when `input` was cut and so no longer holds them all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<Lines>,
}

/// The lines an edit added and removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lines {
    pub added: usize,
    pub removed: usize,
}

/// How much of a call's input or output is kept.
pub const KEPT: usize = 4000;

/// What a cut text ends with, on a line of its own.
pub const CUT: &str = "… cut";

/// `text` cut to [`KEPT`] characters, saying so when it was cut.
pub fn kept(text: &str) -> String {
    match text.char_indices().nth(KEPT) {
        Some((end, _)) => format!("{}\n{CUT}", &text[..end]),
        None => text.to_string(),
    }
}

/// The input of call `name` as it is kept, and the lines it edits when it
/// was cut. A question's input is read back whole as JSON. Any other object
/// stays JSON: each string in it is cut alone, not the text through its
/// middle, so what reads an edit out of it still can; the lines the edit
/// changed are counted before the cut, as the cut text holds a part of them.
pub fn given(name: &str, input: &Value) -> (String, Option<Lines>) {
    if asks(name) && !input.is_string() {
        return (input.to_string(), None);
    }
    let whole = match input {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    };
    let short = match input {
        Value::String(s) => kept(s),
        Value::Null => return (whole, None),
        other => match cut_strings(other) {
            Some(cut) => serde_json::to_string_pretty(&cut).unwrap_or_default(),
            None => return (whole, None),
        },
    };
    if short == whole {
        return (whole, None);
    }
    let lines = tools::edit(&Tool {
        id: String::new(),
        name: name.into(),
        summary: String::new(),
        input: whole,
        output: None,
        failed: false,
        lines: None,
    })
    .map(|changes| tools::counts(&changes))
    .map(|(added, removed)| Lines { added, removed });
    (short, lines)
}

/// `value` with each string in it cut by [`kept`], when any was cut.
fn cut_strings(value: &Value) -> Option<Value> {
    match value {
        Value::String(s) => (s.chars().nth(KEPT).is_some()).then(|| Value::String(kept(s))),
        Value::Array(items) => {
            let cut: Vec<Option<Value>> = items.iter().map(cut_strings).collect();
            cut.iter().any(Option::is_some).then(|| {
                Value::Array(
                    cut.into_iter()
                        .zip(items)
                        .map(|(cut, item)| cut.unwrap_or_else(|| item.clone()))
                        .collect(),
                )
            })
        }
        Value::Object(map) => {
            let cut: Vec<Option<Value>> = map.values().map(cut_strings).collect();
            cut.iter().any(Option::is_some).then(|| {
                Value::Object(
                    map.iter()
                        .zip(cut)
                        .map(|((key, item), cut)| {
                            (key.clone(), cut.unwrap_or_else(|| item.clone()))
                        })
                        .collect(),
                )
            })
        }
        _ => None,
    }
}

/// A question the assistant asked the user, with the options it offered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// The agent's key for the question, which its answer is found by, when
    /// it gives one.
    pub id: String,
    pub header: String,
    pub text: String,
    /// Each option's label and what it means.
    pub options: Vec<(String, String)>,
    pub multiple: bool,
}

impl Question {
    /// The labels `answer` picked, and the words the user wrote themselves.
    /// An agent records both as one text joined by `, `, the words last, so
    /// labels are taken off its front, the longest that fits first as one may
    /// hold a comma itself, until what is left is no label.
    pub fn split_answer(&self, answer: &str) -> (Vec<String>, Option<String>) {
        let most = if self.multiple { self.options.len() } else { 1 };
        let mut picked: Vec<String> = Vec::new();
        let mut rest = answer;
        while picked.len() < most {
            let taken = self
                .options
                .iter()
                .map(|(label, _)| label)
                .filter(|label| !label.is_empty() && !picked.contains(label))
                .filter_map(|label| {
                    let after = rest.strip_prefix(label.as_str())?;
                    let after = if after.is_empty() {
                        after
                    } else {
                        after.strip_prefix(", ")?
                    };
                    Some((label, after))
                })
                .max_by_key(|(label, _)| label.len());
            let Some((label, after)) = taken else {
                break;
            };
            picked.push(label.clone());
            rest = after;
        }
        let own = (!rest.trim().is_empty()).then(|| rest.to_string());
        (picked, own)
    }
}

/// Whether a tool called `name` asks the user questions: Claude Code's,
/// Codex's, Antigravity's and OpenCode's each name theirs, and a namespace
/// before the name is left out.
pub fn asks(name: &str) -> bool {
    let name = name.rsplit('.').next().unwrap_or(name);
    [
        "askuserquestion",
        "request_user_input",
        "ask_question",
        "question",
    ]
    .iter()
    .any(|known| name.eq_ignore_ascii_case(known))
}

impl Tool {
    /// The questions a call asked the user, when it asked them. Each agent
    /// words them its own way: its options are labels alone or labels with
    /// what they mean, and what allows several is named differently.
    pub fn questions(&self) -> Option<Vec<Question>> {
        if !asks(&self.name) {
            return None;
        }
        let input: serde_json::Value = serde_json::from_str(&self.input).ok()?;
        let text = |v: &serde_json::Value, k: &str| {
            v.get(k)
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let option = |o: &serde_json::Value| match o.as_str() {
            Some(label) => (label.to_string(), String::new()),
            None => (text(o, "label"), text(o, "description")),
        };
        let asked: Vec<Question> = input
            .get("questions")
            .and_then(serde_json::Value::as_array)?
            .iter()
            .map(|q| Question {
                id: text(q, "id"),
                header: text(q, "header"),
                text: text(q, "question"),
                options: q
                    .get("options")
                    .and_then(serde_json::Value::as_array)
                    .map(|o| o.iter().map(option).collect())
                    .unwrap_or_default(),
                multiple: ["multiSelect", "is_multi_select", "multiple"]
                    .iter()
                    .any(|key| q.get(key).and_then(serde_json::Value::as_bool) == Some(true)),
            })
            .collect();
        (!asked.is_empty()).then_some(asked)
    }

    /// Whether the call asked questions and has no answer yet.
    pub fn asks_still(&self) -> bool {
        self.output.is_none() && !self.failed && self.questions().is_some()
    }

    /// The answer given to each question the call asked, in their order: the
    /// options chosen joined by `, `, or the user's own words. None for a
    /// question no answer was recorded to.
    pub fn answered(&self) -> Vec<Option<String>> {
        let questions = self.questions().unwrap_or_default();
        let output = self.output.as_deref().unwrap_or_default();
        let name = self.name.rsplit('.').next().unwrap_or_default();
        if let Some(by_id) = coded_answers(output) {
            questions
                .iter()
                .map(|q| by_id.iter().find(|(id, _)| *id == q.id))
                .map(|found| found.map(|(_, answer)| answer.clone()))
                .collect()
        } else if name.eq_ignore_ascii_case("ask_question")
            && let Some(numbered) = numbered_answers(output)
        {
            (1..=questions.len())
                .map(|n| {
                    numbered
                        .iter()
                        .find(|(at, _)| *at == n)
                        .map(|(_, answer)| answer.clone())
                })
                .collect()
        } else {
            let quoted = quoted_answers(output, &questions);
            questions
                .iter()
                .map(|q| {
                    quoted
                        .iter()
                        .find(|(text, answer)| {
                            *text == q.text
                                && !(name.eq_ignore_ascii_case("question")
                                    && answer == "Unanswered")
                        })
                        .map(|(_, answer)| answer.clone())
                })
                .collect()
        }
    }

    /// Whether the call came back with no answer to any of its questions:
    /// the user turned them away, or the agent could not ask them.
    pub fn dismissed(&self) -> bool {
        self.failed || (self.output.is_some() && self.answered().iter().all(Option::is_none))
    }
}

/// The answers Codex records, `{"answers":{id:{"answers":[…]}}}`, by the id
/// of the question each answers.
fn coded_answers(output: &str) -> Option<Vec<(String, String)>> {
    let value: serde_json::Value = serde_json::from_str(output).ok()?;
    let given = value.get("answers")?.as_object()?;
    Some(
        given
            .iter()
            .map(|(id, answer)| {
                let chosen: Vec<&str> = answer
                    .get("answers")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(serde_json::Value::as_str)
                    .collect();
                (id.clone(), chosen.join(", "))
            })
            .filter(|(_, answer)| !answer.is_empty())
            .collect(),
    )
}

/// What Antigravity records for a question the user skipped.
const SKIPPED: &str = "User Skipped";

/// The answers Antigravity records, one line `A1: …` for each question, by
/// the number of the question each answers.
fn numbered_answers(output: &str) -> Option<Vec<(usize, String)>> {
    let mut found: Vec<(usize, String)> = Vec::new();
    for line in output.lines() {
        let numbered = line
            .strip_prefix('A')
            .and_then(|rest| rest.split_once(": "))
            .and_then(|(number, answer)| Some((number.parse().ok()?, answer)));
        match (numbered, found.last_mut()) {
            (Some((number, answer)), _) => found.push((number, answer.trim().to_string())),
            // Words written over several lines continue the answer before.
            (None, Some((_, answer))) => {
                answer.push('\n');
                answer.push_str(line);
            }
            (None, None) => {}
        }
    }
    // Escape on a question records it as skipped, which is no answer.
    found.retain(|(_, answer)| answer != SKIPPED);
    (!found.is_empty()).then_some(found)
}

/// The answers Claude Code and OpenCode record, each as `"question"="answer"`
/// among other words, by the text of each question in `asked` it answers.
/// Neither escapes a quotation mark in the question or the answer, so an
/// answer is not ended at the first one: it runs up to the next question
/// asked that is answered, and ends at the last quotation mark before it, or
/// before the preview or notes Claude Code puts beside an answer.
fn quoted_answers<'a>(output: &str, asked: &'a [Question]) -> Vec<(&'a str, String)> {
    let mut found: Vec<(usize, usize, &str)> = asked
        .iter()
        .filter_map(|q| {
            let opening = format!("\"{}\"=\"", q.text);
            let at = output.find(&opening)?;
            Some((at, at + opening.len(), q.text.as_str()))
        })
        .collect();
    found.sort_unstable();
    found.dedup_by_key(|(at, _, _)| *at);
    found
        .iter()
        .enumerate()
        .filter_map(|(n, &(_, from, text))| {
            let to = found.get(n + 1).map_or(output.len(), |&(at, _, _)| at);
            let given = &output[from..to.max(from)];
            let close = ["\" selected preview:", "\" user notes:"]
                .iter()
                .filter_map(|beside| given.find(beside))
                .min()
                .or_else(|| given.rfind('"'))?;
            Some((text, given[..close].to_string()))
        })
        .collect()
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
            lines: None,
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
            incoming: None,
            turn_error: false,
            narration: false,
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
            incoming: None,
            turn_error: false,
            narration: false,
            tool: None,
        });
        assert_eq!(asking_now(&messages), None);
    }

    fn named(name: &str, input: &str, output: Option<&str>) -> Tool {
        Tool {
            name: name.into(),
            output: output.map(str::to_string),
            ..asking(input)
        }
    }

    #[test]
    fn every_agent_s_question_tool_reads_as_the_same_questions() {
        let codex = named(
            "request_user_input",
            r#"{"questions":[{"header":"Way","id":"way","question":"Which way?",
            "options":[{"label":"Fast","description":"quick"},{"label":"Slow","description":""}]}]}"#,
            None,
        )
        .questions()
        .unwrap();
        assert_eq!(codex[0].id, "way");
        assert_eq!(codex[0].text, "Which way?");
        assert_eq!(codex[0].options[0], ("Fast".into(), "quick".into()));
        assert!(!codex[0].multiple);

        // Antigravity offers plain strings and says `is_multi_select`.
        let agy = named(
            "ask_question",
            r#"{"questions":[{"is_multi_select":true,"question":"Which?","options":["A","B"]}]}"#,
            None,
        )
        .questions()
        .unwrap();
        assert_eq!(agy[0].text, "Which?");
        assert_eq!(agy[0].header, "");
        assert!(agy[0].multiple);
        assert_eq!(
            agy[0].options,
            [("A".into(), String::new()), ("B".into(), String::new())]
        );

        // OpenCode says `multiple`.
        let opencode = named(
            "question",
            r#"{"questions":[{"header":"H","multiple":true,"question":"Which?","options":[{"label":"A","description":"a"}]}]}"#,
            None,
        )
        .questions()
        .unwrap();
        assert!(opencode[0].multiple);
        assert_eq!(opencode[0].options[0], ("A".into(), "a".into()));
    }

    #[test]
    fn a_tool_that_asks_is_known_by_its_name_whatever_namespace_calls_it() {
        for name in [
            "AskUserQuestion",
            "request_user_input",
            "ask_question",
            "question",
        ] {
            assert!(asks(name), "{name}");
        }
        assert!(asks("functions.request_user_input"));
        assert!(!asks("Bash") && !asks("update_plan"));
    }

    #[test]
    fn the_calls_of_pi_and_cursor_are_never_drawn_as_a_question() {
        // Pi's example extension asks one question of its own and not a list,
        // and Cursor records its call and no more.
        let pi = named(
            "question",
            r#"{"question":"Which?","options":[{"label":"A"}]}"#,
            None,
        );
        assert!(pi.questions().is_none() && !pi.asks_still());
        let cursor = named("AskQuestion", r#"{"questions":[{"question":"?"}]}"#, None);
        assert!(cursor.questions().is_none() && !cursor.asks_still());
    }

    #[test]
    fn claude_code_answers_are_read_by_the_question_they_answer() {
        let tool = named(
            "AskUserQuestion",
            r#"{"questions":[{"question":"A?"},{"question":"B?"},{"question":"C?"}]}"#,
            Some(r#"User has answered: "A?"="x", "B?"="y, z". Go on."#),
        );
        assert_eq!(
            tool.answered(),
            [Some("x".into()), Some("y, z".into()), None]
        );
    }

    #[test]
    fn opencode_leaves_a_question_it_got_no_answer_to_unanswered() {
        let tool = named(
            "question",
            r#"{"questions":[{"question":"A?"},{"question":"B?"}]}"#,
            Some(r#"User has answered your questions: "A?"="x", "B?"="Unanswered". Go on."#),
        );
        assert_eq!(tool.answered(), [Some("x".into()), None]);
        assert!(!tool.dismissed());
    }

    /// A call of Claude Code's question tool asking `questions`, which
    /// returned `answered` set between the words Claude Code puts around it.
    fn claude_asked(questions: &[(&str, &[&str], bool)], answered: &str) -> Tool {
        let questions: Vec<Value> = questions
            .iter()
            .map(|(text, options, multiple)| {
                serde_json::json!({
                    "question": text,
                    "header": "H",
                    "multiSelect": multiple,
                    "options": options
                        .iter()
                        .map(|label| serde_json::json!({ "label": label }))
                        .collect::<Vec<_>>(),
                })
            })
            .collect();
        named(
            "AskUserQuestion",
            &serde_json::json!({ "questions": questions }).to_string(),
            Some(&format!(
                "Your questions have been answered: {answered}. \
                 You can now continue with these answers in mind."
            )),
        )
    }

    #[test]
    fn unanswered_is_a_real_claude_answer() {
        let tool = claude_asked(&[("Status?", &[], false)], r#""Status?"="Unanswered""#);
        assert_eq!(tool.answered(), [Some("Unanswered".into())]);
        assert!(!tool.dismissed());
    }

    #[test]
    fn quoted_answers_keep_lines_that_look_like_numbered_answers() {
        let text = "Use these labels:\nA1: apples\nA2: pears";
        let tool = claude_asked(
            &[("Labels?", &[], false)],
            &format!(r#""Labels?"="{text}""#),
        );
        assert_eq!(tool.answered(), [Some(text.to_owned())]);
    }

    #[test]
    fn an_answer_holding_quotation_marks_is_read_back_whole() {
        for answer in [
            r#"call it "teal""#,
            r#"say "a", "b" and "c""#,
            r#"ends with a quote""#,
            r#"""#,
            r#""="x""#,
        ] {
            let tool = claude_asked(
                &[("Which?", &[], false)],
                &format!(r#""Which?"="{answer}""#),
            );
            assert_eq!(tool.answered(), [Some(answer.to_string())], "{answer}");
        }
    }

    #[test]
    fn a_question_holding_quotation_marks_is_read_back_the_answer_given_to_it() {
        for asked in [
            r#"The list says "not started". Merge?"#,
            r#"Is "a"="b" right?"#,
            r#""Quoted""#,
        ] {
            let tool = claude_asked(
                &[(asked, &["Merge", "Wait"], false)],
                &format!(r#""{asked}"="Merge""#),
            );
            assert_eq!(tool.answered(), [Some("Merge".into())], "{asked}");
        }
    }

    #[test]
    fn answers_to_several_questions_each_holding_quotation_marks_stay_apart() {
        let tool = claude_asked(
            &[
                (r#"A "one"?"#, &[], false),
                (r#"B "two"?"#, &[], false),
                ("C?", &[], false),
            ],
            r#""B "two"?"="say "y", then", "A "one"?"="x", "y"""#,
        );
        assert_eq!(
            tool.answered(),
            [
                Some(r#"x", "y""#.into()),
                Some(r#"say "y", then"#.into()),
                None
            ]
        );
    }

    #[test]
    fn own_words_holding_quotation_marks_go_beside_the_options_picked() {
        let tool = claude_asked(
            &[("Which?", &["Red", "Blue"], true)],
            r#""Which?"="Red, Blue, but "navy" blue""#,
        );
        let question = &tool.questions().unwrap()[0];
        let answer = tool.answered()[0].clone().unwrap();
        assert_eq!(
            question.split_answer(&answer),
            (
                vec!["Red".to_string(), "Blue".to_string()],
                Some(r#"but "navy" blue"#.to_string())
            )
        );
    }

    #[test]
    fn a_preview_or_notes_claude_code_puts_beside_an_answer_are_no_part_of_it() {
        let tool = claude_asked(
            &[("Look?", &["Dark", "Light"], false), ("Why?", &[], false)],
            concat!(
                r#""Look?"="Dark" selected preview:"#,
                "\n┌──┐\n│\"x\"│\n└──┘\n",
                r#" a dark tree, "Why?"="it is "calm"" user notes: see "above""#,
            ),
        );
        assert_eq!(
            tool.answered(),
            [Some("Dark".into()), Some(r#"it is "calm""#.into())]
        );
    }

    #[test]
    fn each_wording_claude_code_and_opencode_put_around_answers_is_read() {
        let ask = r#"{"questions":[{"question":"A?"},{"question":"B?"}]}"#;
        for output in [
            r#"Your questions have been answered: "A?"="x "1"", "B?"="y". You can now continue with these answers in mind."#,
            r#"The user answered: "A?"="x "1"", "B?"="y". Read the answers carefully — they may request clarification, changes, or that you not proceed — and follow what they actually say."#,
            r#"User has answered your questions: "A?"="x "1"", "B?"="y". You can now continue with the user's answers in mind."#,
        ] {
            let tool = named("AskUserQuestion", ask, Some(output));
            assert_eq!(
                tool.answered(),
                [Some(r#"x "1""#.into()), Some("y".into())],
                "{output}"
            );
        }
        let none = named(
            "AskUserQuestion",
            ask,
            Some("The user did not answer the questions."),
        );
        assert_eq!(none.answered(), [None, None]);
        assert!(none.dismissed());
    }

    #[test]
    fn codex_answers_are_read_by_the_id_of_the_question_they_answer() {
        let tool = named(
            "request_user_input",
            r#"{"questions":[{"id":"a","question":"A?"},{"id":"b","question":"B?"},{"id":"c","question":"C?"}]}"#,
            Some(r#"{"answers":{"b":{"answers":["x","own words"]},"a":{"answers":["y"]}}}"#),
        );
        assert_eq!(
            tool.answered(),
            [Some("y".into()), Some("x, own words".into()), None]
        );
        assert!(!tool.dismissed());
    }

    #[test]
    fn antigravity_answers_are_read_by_the_number_of_the_question() {
        let tool = named(
            "ask_question",
            r#"{"questions":[{"question":"A?","options":["x"]},{"question":"B?","options":["y"]}]}"#,
            Some(
                "Created At: 2026-12-08T14:01:17+09:00\nDuration: 30s\nA1: x\nA2: (Recommended) y: z",
            ),
        );
        assert_eq!(
            tool.answered(),
            [Some("x".into()), Some("(Recommended) y: z".into())]
        );
    }

    #[test]
    fn an_antigravity_answer_written_over_several_lines_or_skipped_is_read_as_it_was() {
        let tool = |output: &str| {
            named(
                "ask_question",
                r#"{"questions":[{"question":"A?","options":["x"]},{"question":"B?","options":["y"]}]}"#,
                Some(output),
            )
        };
        let own = tool("Duration: 30s\nA1: kiwi\nfruit\nA2: y");
        assert_eq!(
            own.answered(),
            [Some("kiwi\nfruit".into()), Some("y".into())]
        );
        // Escape on a question records that the user skipped it.
        let skipped = tool("Duration: 30s\nA1: x\nA2: User Skipped");
        assert_eq!(skipped.answered(), [Some("x".into()), None]);
        assert!(!skipped.dismissed());
        assert!(tool("A1: User Skipped\nA2: User Skipped").dismissed());
    }

    fn split(multiple: bool, options: &[&str], answer: &str) -> (Vec<String>, Option<String>) {
        let question = Question {
            id: String::new(),
            header: String::new(),
            text: String::new(),
            options: options
                .iter()
                .map(|label| (label.to_string(), String::new()))
                .collect(),
            multiple,
        };
        question.split_answer(answer)
    }

    fn parts(picked: &[&str], own: Option<&str>) -> (Vec<String>, Option<String>) {
        (
            picked.iter().map(|label| label.to_string()).collect(),
            own.map(str::to_string),
        )
    }

    #[test]
    fn an_answer_of_options_alone_picks_them_in_any_order_and_has_no_own_words() {
        let options = ["Fast", "Slow", "Fast lane"];
        assert_eq!(split(false, &options, "Slow"), parts(&["Slow"], None));
        assert_eq!(
            split(true, &options, "Fast lane, Fast"),
            parts(&["Fast lane", "Fast"], None)
        );
        assert_eq!(split(true, &options, ""), parts(&[], None));
    }

    #[test]
    fn an_answer_of_own_words_alone_is_kept_as_it_was_written() {
        let options = ["Fast", "Slow", ""];
        for own in [
            "Neither",
            "Faster",
            "neither, really\nask, again",
            "not Fast, Slow",
            ", Fast",
        ] {
            assert_eq!(split(true, &options, own), parts(&[], Some(own)));
            assert_eq!(split(false, &options, own), parts(&[], Some(own)));
        }
        assert_eq!(split(false, &[], "teal"), parts(&[], Some("teal")));
    }

    #[test]
    fn own_words_beside_the_options_picked_are_told_apart_from_them() {
        let options = [
            "PC画面のデザイン詰めの続き",
            "AndroidのデザインをPCにそろえる",
            "不安定なテストの掃除",
            "重さの残りとwiki更新",
        ];
        let answer = format!(
            "{}, 4の計測はやらなくていいです\nwikiだけで",
            options.join(", ")
        );
        assert_eq!(
            split(true, &options, &answer),
            parts(&options, Some("4の計測はやらなくていいです\nwikiだけで"))
        );
        // An option named again in the words is part of the words.
        assert_eq!(
            split(true, &["A", "B"], "A, A, then B, B"),
            parts(&["A"], Some("A, then B, B"))
        );
        // Codex puts a note beside the one option a question takes.
        assert_eq!(
            split(false, &["A", "B"], "A, B, or so"),
            parts(&["A"], Some("B, or so"))
        );
    }

    #[test]
    fn an_option_whose_label_holds_a_comma_is_picked_whole() {
        let options = ["Red", "Red, green", "Blue"];
        assert_eq!(
            split(true, &options, "Red, green, Blue, a, b"),
            parts(&["Red, green", "Blue"], Some("a, b"))
        );
        assert_eq!(
            split(false, &options, "Red, green"),
            parts(&["Red, green"], None)
        );
    }

    #[test]
    fn a_question_that_came_back_with_no_answer_is_dismissed() {
        let ask = r#"{"questions":[{"id":"a","question":"A?"}]}"#;
        let tool = |output: Option<&str>| named("request_user_input", ask, output);
        assert!(!tool(None).dismissed());
        assert!(tool(Some(r#"{"answers":{}}"#)).dismissed());
        assert!(tool(Some("request_user_input is unavailable in Default mode")).dismissed());
        let mut failed = tool(None);
        failed.failed = true;
        assert!(failed.dismissed());
    }

    #[test]
    fn a_question_is_asked_whole_however_long_it_is() {
        let long = "x".repeat(KEPT * 2);
        let input = format!(r#"{{"questions":[{{"question":"{long}"}}]}}"#);
        let tool = named("question", &input, Some(&format!(r#""{long}"="{long}""#)));
        assert_eq!(tool.questions().unwrap()[0].text, long);
        assert_eq!(tool.answered(), [Some(long)]);
    }
}
