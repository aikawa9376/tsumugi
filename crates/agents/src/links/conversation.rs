//! User-facing text and recorded thinking, from normalized transcript records.

use serde_json::Value;
use tsumugi_model::conversation::{Message, Role, Tool, asks, given, incoming, kept};

#[derive(Debug, Clone, Default)]
pub(super) struct Conversation {
    pub messages: Vec<Message>,
    /// Where the latest turn not begun by the user's words starts in
    /// `messages`, once the assistant has answered in it.
    pub turn_start: usize,
    pending_turn_start: Option<usize>,
    turn_ended: bool,
    compact_tokens: Option<(u64, u64)>,
    deliveries: std::collections::HashSet<String>,
    last_delivery: Option<(usize, bool, Option<String>)>,
    /// The pictures each user message carried and each call returned, by the
    /// message's place and the names they are kept under.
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
            incoming: None,
            turn_error: true,
            tool: None,
        });
    }

    // Claude may record both a channel delivery and the background task that read it.
    fn delivery(&mut self, m: Message, id: Option<String>, channel: bool) {
        if let Some(id) = &id
            && !self.deliveries.insert(id.clone())
        {
            return;
        }
        if let Some((len, was_channel, previous)) = &self.last_delivery
            && *len == self.messages.len()
            && *was_channel != channel
            && (id.is_none() || previous.is_none())
            && self
                .messages
                .last()
                .is_some_and(|last| last.incoming == m.incoming && last.tool == m.tool)
        {
            self.last_delivery = None;
            return;
        }
        self.messages.push(m);
        self.last_delivery = Some((self.messages.len(), channel, id));
        if self.turn_ended {
            self.note_boundary();
        }
    }

    pub fn take(&mut self, record: &Value) {
        if record["type"] == "system" {
            if record["subtype"] == "compact_boundary" {
                let meta = &record["compactMetadata"];
                self.compact_tokens = meta["preTokens"].as_u64().zip(meta["postTokens"].as_u64());
            }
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
        let at_ms = record["timestamp"].as_str().and_then(crate::time::epoch_ms);
        let tokens = self.compact_tokens.take();
        if role == Role::User && record["isCompactSummary"] == true {
            self.messages.push(compaction(record, at_ms, tokens));
            return;
        }
        if role == Role::User && record["origin"]["kind"] != "peer" {
            let text = flatten(&record["message"]["content"]);
            if let Some((body, id)) = channel(&text)
                && let Some(m) = incoming::parse(body, at_ms)
            {
                self.delivery(m, id, true);
                return;
            }
            if record["isMeta"] == true
                && let Some((command, body)) = text
                    .strip_prefix("Stop hook feedback:\n[")
                    .and_then(|rest| rest.split_once("]: "))
                && command.ends_with("tsumugi mcp hook")
                && let Some(m) = incoming::parse(body.trim(), at_ms)
            {
                self.delivery(m, None, false);
                return;
            }
            if let Some((notice, id)) = notice_of(record, &text, at_ms) {
                if notice.incoming.is_some() {
                    self.delivery(notice, id, false);
                } else {
                    self.messages.push(notice);
                    if self.turn_ended {
                        self.note_boundary();
                    }
                }
                return;
            }
        }
        if record["isMeta"] == true || record["origin"]["kind"] == "peer" {
            if role == Role::User && self.turn_ended && meta_starts_turn(record) {
                self.note_boundary();
            }
            return;
        }
        if super::from_the_system(record) {
            if role == Role::User && self.turn_ended {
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
                if role == Role::User
                    && let Some(m) = incoming::parse(trimmed, at_ms)
                {
                    this.messages.push(m);
                    *skipped_turn_starter = true;
                    continue;
                }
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
                    incoming: None,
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
                if self.messages[before..].iter().any(|m| m.incoming.is_none()) {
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
        self.keep(at, parts);
    }

    /// The pictures among `parts` belong to the message at `at`.
    fn keep(&mut self, at: usize, parts: &[Value]) {
        let mut names = Vec::new();
        for part in parts {
            if part["type"] == "image"
                && let Some(path) = part["path"].as_str()
            {
                names.push(path.to_string());
                continue;
            }
            let Some((mime, data)) = picture(part) else {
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
        let mut gone = Vec::new();
        self.messages.retain(|m| {
            let keep = m.tool.as_ref().is_none_or(|t| t.id != id);
            if !keep {
                gone.push(at);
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
        self.images.retain(|(at, _)| !gone.contains(at));
        for (at, _) in &mut self.images {
            *at -= gone.iter().filter(|gone| *gone < at).count();
        }
    }

    /// The call `id` returned `content`; a result of a call not seen is not
    /// part of the conversation.
    pub fn returned(&mut self, id: &str, content: &Value, failed: bool) {
        let Some((at, tool)) = self
            .messages
            .iter_mut()
            .enumerate()
            .rev()
            .filter_map(|(at, m)| Some((at, m.tool.as_mut()?)))
            .find(|(_, t)| t.id == id && !id.is_empty())
        else {
            return;
        };
        let text = flatten(content);
        // A question's answers are read back out of what it returned, so a
        // long one is not cut.
        tool.output = Some(if asks(&tool.name) { text } else { kept(&text) });
        tool.failed = failed;
        // A result may be told twice, as Codex's are.
        if let Value::Array(parts) = content
            && !self.images.iter().any(|(kept, _)| *kept == at)
        {
            self.keep(at, parts);
        }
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
        incoming: None,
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

fn compaction(record: &Value, at_ms: Option<u64>, tokens: Option<(u64, u64)>) -> Message {
    fn count(n: u64) -> String {
        if n < 1000 {
            n.to_string()
        } else {
            format!("{}k", n.saturating_add(500) / 1000)
        }
    }
    let tool = Tool {
        id: record["uuid"].as_str().unwrap_or_default().to_string(),
        name: tsumugi_model::conversation::tools::NOTICE.into(),
        summary: tokens
            .map(|(pre, post)| format!("{} → {} tokens", count(pre), count(post)))
            .unwrap_or_default(),
        input: String::new(),
        output: Some(flatten(&record["message"]["content"])),
        failed: false,
        lines: None,
    };
    let mut message = notice_message(tool, at_ms);
    message.incoming = Some(incoming::Incoming {
        kind: incoming::Kind::Report,
        compaction: true,
        sender: "Conversation compacted".into(),
        code: None,
        role: None,
    });
    message
}

fn channel(text: &str) -> Option<(&str, Option<String>)> {
    let (head, body) = text.trim().strip_prefix("<channel ")?.split_once('>')?;
    if !head
        .split_whitespace()
        .any(|attr| attr == "source=\"tsumugi\"")
    {
        return None;
    }
    let id = head
        .split_once("message_id=\"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .map(|(id, _)| id.to_owned());
    Some((body.strip_suffix("</channel>")?.trim(), id))
}

fn notice_message(tool: Tool, at_ms: Option<u64>) -> Message {
    Message {
        role: Role::Assistant,
        text: String::new(),
        at_ms,
        thinking: false,
        narration: false,
        turn_error: false,
        incoming: None,
        tool: Some(tool),
    }
}

fn notice_of(record: &Value, text: &str, at_ms: Option<u64>) -> Option<(Message, Option<String>)> {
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
    let parsed = serde_json::from_str::<Value>(&result).unwrap_or_default();
    let said = parsed["message"]["content"].as_str().unwrap_or(&result);
    let (body, channel_id) = channel(said).unwrap_or((said, None));
    if let Some(m) = incoming::parse(body.trim(), at_ms) {
        let id = channel_id.or_else(|| {
            parsed["message"]["id"]
                .as_str()
                .or_else(|| parsed["message_id"].as_str())
                .map(str::to_owned)
        });
        return Some((m, id));
    }
    let summary = tag("summary").unwrap_or_else(|| "Background task".into());
    let failed = matches!(tag("status").as_deref(), Some("failed" | "killed"));
    Some((
        notice_message(
            Tool {
                id: tag("task-id").unwrap_or_default(),
                name: tsumugi_model::conversation::tools::NOTICE.into(),
                summary: summary.chars().take(120).collect(),
                input: String::new(),
                output: Some(kept(said)),
                failed,
                lines: None,
            },
            at_ms,
        ),
        None,
    ))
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
/// The type and the base64 bytes of the picture `part` holds: as Claude Code
/// writes one, an MCP server or Pi, Codex, or OpenCode.
fn picture(part: &Value) -> Option<(&str, &str)> {
    let found = match part["type"].as_str()? {
        "image" if part["source"]["type"] == "base64" => (
            part["source"]["media_type"].as_str()?,
            part["source"]["data"].as_str()?,
        ),
        "image" => (part["mimeType"].as_str()?, part["data"].as_str()?),
        "input_image" => part["image_url"]
            .as_str()?
            .strip_prefix("data:")?
            .split_once(";base64,")?,
        "file" => part["uri"]
            .as_str()?
            .strip_prefix("data:")?
            .split_once(";base64,")
            .filter(|(mime, _)| mime.starts_with("image/"))?,
        _ => return None,
    };
    Some(found)
}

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
