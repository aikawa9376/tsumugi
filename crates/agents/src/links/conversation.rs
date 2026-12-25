//! User-facing text and recorded thinking, from normalized transcript records.

use serde_json::Value;
use tsumugi_model::conversation::{Message, Role, Tool, asks, given, kept};

#[derive(Debug, Clone, Default)]
pub(super) struct Conversation {
    pub messages: Vec<Message>,
    /// Where the latest turn not begun by the user's words starts in
    /// `messages`, once the assistant has answered in it.
    pub turn_start: usize,
    pending_turn_start: Option<usize>,
    turn_ended: bool,
    /// The pictures each user message carried, by the message's place and
    /// the names they are kept under.
    pub images: Vec<(usize, Vec<String>)>,
    /// Pictures not yet handed over.
    pub fresh: Vec<super::Picture>,
    /// The calls of the agent's own plan tools, whole, oldest first.
    pub plans: Vec<super::PlanCall>,
    kept: std::collections::HashSet<String>,
}

/// What one record said, in the order it said it.
enum Part<'a> {
    Words {
        thinking: bool,
        narration: bool,
        text: &'a str,
    },
    Call(&'a Value),
    Returned(&'a Value),
}

impl Conversation {
    pub fn end_turn(&mut self) {
        if !self.messages.is_empty() {
            self.turn_ended = true;
        }
    }

    pub fn note_boundary(&mut self) {
        if !self.messages.is_empty() {
            self.pending_turn_start = Some(self.messages.len());
        }
    }

    fn promote_turn_start(&mut self) {
        if let Some(start) = self.pending_turn_start.take() {
            self.turn_start = start;
        }
    }

    pub fn turn_error(&mut self, text: &str, at_ms: Option<u64>) {
        if text.trim().is_empty() {
            return;
        }
        if self.pending_turn_start.is_none()
            && let Some(last) = self.messages.last_mut()
            && last.role == Role::Assistant
            && !last.thinking
            && last.tool.is_none()
            && last.text.trim() == text.trim()
        {
            last.turn_error = true;
            return;
        }
        self.promote_turn_start();
        self.messages.push(Message {
            role: Role::Assistant,
            text: text.into(),
            at_ms,
            thinking: false,
            narration: false,
            turn_error: true,
            tool: None,
        });
    }

    pub fn take(&mut self, record: &Value) {
        if record["type"] == "system" {
            if matches!(
                record["subtype"].as_str(),
                Some("turn_duration" | "stop_hook_summary")
            ) {
                self.end_turn();
            }
            return;
        }
        let role = match record["type"].as_str() {
            Some("user") => Role::User,
            Some("assistant") => Role::Assistant,
            _ => return,
        };
        if record["isMeta"] == true || record["origin"]["kind"] == "peer" {
            if role == Role::User && self.turn_ended && meta_starts_turn(record) {
                self.note_boundary();
            }
            return;
        }
        let at_ms = record["timestamp"].as_str().and_then(crate::time::epoch_ms);
        if role == Role::User {
            let compact = summary_of(record);
            let task = if compact.is_none() {
                notice_of(record)
            } else {
                None
            };
            if let Some(notice) = compact.or_else(|| task.clone()) {
                self.messages.push(Message {
                    role: Role::Assistant,
                    text: String::new(),
                    at_ms,
                    thinking: false,
                    turn_error: false,
                    narration: false,
                    tool: Some(notice),
                });
                if task.is_some() && self.turn_ended {
                    self.note_boundary();
                }
                return;
            }
        }
        if super::from_the_system(record) {
            if role == Role::User && self.turn_ended && record["isCompactSummary"] != true {
                self.note_boundary();
            }
            return;
        }
        let thinking = role == Role::Assistant && is_thinking(record);
        let content = &record["message"]["content"];
        if role == Role::Assistant && record["isApiErrorMessage"] == true {
            self.turn_error(&flatten(content), at_ms);
            self.end_turn();
            return;
        }
        let ends_turn = role == Role::Assistant
            && record["message"]["stop_reason"].as_str() == Some("end_turn");
        let before = self.messages.len();
        let parts: Vec<Part> = match content {
            Value::String(s) => vec![Part::Words {
                thinking,
                narration: false,
                text: s.as_str(),
            }],
            Value::Array(parts) => parts
                .iter()
                .filter_map(|p| match p["type"].as_str() {
                    Some("text") => p["text"].as_str().map(|text| Part::Words {
                        thinking,
                        narration: false,
                        text,
                    }),
                    Some("thinking") if role == Role::Assistant => {
                        p["thinking"].as_str().map(|text| Part::Words {
                            thinking: true,
                            narration: is_narration(p, text),
                            text,
                        })
                    }
                    Some("tool_use") if role == Role::Assistant => Some(Part::Call(p)),
                    Some("tool_result") if role == Role::User => Some(Part::Returned(p)),
                    _ => None,
                })
                .collect(),
            _ => {
                if ends_turn {
                    self.end_turn();
                }
                return;
            }
        };
        // Words next to each other of one kind are one message.
        let mut spans: Vec<(bool, bool, String)> = Vec::new();
        let mut skipped_turn_starter = false;
        let mut had_tool_result = false;
        let flush = |this: &mut Self,
                     spans: &mut Vec<(bool, bool, String)>,
                     skipped_turn_starter: &mut bool| {
            for (thinking, narration, text) in spans.drain(..) {
                let text = super::without_reminders(&text);
                let text = if role == Role::User {
                    unwrapped(&text)
                } else {
                    text
                };
                let trimmed = text.trim();
                if trimmed.is_empty() || (role == Role::User && injected(trimmed)) {
                    if role == Role::User && starts_non_user_turn(trimmed) {
                        *skipped_turn_starter = true;
                    }
                    continue;
                }
                if role == Role::Assistant {
                    this.promote_turn_start();
                }
                this.messages.push(Message {
                    role,
                    text,
                    at_ms,
                    thinking,
                    narration,
                    turn_error: false,
                    tool: None,
                });
            }
        };
        for part in parts {
            match part {
                Part::Words {
                    thinking,
                    narration,
                    text,
                } => {
                    if let Some((was, summary, joined)) = spans.last_mut()
                        && *was == thinking
                        && *summary == narration
                    {
                        joined.push('\n');
                        joined.push_str(text);
                    } else {
                        spans.push((thinking, narration, text.into()));
                    }
                }
                Part::Call(call) => {
                    flush(self, &mut spans, &mut skipped_turn_starter);
                    self.call(
                        call["id"].as_str().unwrap_or_default(),
                        call["name"].as_str().unwrap_or_default(),
                        &call["input"],
                        at_ms,
                    );
                }
                Part::Returned(result) => {
                    had_tool_result = true;
                    flush(self, &mut spans, &mut skipped_turn_starter);
                    self.returned(
                        result["tool_use_id"].as_str().unwrap_or_default(),
                        &result["content"],
                        result["is_error"] == true,
                    );
                }
            }
        }
        flush(self, &mut spans, &mut skipped_turn_starter);
        match role {
            Role::Assistant => {
                if ends_turn {
                    self.end_turn();
                } else {
                    self.turn_ended = false;
                }
            }
            Role::User => {
                if self.messages.len() > before {
                    self.pending_turn_start = None;
                    self.turn_ended = false;
                    self.keep_pictures(content, before);
                } else if had_tool_result {
                    self.turn_ended = false;
                } else if self.turn_ended && skipped_turn_starter {
                    self.note_boundary();
                }
            }
        }
    }

    /// The pictures in a user's `content` belong to the first message it said.
    fn keep_pictures(&mut self, content: &Value, before: usize) {
        let Value::Array(parts) = content else {
            return;
        };
        let Some(at) = (before..self.messages.len())
            .find(|&at| self.messages[at].role == Role::User && self.messages[at].tool.is_none())
        else {
            return;
        };
        let mut names = Vec::new();
        for part in parts.iter().filter(|p| p["type"] == "image") {
            let source = &part["source"];
            let (Some(mime), Some(data)) = (
                source["media_type"].as_str(),
                source["data"]
                    .as_str()
                    .filter(|_| source["type"] == "base64"),
            ) else {
                continue;
            };
            let name = picture_name(mime, data);
            if self.kept.insert(name.clone()) {
                self.fresh.push(super::Picture {
                    name: name.clone(),
                    data: data.to_string(),
                });
            }
            names.push(name);
        }
        if !names.is_empty() {
            self.images.push((at, names));
        }
    }

    /// The assistant called tool `name` with `input`.
    pub fn call(&mut self, id: &str, name: &str, input: &Value, at_ms: Option<u64>) {
        if name.is_empty() {
            return;
        }
        self.promote_turn_start();
        self.turn_ended = false;
        if tsumugi_model::conversation::tools::Kind::of(name)
            == tsumugi_model::conversation::tools::Kind::Plan
        {
            self.plans.push(super::PlanCall {
                id: id.into(),
                tool: name.into(),
                input: input.clone(),
            });
        }
        self.messages.push(call_message(id, name, input, at_ms));
    }

    /// Leave out the call `id`.
    pub fn forget(&mut self, id: &str) {
        if id.is_empty() {
            return;
        }
        self.plans.retain(|p| p.id != id);
        let (was_start, was_pending) = (self.turn_start, self.pending_turn_start);
        let mut at = 0;
        self.messages.retain(|m| {
            let keep = m.tool.as_ref().is_none_or(|t| t.id != id);
            if !keep {
                if at < was_start {
                    self.turn_start -= 1;
                }
                if let (Some(pending), Some(was)) = (&mut self.pending_turn_start, was_pending)
                    && at < was
                {
                    *pending -= 1;
                }
            }
            at += 1;
            keep
        });
    }

    /// The call `id` returned `content`; a result of a call not seen is not
    /// part of the conversation.
    pub fn returned(&mut self, id: &str, content: &Value, failed: bool) {
        let Some(tool) = self
            .messages
            .iter_mut()
            .rev()
            .filter_map(|m| m.tool.as_mut())
            .find(|t| t.id == id && !id.is_empty())
        else {
            return;
        };
        let text = flatten(content);
        // A question's answers are read back out of what it returned, so a
        // long one is not cut.
        tool.output = Some(if asks(&tool.name) { text } else { kept(&text) });
        tool.failed = failed;
    }
}

/// The message of the assistant calling tool `name` with `input`, as the
/// conversation reads a call from its transcript.
pub fn call_message(id: &str, name: &str, input: &Value, at_ms: Option<u64>) -> Message {
    let (given, lines) = given(name, input);
    Message {
        role: Role::Assistant,
        text: String::new(),
        at_ms,
        thinking: false,
        turn_error: false,
        narration: false,
        tool: Some(Tool {
            id: id.into(),
            name: name.into(),
            summary: summary(name, input),
            input: given,
            output: None,
            failed: false,
            lines,
        }),
    }
}

/// The notice Claude Code put in the user's turn that a task it ran in the
/// background ended, as a call folded in among the others: what ended in
/// its line, and what it returned to open. A worker's report that came
/// through Tsumugi says whose it is.
/// The summary Claude Code puts in the user's turn when it compacts a long
/// conversation: a notice that folds, not words the user said.
fn summary_of(record: &Value) -> Option<Tool> {
    if record["isCompactSummary"] != true {
        return None;
    }
    let text = flatten(&record["message"]["content"]);
    Some(Tool {
        id: record["uuid"].as_str().unwrap_or_default().to_string(),
        name: tsumugi_model::conversation::tools::NOTICE.into(),
        summary: "Summarized the conversation so far".into(),
        input: String::new(),
        output: Some(kept(&text)),
        failed: false,
        lines: None,
    })
}

fn notice_of(record: &Value) -> Option<Tool> {
    let text = flatten(&record["message"]["content"]);
    let start = text.find("<task-notification>")?;
    if !super::from_the_system(record) && start != 0 {
        return None;
    }
    let tag = |name: &str| {
        let (open, close) = (format!("<{name}>"), format!("</{name}>"));
        let from = text.find(&open)? + open.len();
        let len = text[from..].find(&close)?;
        Some(text[from..from + len].trim().to_string())
    };
    let result = tag("result").unwrap_or_default();
    let said = serde_json::from_str::<Value>(&result)
        .ok()
        .and_then(|v| v["message"]["content"].as_str().map(str::to_string));
    let summary = said
        .as_deref()
        .and_then(|said| {
            let mut lines = said.lines();
            let who = lines.next()?.strip_prefix("[message] from ")?;
            let who = who
                .split(" working in ")
                .next()
                .unwrap_or(who)
                .trim_end_matches(':');
            let event = lines.next().unwrap_or_default().trim();
            Some(if event.is_empty() {
                who.to_string()
            } else {
                format!("{who}: {event}")
            })
        })
        .or_else(|| tag("summary"))
        .unwrap_or_else(|| "Background task".into());
    let failed = matches!(tag("status").as_deref(), Some("failed" | "killed"));
    Some(Tool {
        id: tag("task-id").unwrap_or_default(),
        name: tsumugi_model::conversation::tools::NOTICE.into(),
        summary: summary.chars().take(120).collect(),
        input: String::new(),
        output: Some(kept(said.as_deref().unwrap_or(&result))),
        failed,
        lines: None,
    })
}

/// The user's words without the `<pasted_content id="…">` tags Claude Code
/// wraps text pasted into its prompt in, as text sent from the phone or a
/// window is: what was pasted is what the user said.
fn unwrapped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<pasted_content") {
        let Some(end) = rest[start..].find('>') else {
            break;
        };
        out.push_str(&rest[..start]);
        let inner = &rest[start + end + 1..];
        match inner.find("</pasted_content") {
            Some(close) => {
                out.push_str(inner[..close].trim_matches('\n'));
                rest = inner[close..]
                    .find('>')
                    .map_or("", |gt| &inner[close + gt + 1..]);
            }
            None => {
                out.push_str(inner.trim_start_matches('\n'));
                rest = "";
            }
        }
    }
    out.push_str(rest);
    if out.len() == text.len() {
        return out;
    }
    out.trim().to_string()
}

