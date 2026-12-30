//! The artifacts, links and files a session's conversation brought up, read
//! from its transcript in the shape Claude Code writes one: every agent's
//! reader puts its own records to the collector in that shape.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

pub use tsumugi_model::links::*;

mod conversation;
pub use conversation::call_message;
mod scan;
use scan::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Group {
    Artifact,
    Url,
    File,
}

/// What the lines of a transcript bring up, taken in a line at a time.
#[derive(Debug, Clone)]
pub struct Collector {
    conversation: conversation::Conversation,
    cwd: PathBuf,
    home: PathBuf,
    /// How many times something was brought up, which orders them.
    count: u64,
    found: HashMap<(Group, String), (u64, Link)>,
    /// What each artifact publish called its page, by the tool call's id.
    publishing: HashMap<String, String>,
    /// When each file was last brought up, by its path.
    stamps: HashMap<String, u64>,
    /// When the line being taken in was written.
    now_ms: Option<u64>,
    /// Who each message not yet delivered is to, by the tool call's id.
    sending: HashMap<String, String>,
    /// The tool calls whose result is a file's or a page's contents, by id:
    /// what they hold was not brought up by the conversation.
    reading: HashSet<String>,
    /// The sessions messaged or heard from, by name, with when last.
    peers: HashMap<String, (u64, Peer)>,
    /// What was said to the session, oldest first.
    prompts: Vec<Prompt>,
    /// What waits in the agent's queue to be taken in, oldest first, and
    /// whether the user typed it.
    queue: Vec<(String, bool)>,
    /// What was taken to have left it as the next turn, until that turn is
    /// recorded and says what did.
    left: Option<String>,
}

/// A call of an agent's own plan tool, as its transcript holds it: whole,
/// where a message of the conversation keeps only part of it.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanCall {
    /// The agent's id for the call.
    pub id: String,
    pub tool: String,
    pub input: Value,
}

/// A picture a user's message carried or a call returned, as the transcript
/// holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// What it is kept under.
    pub name: String,
    /// Its bytes, in base64.
    pub data: String,
}

/// The pictures the user's messages carried and the calls returned.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pictures {
    /// The names each message's pictures are kept under, by the message's
    /// place among the messages. One the agent keeps as a file of its own is
    /// named by its whole path.
    pub by_message: Vec<(usize, Vec<String>)>,
    /// The pictures not handed over before.
    pub fresh: Vec<Picture>,
}

impl Collector {
    /// A collector for a session working in `cwd`, `~` standing for `home`.
    pub fn new(cwd: impl Into<PathBuf>, home: impl Into<PathBuf>) -> Self {
        Collector {
            conversation: conversation::Conversation::default(),
            cwd: cwd.into(),
            home: home.into(),
            count: 0,
            found: HashMap::new(),
            stamps: HashMap::new(),
            now_ms: None,
            publishing: HashMap::new(),
            sending: HashMap::new(),
            reading: HashSet::new(),
            peers: HashMap::new(),
            prompts: Vec::new(),
            queue: Vec::new(),
            left: None,
        }
    }

