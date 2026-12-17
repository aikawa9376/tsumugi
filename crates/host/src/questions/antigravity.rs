//! Confirm the page of Antigravity's question dialog that holds the keys.
//! The call in the transcript supplies the questions; the screen says which
//! of them is drawn and that nothing in it was touched at a window.

use tsumugi_model::Agent;
use tsumugi_protocol::ChoiceQuestion;

/// Whether the dialog now draws question `at` of `questions`, with its options
/// in order and the row for the user's own words, none ticked and no field
/// opened.
pub(super) fn shows(questions: &[ChoiceQuestion], at: usize, screen: &[String]) -> bool {
    let Some(question) = questions.get(at) else {
        return false;
    };
    if !tsumugi_agents::adapter(Agent::Antigravity).dialog_open(screen) {
        return false;
    }
    // The latest page marker is the page drawn; the tabs above it name every
    // question and an answered dialog leaves none.
    let Some(row) = screen.iter().rposition(|line| page(line).is_some()) else {
        return false;
    };
    if page(&screen[row]) != Some((at + 1, questions.len())) {
        return false;
    }
    // The agent wraps wherever the row ends, inside a word when the text has
    // no spaces, so rows are compared with every space taken out.
    let normalized = |text: &str| text.split_whitespace().collect::<String>();
    let body = screen[row..]
        .iter()
        .map(|line| normalized(line))
        .collect::<String>();
    let marker = normalized(&format!("Question {}/{}:", at + 1, questions.len()));
    let prompt = normalized(&question.text);
    if prompt.is_empty() || body.contains("[x]") || body.contains("Youranswer:") {
        return false;
    }
    let Some(listed) = body
        .strip_prefix(&marker)
        .and_then(|rest| rest.strip_prefix(&prompt))
    else {
        return false;
    };
    question
        .options
        .iter()
        .try_fold(listed, |remaining, option| {
            let label = normalized(&option.label);
            (!label.is_empty()).then_some(())?;
            remaining.split_once(&label).map(|(_, rest)| rest)
        })
        .is_some_and(|rest| rest.contains("Write-in"))
}

/// The number of the page a row opens, as `Question 2/3: …` says it.
fn page(line: &str) -> Option<(usize, usize)> {
    let (position, _) = line
        .trim_start()
        .strip_prefix("Question ")?
        .split_once(':')?;
    let (at, of) = position.split_once('/')?;
    Some((at.parse().ok()?, of.parse().ok()?))
}
