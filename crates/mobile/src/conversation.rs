//! A session's conversation as the app draws it: what was said, plans,
//! questions, and the work between two things said folded into one run, read
//! by the rules the window reads it by.

use tsumugi_model::conversation::runs::{self, Item, Part, RunState};
use tsumugi_model::conversation::tools::{self, Change, Kind, Phase, Step};
use tsumugi_model::conversation::{CUT, Message, Role, Tool};

use crate::sessions::{QuestionOption, option};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Conversation {
    pub id: String,
    pub parts: Vec<ConversationPart>,
    /// How many messages to ask for to read further back; none when all of
    /// the conversation is here.
    #[uniffi(default = None)]
    pub earlier: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ConversationPart {
    Incoming {
        index: u32,
        sender: String,
        code: Option<String>,
        role: Option<String>,
        kind: IncomingKind,
        summary: String,
        body: String,
        preview: Option<String>,
        open: bool,
        at_ms: Option<u64>,
    },
    TurnError {
        index: u32,
        preview: String,
        text: String,
    },
    Said {
        index: u32,
        user: bool,
        text: String,
        at_ms: Option<u64>,
        /// The pictures the message carried, as the paths the work host
        /// keeps them at; the app asks for each by its path.
        pictures: Vec<String>,
        picture_stamps: std::collections::HashMap<String, u64>,
    },
    Plan {
        index: u32,
        steps: Vec<PlanStep>,
        failed: bool,
    },
    Asked {
        index: u32,
        questions: Vec<ConversationQuestion>,
    },
    /// A summary of progress the agent wrote before a call, drawn dimmed and
    /// headed as a summary, between the runs of work it divides.
    Progress {
        index: u32,
        text: String,
        at_ms: Option<u64>,
    },
    /// The thinking and the calls between two things said. A run of one
    /// thing has no heading and is drawn as that one line.
    Work {
        index: u32,
        heading: Option<RunHeading>,
        items: Vec<RunItem>,
        /// The pictures its calls looked at, as a message's are told.
        pictures: Vec<String>,
        picture_stamps: std::collections::HashMap<String, u64>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum IncomingKind {
    Message,
    Report,
    Schedule,
    Slack,
    Compaction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WorkState {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RunHeading {
    pub state: WorkState,
    /// What its calls did, or what the latest is doing while one runs.
    pub text: String,
    pub added: u32,
    pub removed: u32,
    /// The calls that failed, once none runs.
    pub failed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum RunItem {
    Thought { index: u32, text: String },
    Call { call: CallLine },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallKind {
    Command,
    Read,
    Edit,
    Search,
    List,
    Web,
    Agent,
    Plan,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallLine {
    pub index: u32,
    pub kind: CallKind,
    pub state: WorkState,
    pub verb: String,
    pub target: String,
    /// The whole of what the line says, for the long press.
    pub title: String,
    pub added: u32,
    pub removed: u32,
    pub given: Given,
    pub output: Option<CallOutput>,
}

/// What a call opens to besides what it returned.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Given {
    /// The line says all of it.
    Nothing,
    Command {
        text: String,
    },
    Diff {
        lines: Vec<DiffLine>,
    },
    Input {
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallOutput {
    /// `Output`, or `Error` for a call that failed.
    pub label: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DiffKind {
    Same,
    Removed,
    Added,
    /// Where an edit's hunks part, or a patch names its file.
    Gap,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
    /// The language of the file the line is in, when known.
    pub language: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StepState {
    Pending,
    Doing,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlanStep {
    pub state: StepState,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConversationQuestion {
    pub header: String,
    pub text: String,
    pub options: Vec<QuestionOption>,
    pub multiple: bool,
    /// What the user answered once they did: an option's label, labels joined
    /// by `, `, words of their own, or labels and then words.
    pub answer: Option<String>,
    /// The labels of the options the answer picked.
    pub picked: Vec<String>,
    /// The words the user wrote themselves, alone or beside the options.
    pub own: Option<String>,
    /// The question was dismissed, or the session moved on without it.
    pub dismissed: bool,
}

/// `messages` as the parts the app draws. `live`: the session is at its
/// turn, whose last calls may still run.
pub fn read(messages: &[Message], live: bool) -> Vec<ConversationPart> {
    let parts = runs::parts(messages);
    let last = parts.len().saturating_sub(1);
    parts
        .iter()
        .enumerate()
        .map(|(n, part)| match part {
            Part::Incoming(i, card) => {
                use tsumugi_model::conversation::incoming::Kind;
                let source = card.source;
                ConversationPart::Incoming {
                    index: *i as u32,
                    sender: source.sender.clone(),
                    code: source.code.clone(),
                    role: source.role.clone(),
                    kind: match source.kind {
                        _ if source.compaction => IncomingKind::Compaction,
                        Kind::Message => IncomingKind::Message,
                        Kind::Report => IncomingKind::Report,
                        Kind::Schedule => IncomingKind::Schedule,
                        Kind::Slack => IncomingKind::Slack,
                    },
                    summary: card.summary.into(),
                    body: card.body.clone(),
                    preview: card.preview.clone(),
                    open: source.kind.open(),
                    at_ms: card.at_ms,
                }
            }
            Part::TurnError(i, m) => ConversationPart::TurnError {
                index: *i as u32,
                preview: runs::error_preview(&m.text),
                text: m.text.clone(),
            },
            Part::Said(i, m) => ConversationPart::Said {
                index: *i as u32,
                user: m.role == Role::User,
                text: m.text.clone(),
                at_ms: m.at_ms,
                pictures: Vec::new(),
                picture_stamps: Default::default(),
            },
            Part::Plan(i, tool, steps) => ConversationPart::Plan {
                index: *i as u32,
                steps: steps
                    .iter()
                    .map(|(step, text)| PlanStep {
                        state: match step {
                            Step::Pending => StepState::Pending,
                            Step::Doing => StepState::Doing,
                            Step::Done => StepState::Done,
                        },
                        text: text.clone(),
                    })
                    .collect(),
                failed: tool.failed,
            },
            Part::Asked(i, tool, _) => ConversationPart::Asked {
                index: *i as u32,
                questions: questions(tool),
            },
            Part::Progress(i, m) => ConversationPart::Progress {
                index: *i as u32,
                text: m.text.clone(),
                at_ms: m.at_ms,
            },
            Part::Work(work) => run(work, n == last && live),
        })
        .collect()
}

/// Say which pictures each message of `parts` carried and each run of work
/// looked at.
pub fn with_pictures(
    parts: &mut [ConversationPart],
    pictures: &[tsumugi_protocol::MessagePictures],
) {
    let by_message: std::collections::HashMap<_, _> =
        pictures.iter().map(|p| (p.message, p)).collect();
    for part in parts {
        let (indices, paths, stamps) = match part {
            ConversationPart::Said {
                index,
                pictures,
                picture_stamps,
                ..
            } => (vec![*index], pictures, picture_stamps),
            ConversationPart::Work {
                items,
                pictures,
                picture_stamps,
                ..
            } => (
                items
                    .iter()
                    .filter_map(|item| match item {
                        RunItem::Call { call } => Some(call.index),
                        RunItem::Thought { .. } => None,
                    })
                    .collect(),
                pictures,
                picture_stamps,
            ),
            _ => continue,
        };
        paths.clear();
        stamps.clear();
        for index in indices {
            if let Some(message) = by_message.get(&(index as usize)) {
                for (path, stamp) in message.keys() {
                    let path = path.to_string_lossy().into_owned();
                    if let Some(stamp) = stamp {
                        stamps.insert(path.clone(), stamp);
                    }
                    paths.push(path);
                }
            }
        }
    }
}

/// Name each of `parts` by its place in the whole conversation, of which
/// `before` messages were left out: it keeps that name when more is read.
pub fn placed(parts: &mut [ConversationPart], before: usize) {
    let before = before as u32;
    for part in parts {
        let index = match part {
            ConversationPart::Incoming { index, .. }
            | ConversationPart::TurnError { index, .. }
            | ConversationPart::Said { index, .. }
            | ConversationPart::Plan { index, .. }
            | ConversationPart::Asked { index, .. }
            | ConversationPart::Progress { index, .. } => index,
            ConversationPart::Work { index, items, .. } => {
                for item in items {
                    match item {
                        RunItem::Thought { index, .. } => *index += before,
                        RunItem::Call { call } => call.index += before,
                    }
                }
                index
            }
        };
        *index += before;
    }
}

fn run(work: &[(usize, &Message)], live: bool) -> ConversationPart {
    let items: Vec<RunItem> = runs::items(work)
        .into_iter()
        .map(|item| match item {
            Item::Thought { index, text } => RunItem::Thought {
                index: index as u32,
                text,
            },
            Item::Call { index, tool } => RunItem::Call {
                call: call(tool, index, live),
            },
        })
        .collect();
    let heading = (items.len() > 1).then(|| {
        let heading = runs::heading(work, live);
        RunHeading {
            state: match heading.state {
                RunState::Running => WorkState::Running,
                RunState::Done => WorkState::Done,
                RunState::Failed => WorkState::Failed,
            },
            text: heading.text,
            added: heading.added as u32,
            removed: heading.removed as u32,
            failed: heading.failed as u32,
        }
    });
    ConversationPart::Work {
        index: work[0].0 as u32,
        heading,
        items,
        pictures: Vec::new(),
        picture_stamps: Default::default(),
    }
}

fn call(tool: &Tool, index: usize, live: bool) -> CallLine {
    let phase = Phase::of(tool, live);
    let line = tools::line(tool, phase);
    let edit = tools::edit(tool);
    let (added, removed) = edit
        .as_deref()
        .map(|changes| tools::counted(tool, changes))
        .unwrap_or_default();
    let given = match (&edit, tools::command(tool)) {
        (Some(changes), _) => Given::Diff {
            lines: diff(changes, tools::edited_file(tool).as_deref()),
        },
        // The line shows a command it holds whole; one cut short opens to it.
        (None, Some(command)) if command.trim() == line.target => Given::Nothing,
        (None, Some(text)) => Given::Command { text },
        (None, None) if tools::said_by_its_line(tool) => Given::Nothing,
        (None, None) if tool.input.trim().is_empty() => Given::Nothing,
        (None, None) => Given::Input {
            text: tool.input.clone(),
        },
    };
    let output = tool
        .output
        .as_deref()
        .filter(|text| !text.trim().is_empty())
        .map(|text| CallOutput {
            label: if phase == Phase::Failed {
                "Error"
            } else {
                "Output"
            }
            .into(),
            text: text.into(),
        });
    CallLine {
        index: index as u32,
        kind: match Kind::of(&tool.name) {
            Kind::Command => CallKind::Command,
            Kind::Read => CallKind::Read,
            Kind::Edit => CallKind::Edit,
            Kind::Search => CallKind::Search,
            Kind::List => CallKind::List,
            Kind::Web => CallKind::Web,
            Kind::Agent => CallKind::Agent,
            Kind::Plan => CallKind::Plan,
            Kind::Notice | Kind::Other => CallKind::Other,
        },
        state: match phase {
            Phase::Running => WorkState::Running,
            Phase::Done => WorkState::Done,
            Phase::Failed => WorkState::Failed,
        },
        verb: line.verb,
        target: line.target,
        title: line.title,
        added: added as u32,
        removed: removed as u32,
        given,
        output,
    }
}

/// An edit's lines, each with the language of the file it is in: `path`'s,
/// until a patch names another file.
fn diff(changes: &[Change], path: Option<&str>) -> Vec<DiffLine> {
    let mut language = path.and_then(tools::language);
    changes
        .iter()
        .map(|change| {
            let (kind, text) = match change {
                Change::Same(t) => (DiffKind::Same, t),
                Change::Removed(t) => (DiffKind::Removed, t),
                Change::Added(t) => (DiffKind::Added, t),
                Change::Gap(t) => {
                    if !t.is_empty() && t != CUT {
                        language = tools::language(t);
                    }
                    (DiffKind::Gap, t)
                }
            };
            DiffLine {
                kind,
                text: text.clone(),
                language: language
                    .filter(|_| kind != DiffKind::Gap)
                    .map(str::to_string),
            }
        })
        .collect()
}

fn questions(tool: &Tool) -> Vec<ConversationQuestion> {
    let given = tool.answered();
    tool.questions()
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(at, question)| {
            let answer = given.get(at).cloned().flatten();
            let (picked, own) = answer
                .as_deref()
                .map(|answer| question.split_answer(answer))
                .unwrap_or_default();
            ConversationQuestion {
                answer,
                picked,
                own,
                dismissed: tool.dismissed(),
                header: question.header,
                text: question.text,
                options: question.options.into_iter().map(option).collect(),
                multiple: question.multiple,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