    /// Take in one line of the transcript; `exists` tells whether a path
    /// named in a reply is there.
    pub fn feed(&mut self, line: &str, exists: &dyn Fn(&Path) -> bool) {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            self.take(&v, exists);
        }
    }

    /// Take in a record another agent wrote, put in the shape of the line
    /// Claude Code writes for `role`: `content` said at `timestamp`.
    pub(crate) fn said(
        &mut self,
        role: &str,
        timestamp: &Value,
        content: Value,
        exists: &dyn Fn(&Path) -> bool,
    ) {
        if role == "user" && has_user_text(&content) {
            self.conversation.end_turn();
        }
        self.take(
            &serde_json::json!({"type": role, "timestamp": timestamp, "message": {"content": content}}),
            exists,
        );
    }

    /// Take in a record another agent's events imply, in the shape of
    /// [`Collector::said`], for what it brings up alone: the conversation
    /// tells the call it came of already.
    pub(crate) fn noticed(
        &mut self,
        role: &str,
        timestamp: &Value,
        content: Value,
        exists: &dyn Fn(&Path) -> bool,
    ) {
        self.notice(
            &serde_json::json!({"type": role, "timestamp": timestamp, "message": {"content": content}}),
            exists,
        );
    }

    pub(crate) fn take(&mut self, v: &Value, exists: &dyn Fn(&Path) -> bool) {
        if let Some(delivered) = delivered_follow_up(v) {
            return self.take(&delivered, exists);
        }
        if v["type"] == "queue-operation" {
            return self.queueing(v);
        }
        self.turned(v);
        self.conversation.take(v);
        self.notice(v, exists);
    }

    fn notice(&mut self, v: &Value, exists: &dyn Fn(&Path) -> bool) {
        if conversation::is_thinking(v) {
            return;
        }
        let assistant = match v["type"].as_str() {
            Some("assistant") => true,
            Some("user") => false,
            _ => return,
        };
        self.now_ms = v["timestamp"].as_str().and_then(crate::time::epoch_ms);
        let origin = &v["origin"];
        if origin["kind"].as_str() == Some("peer")
            && let Some(name) = origin["name"].as_str()
        {
            self.peer(name, false);
        }
        // Text Claude Code put in the user's turn, as a skill's or a
        // command's, is not what was said.
        if v["isMeta"].as_bool() == Some(true) || from_the_system(v) {
            return;
        }
        if !assistant
            && origin["kind"].as_str() != Some("peer")
            && !is_incoming(&v["message"]["content"])
        {
            self.prompted(&v["message"]["content"]);
        }
        match &v["message"]["content"] {
            Value::String(s) => self.text(s, assistant, exists),
            Value::Array(items) => {
                for item in items {
                    match item["type"].as_str() {
                        Some("text") => {
                            if let Some(s) = item["text"].as_str() {
                                self.text(s, assistant, exists);
                            }
                        }
                        Some("tool_use") => self.tool_use(item),
                        Some("tool_result") => {
                            self.delivered(item, &v["toolUseResult"]);
                            self.tool_result(item);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// Forget the messages and what they link to, but not what waits in the
    /// queue, as a transcript read on only for its usage needs.
    pub(crate) fn clear_except_queue(&mut self) {
        let (queue, left) = (std::mem::take(&mut self.queue), self.left.take());
        self.clear();
        (self.queue, self.left) = (queue, left);
    }

    /// Forget every line taken in, as a transcript read again from its start
    /// needs.
    pub(crate) fn clear(&mut self) {
        *self = Collector::new(
            std::mem::take(&mut self.cwd),
            std::mem::take(&mut self.home),
        );
    }

    pub fn links(&self) -> Links {
        let mut sorted: Vec<&(u64, Link)> = self.found.values().collect();
        sorted.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let mut out = Links::default();
        for (_, link) in sorted {
            let group = match link.kind {
                Kind::Artifact => &mut out.artifacts,
                Kind::Url => &mut out.urls,
                Kind::File(touch) if is_image(&link.target) => {
                    if out.images.len() < KEPT {
                        out.images.push(ImageFile {
                            path: link.target.clone(),
                            touch,
                            at_ms: self.stamps.get(&link.target).copied(),
                        });
                    }
                    continue;
                }
                Kind::File(_) => &mut out.files,
            };
            if group.len() < KEPT {
                group.push(link.clone());
            }
        }
        let mut peers: Vec<&(u64, Peer)> = self.peers.values().collect();
        peers.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        out.peers = peers.into_iter().map(|(_, p)| p.clone()).collect();
        out.prompts = self.prompts.iter().rev().take(KEPT).cloned().collect();
        out
    }

    /// The assistant called tool `name` with `input`, for an agent whose
    /// records are not in Claude Code's shape.
    pub(crate) fn called(&mut self, id: &str, name: &str, input: &Value, at_ms: Option<u64>) {
        self.conversation.call(id, name, input, at_ms);
    }

    /// Call `id` is told by the calls it made instead.
    pub(crate) fn forget(&mut self, id: &str) {
        self.conversation.forget(id);
    }

    /// Call `id` returned `content`.
    pub(crate) fn returned(&mut self, id: &str, content: &Value, failed: bool) {
        self.conversation.returned(id, content, failed);
    }

    pub(crate) fn turn_error(&mut self, text: &str, at: Option<u64>) {
        self.conversation.turn_error(text, at);
    }

    pub fn messages(&self) -> Vec<tsumugi_model::conversation::Message> {
        self.conversation.messages.clone()
    }

    pub fn turn_start(&self) -> usize {
        self.conversation.turn_start
    }

    pub(crate) fn note_turn_boundary(&mut self) {
        self.conversation.end_turn();
        self.conversation.note_boundary();
    }

    /// The calls of the agent's own plan tools, oldest first.
    pub fn plans(&self) -> Vec<PlanCall> {
        self.conversation.plans.clone()
    }

    /// The pictures of the user's messages and of what calls returned; each is
    /// handed over once.
    pub fn pictures(&mut self) -> Pictures {
        Pictures {
            by_message: self.conversation.images.clone(),
            fresh: std::mem::take(&mut self.conversation.fresh),
        }
    }

    /// What the user typed that waits in the agent's queue, oldest first.
    pub fn queued(&self) -> Vec<String> {
        self.queue
            .iter()
            .filter(|(_, typed)| *typed)
            .map(|(text, _)| text.clone())
            .collect()
    }

    /// A record of what enters or leaves Claude Code's queue. One taken in
    /// during a turn or recalled into the editor leaves by what it said. Of
    /// one taken in as the next turn only that it left is told: what the user
    /// typed goes before the notices, and otherwise the oldest goes.
    fn queueing(&mut self, record: &Value) {
        let said = record["content"].as_str();
        match (record["operation"].as_str(), said) {
            (Some("enqueue"), Some(text)) => {
                let typed =
                    !text.starts_with("<task-notification>") && !text.starts_with("<channel");
                self.queue.push((text.to_string(), typed));
            }
            (Some("dequeue"), _) if !self.queue.is_empty() => {
                let typed = self.queue.iter().position(|(_, typed)| *typed);
                self.left = Some(self.queue.remove(typed.unwrap_or(0)).0);
            }
            (Some("remove" | "popAll"), Some(text)) => {
                if let Some(at) = self.queue.iter().position(|(queued, _)| queued == text) {
                    self.queue.remove(at);
                }
            }
            _ => {}
        }
    }

    /// The turn that began with what left the queue, which says what that was.
    /// What the user typed before it waits no more: Claude Code never comes
    /// back to an entry it passed over, as after it compacted.
    pub(crate) fn turned(&mut self, record: &Value) {
        if self.left.is_none() || record["type"] != "user" {
            return;
        }
        let said = said(&record["message"]["content"]);
        let said = said.trim();
        if said.is_empty() {
            return;
        }
        let same = |text: &str| text.trim() == said;
        if self.left.take().is_some_and(|left| same(&left)) {
            return;
        }
        if let Some(at) = self.queue.iter().position(|(text, _)| same(text)) {
            self.queue.remove(at);
            let mut place = 0;
            self.queue.retain(|(_, typed)| {
                place += 1;
                place > at || !typed
            });
        }
    }

    /// What the user said in a turn of `content`, kept as a prompt; a turn
    /// of tool results alone, or of what a command printed, says nothing.
    fn prompted(&mut self, content: &Value) {
        let text = without_reminders(&said(content));
        let text = text.trim();
        // Claude Code writes the commands typed, and what they printed, in
        // the user's turn, wrapped in tags of its own.
        if text.is_empty() || text.starts_with("<command-") || text.starts_with("<local-command") {
            return;
        }
        self.prompts.push(Prompt {
            turn: self.prompts.len() as u64 + 1,
            text: text.to_string(),
            at_ms: self.now_ms,
        });
    }

    fn text(&mut self, text: &str, assistant: bool, exists: &dyn Fn(&Path) -> bool) {
        if !assistant {
            self.addresses(&without_reminders(text), None);
            return;
        }
        let spans = self.addresses(text, None);
        let mut rest = text.to_string();
        for span in spans.into_iter().rev() {
            rest.replace_range(span, " ");
        }
        self.mentioned(&rest, exists);
    }

    fn tool_use(&mut self, item: &Value) {
        let input = &item["input"];
        let name = item["name"].as_str().unwrap_or_default();
        let touch = match name {
            "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => Some(Touch::Edited),
            "Read" => Some(Touch::Read),
            _ => None,
        };
        let path = input["file_path"]
            .as_str()
            .or_else(|| input["notebook_path"].as_str());
        if let (Some(touch), Some(path)) = (touch, path) {
            let target = self.resolve(path).to_string_lossy().into_owned();
            self.note(Link {
                kind: Kind::File(touch),
                target,
                title: None,
                line: None,
            });
        }
        let title = (name == "Artifact")
            .then(|| {
                input["title"].as_str().map(str::to_string).or_else(|| {
                    let stem = Path::new(path?).file_stem()?;
                    Some(stem.to_string_lossy().into_owned())
                })
            })
            .flatten();
        if let (Some(title), Some(id)) = (&title, item["id"].as_str()) {
            self.publishing.insert(id.to_string(), title.clone());
        }
        if name == "SendMessage"
            && let (Some(to), Some(id)) = (input["to"].as_str(), item["id"].as_str())
        {
            self.sending.insert(id.to_string(), to.to_string());
        }
        // An address inside a file the session writes is the file's, not the
        // conversation's; so is one in what it reads or searches for. A page
        // fetched comes back summarised for the conversation, so its stay.
        if matches!(name, "Read" | "Grep" | "Glob")
            && let Some(id) = item["id"].as_str()
        {
            self.reading.insert(id.to_string());
        }
        if touch.is_some() {
            return;
        }
        if item["unlinked"] == true {
            if let Some(id) = item["id"].as_str() {
                self.reading.insert(id.to_string());
            }
            return;
        }
        let mut texts = Vec::new();
        strings(input, &mut texts);
        for text in texts {
            self.addresses(head(text), title.as_deref());
        }
    }

    fn tool_result(&mut self, item: &Value) {
        if item["tool_use_id"]
            .as_str()
            .is_some_and(|id| self.reading.remove(id))
        {
            return;
        }
        let text = match &item["content"] {
            Value::String(s) => s.clone(),
            Value::Array(parts) => parts
                .iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            _ => return,
        };
        let title = item["tool_use_id"]
            .as_str()
            .and_then(|id| self.publishing.get(id))
            .cloned();
        self.addresses(head(&text), title.as_deref());
    }

    /// Note the session a message went to, once it was delivered to one. A
    /// message to an agent inside this session is pinned to that agent.
    fn delivered(&mut self, item: &Value, outcome: &Value) {
        let Some(to) = item["tool_use_id"]
            .as_str()
            .and_then(|id| self.sending.remove(id))
        else {
            return;
        };
        if outcome["success"].as_bool() == Some(true) && outcome["pin"].is_null() {
            self.peer(&to, true);
        }
    }

    fn peer(&mut self, name: &str, sent: bool) {
        let name = without_ref(name);
        if name.is_empty() {
            return;
        }
        self.count += 1;
        let (at, peer) = self.peers.entry(name.to_string()).or_insert_with(|| {
            (
                0,
                Peer {
                    name: name.to_string(),
                    sent: false,
                    received: false,
                },
            )
        });
        *at = self.count;
        if sent {
            peer.sent = true;
        } else {
            peer.received = true;
        }
    }

    /// Note every address in `text`, an artifact titled `title` when nothing
    /// nearer titles it; where each lies in `text`.
    fn addresses(&mut self, text: &str, title: Option<&str>) -> Vec<Range<usize>> {
        let found = urls(text);
        let mut spans = Vec::new();
        for (span, url, own) in found {
            let kind = if artifact_id(&url).is_some() {
                Kind::Artifact
            } else {
                Kind::Url
            };
            let title = match kind {
                Kind::Artifact => own.or_else(|| title.map(str::to_string)),
                _ => own,
            };
            self.note(Link {
                kind,
                target: url,
                title,
                line: None,
            });
            spans.push(span);
        }
        spans
    }

    fn mentioned(&mut self, text: &str, exists: &dyn Fn(&Path) -> bool) {
        let apart = |c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '`' | '"'
                        | '\''
                        | '('
                        | ')'
                        | '['
                        | ']'
                        | '<'
                        | '>'
                        | ','
                        | ';'
                        | '|'
                        | '*'
                        | '{'
                        | '}'
                )
        };
        for token in text.split(apart) {
            let token = token.trim_end_matches(['.', ':', '!', '?']);
            let (path, line) = split_line(token);
            if !looks_like_path(path) {
                continue;
            }
            let resolved = self.resolve(path);
            if exists(&resolved) {
                self.note(Link {
                    kind: Kind::File(Touch::Mentioned),
                    target: resolved.to_string_lossy().into_owned(),
                    title: None,
                    line,
                });
            }
        }
    }

    fn resolve(&self, path: &str) -> PathBuf {
        let joined = match path.strip_prefix("~/") {
            Some(rest) => self.home.join(rest),
            None => self.cwd.join(path),
        };
        let mut out = PathBuf::new();
        for c in joined.components() {
            match c {
                Component::CurDir => {}
                Component::ParentDir => {
                    out.pop();
                }
                other => out.push(other),
            }
        }
        out
    }

    fn note(&mut self, link: Link) {
        self.count += 1;
        if let (Kind::File(_), Some(at)) = (link.kind, self.now_ms) {
            self.stamps.insert(link.target.clone(), at);
        }
        let (group, key) = match link.kind {
            Kind::Artifact => (
                Group::Artifact,
                artifact_id(&link.target).unwrap_or_default().to_string(),
            ),
            Kind::Url => (Group::Url, link.target.clone()),
            Kind::File(_) => (Group::File, link.target.clone()),
        };
        match self.found.get_mut(&(group, key.clone())) {
            Some((at, old)) => {
                *at = self.count;
                if let (Kind::File(was), Kind::File(now)) = (old.kind, link.kind) {
                    old.kind = Kind::File(was.max(now));
                }
                old.target = link.target;
                old.title = link.title.or(old.title.take());
                old.line = link.line.or(old.line);
            }
            None => {
                self.found.insert((group, key), (self.count, link));
            }
        }
    }
}

/// The call `id` of another agent's file tool `name` on `path`, as the
/// collector reads Claude Code's own, with the whole of what the agent gave
/// it, so the conversation can draw the edit; none for a tool that is not
/// one of them, or a call that names no path.
pub(crate) fn file_call(id: &str, name: &str, input: &Value, path: Option<&str>) -> Option<Value> {
    let name = match name {
        "read" => "Read",
        "edit" => "Edit",
        "write" => "Write",
        _ => return None,
    };
    let mut given = input.as_object().cloned().unwrap_or_default();
    given.insert("file_path".into(), Value::String(path?.into()));
    Some(serde_json::json!({"type": "tool_use", "id": id, "name": name, "input": given}))
}

/// `call`, a call of another agent's, marked as one that names no link of the
/// conversation's own, as a command or a search does: what it is given and
/// what it finds are the contents of files and of the shell. It is still a
/// call of the conversation.
pub(crate) fn unlinked(mut call: Value) -> Value {
    call["unlinked"] = Value::Bool(true);
    call
}

#[cfg(test)]
pub(crate) mod tests;

/// The words of a turn of `content`.
fn said(content: &Value) -> String {
    let words: Vec<&str> = match content {
        Value::String(s) => vec![s.as_str()],
        Value::Array(items) => items
            .iter()
            .filter(|i| i["type"].as_str() == Some("text"))
            .filter_map(|i| i["text"].as_str())
            .collect(),
        _ => Vec::new(),
    };
    words.join("\n")
}

/// What the user typed while a turn ran, as Claude Code records it once the
/// turn takes it in: an attachment of its own, not a turn of the user's, so
/// the record is given the shape of the turn it stands for. A notice it
/// queues for a task that ended is recorded as a turn as well, and is not
/// read twice.
fn delivered_follow_up(record: &Value) -> Option<Value> {
    let queued = &record["attachment"];
    if record["type"] != "attachment"
        || queued["type"] != "queued_command"
        || queued["origin"]["kind"] != "human"
        || !matches!(queued["commandMode"].as_str(), None | Some("prompt"))
    {
        return None;
    }
    Some(serde_json::json!({
        "type": "user",
        "timestamp": record["timestamp"],
        "origin": {"kind": "human"},
        "promptSource": "queued",
        "message": {"role": "user", "content": queued["prompt"]},
    }))
}

pub(crate) fn is_incoming(content: &Value) -> bool {
    let envelope = |text: &str| tsumugi_model::conversation::incoming::recognizes(text.trim());
    content.as_str().is_some_and(envelope)
        || content.as_array().is_some_and(|parts| {
            parts
                .iter()
                .any(|p| p["text"].as_str().is_some_and(envelope))
        })
}

/// Whether `content` of a user record holds words, not only tool results.
fn has_user_text(content: &Value) -> bool {
    match content {
        Value::String(_) => true,
        Value::Array(parts) => parts.iter().any(|p| p["type"] == "text"),
        _ => false,
    }
}

/// Whether Claude Code put `record` in the user's turn itself, as the
/// notice that a background task ended: neither said by the user nor a
/// prompt of theirs.
pub(crate) fn from_the_system(record: &Value) -> bool {
    record["promptSource"] == "system"
        || record["origin"]["kind"] == "task-notification"
        || record["isCompactSummary"] == true
}

#[cfg(test)]
pub(crate) fn check_incoming(
    mut read: impl FnMut(&str) -> Vec<tsumugi_model::conversation::Message>,
) {
    use tsumugi_model::conversation::incoming::{self, Kind};
    for (raw, kind, body) in [
        (
            "[message] from 主担当 (9tyv) working in /work:\ncheck",
            Kind::Message,
            "check",
        ),
        (
            "[message] from 主担当 (9tyv) working in /work:\nworker_done\noutcome: succeeded\nsummary: fixed",
            Kind::Report,
            "worker_done\noutcome: succeeded\nsummary: fixed",
        ),
        ("[schedule]\ndaily", Kind::Schedule, "daily"),
        (
            "Message from Slack member U123 in the bound direct conversation.\n\nhello",
            Kind::Slack,
            "hello",
        ),
    ] {
        let messages = read(raw);
        assert_eq!(messages.len(), 1, "{raw}");
        let m = &messages[0];
        assert_eq!(m, &incoming::parse(raw, m.at_ms).unwrap());
        let source = m.incoming.as_ref().unwrap();
        assert_eq!(source.kind, kind);
        if matches!(kind, Kind::Message | Kind::Report) {
            assert_eq!(source.sender, "主担当");
            assert_eq!(source.code.as_deref(), Some("9tyv"));
        }
        assert_eq!(m.tool.as_ref().unwrap().output.as_deref(), Some(body));
    }
}
