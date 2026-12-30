//! A conversation read as the parts it is drawn in: what was said, plans,
//! questions, and the work between two things said folded into one run.

use super::tools::{self, Phase, Question, Step};
use super::{Message, Tool};

/// What a conversation is drawn as, one after another.
pub enum Part<'a> {
    Incoming(usize, Card<'a>),
    TurnError(usize, &'a Message),
    Said(usize, &'a Message),
    Plan(usize, &'a Tool, Vec<(Step, String)>),
    Asked(usize, &'a Tool, Vec<Question>),
    /// A summary of progress the agent wrote before a call: drawn apart from
    /// the work it sits in, which it divides.
    Progress(usize, &'a Message),
    /// The thinking and the calls between two things said.
    Work(Vec<(usize, &'a Message)>),
}

pub struct Card<'a> {
    pub source: &'a super::incoming::Incoming,
    pub summary: &'a str,
    /// What it said, as Markdown.
    pub body: String,
    /// The start of a long body, shown until the rest is asked for.
    pub preview: Option<String>,
    pub at_ms: Option<u64>,
}

/// Keep a long server response out of the collapsed view.
pub fn error_preview(text: &str) -> String {
    let text = text.trim();
    let first = text.lines().next().unwrap_or_default();
    let mut preview: String = first.chars().take(120).collect();
    if preview.len() < text.len() {
        preview.push('…');
    }
    preview
}

/// `text` as Markdown that keeps its line breaks, but for those of a fenced
/// block, which stand as they are.
fn line_by_line(text: &str) -> String {
    let mut fenced = false;
    let lines: Vec<&str> = text.lines().collect();
    let mut out = String::with_capacity(text.len());
    for (at, line) in lines.iter().enumerate() {
        fenced ^= line.trim_start().starts_with("```");
        out.push_str(line);
        if let Some(next) = lines.get(at + 1) {
            if !fenced && !line.trim().is_empty() && !next.trim().is_empty() {
                out.push_str("  ");
            }
            out.push('\n');
        }
    }
    out
}

pub fn parts(messages: &[Message]) -> Vec<Part<'_>> {
    let mut out: Vec<Part> = Vec::new();
    for (i, m) in messages.iter().enumerate() {
        if let (Some(source), Some(tool)) = (&m.incoming, &m.tool) {
            let body = tool.output.as_deref().unwrap_or_default();
            // Sessions write Markdown to each other; the rest is told in lines.
            let body = match source.kind {
                _ if source.compaction => body.to_owned(),
                super::incoming::Kind::Message => body.to_owned(),
                _ => line_by_line(body),
            };
            let preview = body
                .match_indices('\n')
                .nth(11)
                .filter(|(at, _)| !source.compaction && at + 1 < body.len())
                .map(|(at, _)| body[..at].to_owned());
            out.push(Part::Incoming(
                i,
                Card {
                    source,
                    summary: &tool.summary,
                    body,
                    preview,
                    at_ms: m.at_ms,
                },
            ));
        } else if m.turn_error {
            if !m.text.trim().is_empty() {
                out.push(Part::TurnError(i, m));
            }
        } else if let Some((tool, steps)) = m.tool.as_ref().and_then(|t| Some((t, tools::plan(t)?)))
        {
            out.push(Part::Plan(i, tool, steps));
        } else if let Some((tool, asked)) = m
            .tool
            .as_ref()
            .and_then(|t| Some((t, tools::questions(t)?)))
        {
            out.push(Part::Asked(i, tool, asked));
        } else if m.narration && m.tool.is_none() {
            if !m.text.trim().is_empty() {
                out.push(Part::Progress(i, m));
            }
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
        .filter_map(|t| tools::edit(t).map(|c| tools::counted(t, &c)))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::Role;

    #[test]
    fn incoming_cards_hold_twelve_lines_before_show_more() {
        use crate::conversation::incoming::{parse, slack};
        for n in [12, 13] {
            let body = vec!["one"; n].join("\n");
            let messages = [call(), parse(&slack("U", &body), None).unwrap(), call()];
            let parts = parts(&messages);
            let [Part::Work(_), Part::Incoming(1, card), Part::Work(_)] = parts.as_slice() else {
                panic!("the card should divide work")
            };
            assert_eq!(card.body, vec!["one"; n].join("  \n"));
            assert_eq!(
                card.preview.as_ref().map(|p| p.lines().count()),
                (n > 12).then_some(12)
            );
        }
    }

    #[test]
    fn lines_break_as_written_outside_a_fenced_block() {
        assert_eq!(
            line_by_line("worker_done\nsummary: a\n\n```\nx\ny\n```\nend"),
            "worker_done  \nsummary: a\n\n```\nx\ny\n```  \nend"
        );
    }

    #[test]
    fn a_turn_error_survives_the_wire_and_divides_work() {
        let mut m = message("failed", false, false);
        let old = serde_json::to_value(&m).unwrap();
        assert!(old.get("turn_error").is_none());
        assert_eq!(serde_json::from_value::<Message>(old).unwrap(), m);
        m.turn_error = true;
        assert_eq!(
            serde_json::from_str::<Message>(&serde_json::to_string(&m).unwrap()).unwrap(),
            m
        );
        let w = message("thinking", true, false);
        assert!(matches!(
            parts(&[w.clone(), m, w]).as_slice(),
            [Part::Work(_), Part::TurnError(1, _), Part::Work(_)]
        ));
    }

    fn message(text: &str, thinking: bool, narration: bool) -> Message {
        Message {
            role: Role::Assistant,
            text: text.into(),
            at_ms: None,
            thinking,
            incoming: None,
            turn_error: false,
            narration,
            tool: None,
        }
    }

    fn call() -> Message {
        Message {
            tool: Some(Tool {
                id: "t".into(),
                name: "Read".into(),
                summary: "a.rs".into(),
                input: String::new(),
                output: None,
                failed: false,
                lines: None,
            }),
            ..message("", false, false)
        }
    }

    #[test]
    fn a_summary_of_progress_stands_apart_and_divides_the_work_it_falls_in() {
        let messages = [
            message("plain thought", true, false),
            call(),
            message("Reading the module", true, true),
            call(),
            message("Done.", false, false),
        ];
        let parts = parts(&messages);
        assert!(matches!(parts[0], Part::Work(ref w) if w.len() == 2));
        assert!(matches!(parts[1], Part::Progress(2, m) if m.text == "Reading the module"));
        assert!(matches!(parts[2], Part::Work(ref w) if w.len() == 1));
        assert!(matches!(parts[3], Part::Said(4, _)));
        assert_eq!(parts.len(), 4);
    }

    #[test]
    fn thinking_stays_in_the_work_and_an_empty_summary_draws_nothing() {
        let messages = [
            message("thought", true, false),
            message("  ", true, true),
            call(),
        ];
        let parts = parts(&messages);
        assert_eq!(parts.len(), 1);
        assert!(matches!(parts[0], Part::Work(ref w) if w.len() == 2));
    }

    #[test]
    fn a_message_without_the_mark_serializes_as_before_and_one_with_it_says_so() {
        let plain = serde_json::to_value(message("t", true, false)).unwrap();
        assert!(plain.get("narration").is_none());
        let old: Message = serde_json::from_value(plain).unwrap();
        assert!(!old.narration);
        let marked = serde_json::to_value(message("t", true, true)).unwrap();
        assert_eq!(marked["narration"], true);
        assert_eq!(marked["thinking"], true);
    }
}
