//! Confirm the specific Codex view that holds the keys. Only the rate-limit
//! picker can supply the question itself.

use serde::Deserialize;
use tsumugi_model::{Agent, State, Wait, conversation::Tool};
use tsumugi_protocol::ChoiceQuestion;

use super::{Active, Live, Source, option};

const RATE_TITLE: &str = "Approaching rate limits";
const RATE_FOOTER: &str = "enter select · esc back";
const OTHER: &str = "None of the above";
const OTHER_ABOUT: &str = "Optionally, add details in notes (tab)";

pub(super) fn find(tool: Option<&Tool>, screen: &[String]) -> Option<Live> {
    let adapter = tsumugi_agents::adapter(Agent::Codex);
    let judged = adapter.judge_state(screen);
    if judged.value != Some(State::Waiting(Wait::Input)) || !adapter.dialog_open(screen) {
        return None;
    }
    let end = screen.iter().rposition(|line| !line.trim().is_empty())?;
    let footer = screen[end].trim();
    let region = &screen[..end];
    match judged.verdict.rule.as_str() {
        "codex.question_below_composer" => structured(tool?, screen),
        "codex.dialog_below_composer" if footer == RATE_FOOTER => {
            // The state rule identifies the selected numbered row as its
            // composer. The popup must enclose that row in the terminal tail.
            let selected = judged
                .verdict
                .evidence
                .iter()
                .find(|row| row.text.trim_start().starts_with('›'))?
                .row;
            let title = region.iter().rposition(|line| line.trim() == RATE_TITLE)?;
            (title < selected).then_some(())?;
            rate_limit(&region[title + 1..])
        }
        _ => None,
    }
}

fn rate_limit(region: &[String]) -> Option<Live> {
    let (question, options) = question_and_rows(region)?;
    let [switch, keep, never] = options.as_slice() else {
        return None;
    };
    let (label, about) = switch.text.split_once("  ")?;
    let model = label.strip_prefix("Switch to ")?;
    if model.is_empty()
        || !model
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        || question != format!("Switch to {model} for lower credit usage?")
        || about.trim().is_empty()
        || keep.text != "Keep current model"
    {
        return None;
    }
    let (never, description) = never.text.split_once("  ")?;
    if never != "Keep current model (never show again)"
        || description.trim() != "Hide future rate limit reminders about switching models"
    {
        return None;
    }
    Some(Live {
        active: Active {
            source: Source::CodexRateLimit,
            questions: vec![ChoiceQuestion {
                header: RATE_TITLE.into(),
                text: question,
                options: vec![
                    option(label, about.trim()),
                    option(&keep.text, ""),
                    option(never, description.trim()),
                ],
                multiple: false,
                allows_own: false,
            }],
        },
        selected: None,
    })
}

#[derive(Deserialize)]
struct Request {
    questions: Vec<Question>,
}

#[derive(Deserialize)]
struct Question {
    header: String,
    question: String,
    options: Vec<Label>,
}

#[derive(Deserialize)]
struct Label {
    label: String,
    description: String,
}

fn structured(tool: &Tool, screen: &[String]) -> Option<Live> {
    if tool.name != "request_user_input" {
        return None;
    }
    let Request { questions } = serde_json::from_str(&tool.input).ok()?;
    if !(1..=3).contains(&questions.len()) {
        return None;
    }
    let questions = questions
        .into_iter()
        .map(|question| {
            if !(1..=8).contains(&question.options.len())
                || question
                    .options
                    .iter()
                    .any(|option| option.label.trim().is_empty())
            {
                return None;
            }
            Some(ChoiceQuestion {
                header: question.header,
                text: question.question,
                options: question
                    .options
                    .into_iter()
                    .map(|label| option(&label.label, &label.description))
                    .collect(),
                multiple: false,
                // The built-in tool enables the extra row for all its questions.
                allows_own: true,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let selected = page(&questions, 0, screen)?;
    Some(Live {
        active: Active {
            source: Source::CodexCall(tool.id.clone()),
            questions,
        },
        selected: Some(selected),
    })
}

pub(super) fn page(questions: &[ChoiceQuestion], at: usize, screen: &[String]) -> Option<u8> {
    let adapter = tsumugi_agents::adapter(Agent::Codex);
    let judged = adapter.judge_state(screen);
    if judged.verdict.rule != "codex.question_below_composer"
        || judged.value != Some(State::Waiting(Wait::Input))
        || !adapter.dialog_open(screen)
    {
        return None;
    }
    let question = questions.get(at)?;
    let total = questions.len();
    let end = screen.iter().rposition(|line| !line.trim().is_empty())?;
    let action = if total > 1 && at + 1 == total {
        "all"
    } else {
        "answer"
    };
    let navigation = if total > 1 {
        " | ←/→ to navigate questions"
    } else {
        ""
    };
    let footer =
        format!("tab to add notes | enter to submit {action}{navigation} | esc to interrupt");
    if screen[end].trim() != footer {
        return None;
    }
    let heading = format!("Question {}/{total} ({} unanswered)", at + 1, total - at);
    let region = &screen[..end];
    let header = region.iter().rposition(|line| line.trim() == heading)?;
    let (text, rows) = question_and_rows(&region[header + 1..])?;
    let (other, rows) = rows.split_last()?;
    if text != words(&question.text)
        || rows.len() != question.options.len()
        || words(&other.text) != format!("{OTHER} {OTHER_ABOUT}")
    {
        return None;
    }
    for (row, option) in rows.iter().zip(&question.options) {
        if words(&row.text) != words(&format!("{} {}", option.label, option.about)) {
            return None;
        }
    }
    let selected = rows
        .iter()
        .position(|row| row.selected)
        .unwrap_or(rows.len());
    u8::try_from(selected + 1).ok()
}

struct Row {
    selected: bool,
    text: String,
}

/// The question and numbered rows must be complete between the view's own
/// heading and footer. Only more deeply indented lines can continue a row.
fn question_and_rows(region: &[String]) -> Option<(String, Vec<Row>)> {
    let gap = region.iter().position(|line| line.trim().is_empty())?;
    let question = words(&region[..gap].join(" "));
    if question.is_empty() {
        return None;
    }
    let lines = &region[gap..];
    let first = lines.iter().position(|line| !line.trim().is_empty())?;
    let last = lines.iter().rposition(|line| !line.trim().is_empty())?;
    let mut rows: Vec<Row> = Vec::new();
    let mut indent = 0;
    for line in &lines[first..=last] {
        let left = line.trim_start();
        let selected = left.starts_with("› ");
        let text = left.strip_prefix("› ").unwrap_or(left);
        if let Some((number, text)) = text.split_once(". ")
            && let Ok(number) = number.parse::<usize>()
        {
            if number != rows.len() + 1 || text.trim().is_empty() {
                return None;
            }
            indent = line.len() - left.len() + if selected { 2 } else { 0 };
            rows.push(Row {
                selected,
                text: text.trim_end().into(),
            });
        } else {
            if selected || left.is_empty() || line.len() - left.len() <= indent + 3 {
                return None;
            }
            let row = rows.last_mut()?;
            row.text.push(' ');
            row.text.push_str(left.trim_end());
        }
    }
    (rows.iter().filter(|row| row.selected).count() == 1).then_some((question, rows))
}

fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