/// The words of a tool's result, whatever shape it was recorded in.
/// The name a picture is kept under: what it is made of, so the same picture
/// is kept once, and the kind of file it is.
fn picture_name(mime: &str, data: &str) -> String {
    let hash = data.bytes().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    });
    let ext = match mime {
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "jpg",
    };
    format!("{hash:016x}-{}.{ext}", data.len())
}

fn flatten(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p["text"].as_str().or_else(|| p.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// The call in one line: its most telling argument.
fn summary(name: &str, input: &Value) -> String {
    let text = match input {
        Value::String(s) => s.as_str(),
        Value::Object(map) => [
            "command",
            "cmd",
            "file_path",
            "path",
            "pattern",
            "query",
            "url",
            "description",
            "prompt",
        ]
        .iter()
        .find_map(|key| map.get(*key))
        .and_then(|v| match v {
            Value::String(s) => Some(s.as_str()),
            _ => None,
        })
        .or_else(|| map.values().find_map(Value::as_str))
        .unwrap_or_default(),
        _ => "",
    };
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let line: String = line.trim().chars().take(120).collect();
    if line.is_empty() { name.into() } else { line }
}

/// Whether a thinking block is a summary of what the agent wrote before a
/// tool call, which Claude Code records in place of those words, rather than
/// thinking. The words of the summary are kept, those of thinking are not,
/// but what tells them apart is the label its signature carries in plain
/// bytes: a protobuf string `narration` where thinking has `thinking`.
fn is_narration(block: &Value, text: &str) -> bool {
    use base64::{
        Engine,
        alphabet::STANDARD,
        engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
    };
    const LABEL: &[u8] = b"\x42\x09narration";
    let Some(signature) = block["signature"].as_str() else {
        return false;
    };
    if text.trim().is_empty() {
        return false;
    }
    let engine = GeneralPurpose::new(
        &STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    engine
        .decode(signature)
        .is_ok_and(|bytes| bytes.windows(LABEL.len()).any(|w| w == LABEL))
}

pub(super) fn is_thinking(record: &Value) -> bool {
    record["message"]["phase"] == "analysis" || record["message"]["channel"] == "analysis"
}

fn meta_starts_turn(record: &Value) -> bool {
    if matches!(
        record["origin"]["kind"].as_str(),
        Some("channel" | "peer" | "task-notification")
    ) {
        return true;
    }
    let text = flatten(&record["message"]["content"]);
    let trimmed = text.trim();
    !trimmed.is_empty()
        && ![
            "<system-reminder>",
            "[Image:",
            "Caveat:",
            "<local-command",
            "<command-",
        ]
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
}

fn starts_non_user_turn(text: &str) -> bool {
    [
        "[message] from ",
        "<teammate-message",
        "<task-notification>",
        "<channel",
    ]
    .iter()
    .any(|prefix| text.starts_with(prefix))
}

fn injected(text: &str) -> bool {
    [
        "# AGENTS.md instructions for ",
        "<environment_context>",
        "<permissions instructions>",
        "<turn_aborted>",
        "<command-",
        "<local-command",
        "<teammate-message",
        "<task-notification>",
        "[message] from ",
        "[Request interrupted by user",
    ]
    .iter()
    .any(|prefix| text.starts_with(prefix))
}
