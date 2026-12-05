//! A conversation read as the parts it is drawn in: what was said, plans,
//! questions, and the work between two things said folded into one run.

use super::tools::{self, Phase, Question, Step};
use super::{Message, Tool};

/// What a conversation is drawn as, one after another.
pub enum Part<'a> {
    Said(usize, &'a Message),
    Plan(usize, &'a Tool, Vec<(Step, String)>),
    Asked(usize, &'a Tool, Vec<Question>),
    /// The thinking and the calls between two things said.
    Work(Vec<(usize, &'a Message)>),
}

pub fn parts(messages: &[Message]) -> Vec<Part<'_>> {
    let mut out: Vec<Part> = Vec::new();
    for (i, m) in messages.iter().enumerate() {
        if let Some((tool, steps)) = m.tool.as_ref().and_then(|t| Some((t, tools::plan(t)?))) {
            out.push(Part::Plan(i, tool, steps));
        } else if let Some((tool, asked)) = m
            .tool
            .as_ref()
            .and_then(|t| Some((t, tools::questions(t)?)))
        {
            out.push(Part::Asked(i, tool, asked));
        } else if m.tool.is_some() || m.thinking {
            match out.last_mut() {
                Some(Part::Work(work)) => work.push((i, m)),
                _ => out.push(Part::Work(vec![(i, m)])),
            }
        } else if !m.text.trim().is_empty() {
            out.push(Part::Said(i, m));
        }
    }
    out
}

/// One thing a run did.
pub enum Item<'a> {
    /// Thinking that follows on, as one.
    Thought {
        index: usize,
        text: String,
    },
    Call {
        index: usize,
        tool: &'a Tool,
    },
}

pub fn items<'a>(work: &[(usize, &'a Message)]) -> Vec<Item<'a>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < work.len() {
        let (index, m) = work[at];
        if let Some(tool) = &m.tool {
            out.push(Item::Call { index, tool });
            at += 1;
            continue;
        }
        let end = work[at..]
            .iter()
            .position(|(_, m)| !m.thinking || m.tool.is_some())
            .map_or(work.len(), |n| at + n);
        let text: Vec<&str> = work[at..end].iter().map(|(_, m)| m.text.as_str()).collect();
        out.push(Item::Thought {
            index,
            text: text.join("\n\n"),
        });
        at = end;
    }
    out
}

/// How a run stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    Running,
    Done,
    Failed,
}

/// What a folded run says of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub state: RunState,
    /// What its calls did, or what the latest is doing while one runs.
    pub text: String,
    /// The lines its edits added and removed.
    pub added: usize,
    pub removed: usize,
    /// The calls that failed, once none runs.
    pub failed: usize,
}

/// The heading of the work between two things said. `live`: the session is
/// still at its turn, whose last calls may still run.
pub fn heading(work: &[(usize, &Message)], live: bool) -> Heading {
    let calls: Vec<&Tool> = work.iter().filter_map(|(_, m)| m.tool.as_ref()).collect();
    let thought = work.iter().any(|(_, m)| m.thinking);
    let phases: Vec<Phase> = calls.iter().map(|t| Phase::of(t, live)).collect();
    let running = calls
        .iter()
        .rev()
        .find(|t| Phase::of(t, live) == Phase::Running);
    let (state, text) = match running {
        Some(tool) => {
            let line = tools::line(tool, Phase::Running);
            (
                RunState::Running,
                format!("{} {}", line.verb, line.target).trim().to_string(),
            )
        }
        None => {
            let mut text = tools::sentence(&calls);
            if thought {
                text = if text.is_empty() {
                    "Thought".into()
                } else {
                    let mut chars = text.chars();
                    let first = chars.next().map(|c| c.to_lowercase().to_string());
                    format!("Thought, {}{}", first.unwrap_or_default(), chars.as_str())
                };
            }
            let state = if phases.contains(&Phase::Failed) {
                RunState::Failed
            } else {
                RunState::Done
            };
            (state, text)
        }
    };
    let (added, removed) = calls
        .iter()
        .filter_map(|t| tools::edit(t))
        .map(|c| tools::counts(&c))
        .fold((0, 0), |(a, r), (x, y)| (a + x, r + y));
    let failed = phases.iter().filter(|p| **p == Phase::Failed).count();
    Heading {
        state,
        text,
        added,
        removed,
        failed: if running.is_none() { failed } else { 0 },
    }
}
