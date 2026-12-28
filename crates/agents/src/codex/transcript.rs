//! Read Codex rollout records into the overview's shared link collector.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::links::{Collector, Links};
use serde_json::{Value, json};

use crate::ConversationReader;
use crate::tail::{Follow, Tail};

pub(super) fn thread_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

fn inside(dir: &Path, suffix: &str, depth: usize) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("rollout-") && n.ends_with(suffix))
        {
            return Some(entry.path());
        }
        if kind.is_dir()
            && depth > 0
            && let Some(path) = inside(&entry.path(), suffix, depth - 1)
        {
            return Some(path);
        }
    }
    None
}

fn modified(dir: &Path) -> Option<SystemTime> {
    dir.metadata().ok()?.modified().ok()
}

// After the first search, watch only the likely creation directories. A
// UUIDv7 dates the launch in UTC, but Codex files it by local calendar day.
fn directories(root: &Path, id: &str) -> Vec<PathBuf> {
    let sessions = root.join("sessions");
    let mut dirs = Vec::new();
    if let Ok(uuid) = uuid::Uuid::parse_str(id)
        && uuid.get_version_num() == 7
    {
        let day = (uuid.as_u128() >> 80) as i64 / 86_400_000;
        for d in [day, day - 1, day + 1] {
            let (y, m, d) = crate::time::civil_from_days(d);
            dirs.push(sessions.join(format!("{y:04}/{m:02}/{d:02}")));
        }
    }
    dirs.push(sessions);
    dirs.push(root.join("archived_sessions"));
    dirs
}

const RETRY: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Lookup {
    pub(super) path: Option<PathBuf>,
    watched: Vec<(PathBuf, Option<SystemTime>)>,
    retry: Option<Instant>,
}

impl Lookup {
    pub(super) fn resolve(&mut self, root: &Path, id: &str, now: Instant) -> Option<&Path> {
        if self.path.as_ref().is_some_and(|path| path.is_file()) {
            return self.path.as_deref();
        }
        if !thread_id(id) {
            return None;
        }
        let sessions = root.join("sessions");
        let mut search = self.retry.is_none_or(|at| now >= at);
        if self.watched.is_empty() {
            self.watched = directories(root, id)
                .into_iter()
                .map(|dir| (dir, None))
                .collect();
        }
        let suffix = format!("-{id}.jsonl");
        self.path = None;
        for (dir, at) in &mut self.watched {
            let current = modified(dir);
            if !search && *at == current {
                continue;
            }
            // When the whole tree first appears it may already contain a legacy rollout.
            if *dir == sessions && at.is_none() && current.is_some() {
                search = true;
            }
            *at = current;
            let depth = if *dir == sessions && search { 3 } else { 0 };
            if let Some(path) = inside(dir, &suffix, depth) {
                self.path = Some(path);
                break;
            }
        }
        if self.path.is_some() {
            self.retry = None;
            self.watched.clear();
        } else if search {
            self.retry = Some(now + RETRY);
        }
        self.path.as_deref()
    }

    pub(super) fn changed(&self) -> bool {
        self.retry.is_some_and(|at| Instant::now() >= at)
            || self.watched.iter().any(|(dir, at)| modified(dir) != *at)
    }
}

#[cfg(test)]
fn find(root: &Path, id: &str) -> Option<PathBuf> {
    Lookup::default()
        .resolve(root, id, Instant::now())
        .map(Path::to_owned)
}

pub(super) struct Transcript {
    children: super::subagents::Children,
    lookup: Lookup,
    locate: Option<(PathBuf, String)>,
    cwd: PathBuf,
    counting: bool,
    tail: Tail,
    found: Collector,
    results: HashSet<String>,
    /// The scripts of Codex's code mode still running, by the call's id,
    /// shown until a call they make is told.
    scripts: Vec<String>,
    /// How many web searches were taken in, which names the next: Codex
    /// gives none an id.
    searches: usize,
    metrics: super::metrics::Collector,
}

impl Transcript {
    fn new(path: PathBuf, cwd: &Path, home: &Path) -> Self {
        Self {
            lookup: Lookup {
                path: Some(path),
                ..Default::default()
            },
            children: Default::default(),
            locate: None,
            cwd: cwd.into(),
            counting: false,
            tail: Tail::default(),
            found: Collector::new(cwd, home),
            results: HashSet::new(),
            searches: 0,
            scripts: Vec::new(),
            metrics: super::metrics::Collector::default(),
        }
    }

    pub(super) fn open(root: PathBuf, id: String, cwd: &Path, home: &Path) -> Self {
        let mut reader = Self::new(PathBuf::new(), cwd, home);
        reader.lookup.path = None;
        reader.locate = Some((root, id));
        reader
    }

    fn refresh(&mut self) {
        let path = match &self.locate {
            Some((root, id)) => self.lookup.resolve(root, id, Instant::now()),
            None => self.lookup.path.as_deref(),
        };
        self.tail.read_at(path).feed(self);
    }

    // The shared collector owns address recognition, ordering and file labels.
    fn feed(&mut self, timestamp: &Value, role: &str, content: Value) {
        self.found.said(role, timestamp, content, &|p| p.is_file());
    }

    /// What the records imply was brought up, which the conversation tells
    /// by the call itself.
    fn notice(&mut self, timestamp: &Value, role: &str, content: Value) {
        self.found
            .noticed(role, timestamp, content, &|p| p.is_file());
    }

    /// The tool calls and results among the records, for the conversation.
    fn conversation_tool(&mut self, timestamp: &Value, payload: &Value) {
        let id = payload["call_id"].as_str().unwrap_or_default();
        let name = payload["name"].as_str().unwrap_or_default();
        let at_ms = timestamp.as_str().and_then(crate::time::epoch_ms);
        match payload["type"].as_str() {
            Some("function_call") => {
                let arguments = payload["arguments"].as_str().unwrap_or_default();
                let input = serde_json::from_str(arguments).unwrap_or_else(|_| json!(arguments));
                self.found.called(id, name, &input, at_ms);
            }
            Some("custom_tool_call") => {
                self.found.called(id, name, &payload["input"], at_ms);
                if name == "exec" && !id.is_empty() {
                    self.scripts.push(id.into());
                }
            }
            // What Codex searched, or opened, on the web, told once done.
            Some("web_search_call") => {
                let action = &payload["action"];
                let input: serde_json::Map<String, Value> = ["query", "url", "pattern"]
                    .into_iter()
                    .filter(|key| action[*key].is_string())
                    .map(|key| (key.to_string(), action[key].clone()))
                    .collect();
                let input = Value::Object(input);
                self.searches += 1;
                let id = format!("codex-web-search-{}", self.searches);
                self.found.called(&id, "web_search", &input, at_ms);
                self.found
                    .returned(&id, &json!(""), payload["status"] == "failed");
            }
            Some("function_call_output" | "custom_tool_call_output") => {
                self.scripts.retain(|s| s != id);
                self.found.returned(id, &payload["output"], false);
            }
            _ => {}
        }
    }

    /// A call a script of Codex's code mode made, told once it ended, for the
    /// conversation: a script is JavaScript, read by what it ran.
    fn conversation_item(&mut self, item: &Value, at_ms: Option<u64>) {
        let id = item["id"].as_str().unwrap_or_default();
        let failed = item["status"] == "failed";
        let (name, input, output) = match item["type"].as_str() {
            Some("CommandExecution") => {
                let command = match item["command"].as_array().map(Vec::as_slice) {
                    Some([_, flag, script]) if flag == "-lc" || flag == "-c" => {
                        script.as_str().unwrap_or_default().to_string()
                    }
                    Some(parts) => parts
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" "),
                    None => return,
                };
                (
                    "exec_command".to_string(),
                    json!({"command": command}),
                    item["aggregated_output"].clone(),
                )
            }
            Some("FileChange") => {
                let Some(changes) = item["changes"].as_object() else {
                    return;
                };
                ("apply_patch".to_string(), json!(patch(changes)), json!(""))
            }
            Some("McpToolCall") => (
                format!(
                    "mcp__{}__{}",
                    item["server"].as_str().unwrap_or_default(),
                    item["tool"].as_str().unwrap_or_default()
                ),
                item["arguments"].clone(),
                match &item["result"]["content"] {
                    Value::Null => item["error"].clone(),
                    content => content.clone(),
                },
            ),
            Some("ImageView") => (
                "view_image".to_string(),
                json!({"path": local_path(item["path"].as_str().unwrap_or_default())}),
                json!(""),
            ),
            _ => return,
        };
        // What the script ran tells it better than its JavaScript does.
        for script in std::mem::take(&mut self.scripts) {
            self.found.forget(&script);
        }
        self.found.called(id, &name, &input, at_ms);
        self.found.returned(id, &output, failed);
    }

    fn file(&mut self, timestamp: &Value, path: &str, edited: bool, cwd: &Path) {
        let path = local_path(path);
        let path = if path.starts_with("~/") {
            path
        } else {
            cwd.join(path).to_string_lossy().into_owned()
        };
        self.notice(
            timestamp,
            "assistant",
            json!([{"type":"tool_use",
            "name":if edited {"Edit"} else {"Read"}, "input":{"file_path":path}}]),
        );
    }
}

/// The changes a file change made, as a patch in Codex's own format.
fn patch(changes: &serde_json::Map<String, Value>) -> String {
    let mut out = String::from("*** Begin Patch\n");
    for (path, change) in changes {
        let path = local_path(path);
        let lines = |text: &str, mark: char| -> String {
            text.lines().map(|l| format!("{mark}{l}\n")).collect()
        };
        match change["type"].as_str() {
            Some("add") => {
                out.push_str(&format!("*** Add File: {path}\n"));
                out.push_str(&lines(change["content"].as_str().unwrap_or_default(), '+'));
            }
            Some("delete") => {
                out.push_str(&format!("*** Delete File: {path}\n"));
                out.push_str(&lines(change["content"].as_str().unwrap_or_default(), '-'));
            }
            _ => {
                out.push_str(&format!("*** Update File: {path}\n"));
                if let Some(moved) = change["move_path"].as_str() {
                    out.push_str(&format!("*** Move to: {}\n", local_path(moved)));
                }
                let diff = change["unified_diff"].as_str().unwrap_or_default();
                out.push_str(diff);
                if !diff.is_empty() && !diff.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
    }
    out.push_str("*** End Patch");
    out
}

fn local_path(path: &str) -> String {
    let Some(path) = path.strip_prefix("file://") else {
        return path.into();
    };
    let mut bytes = Vec::new();
    let mut rest = path.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        if first == b'%'
            && rest.len() >= 3
            && let (Some(a), Some(b)) = (
                (rest[1] as char).to_digit(16),
                (rest[2] as char).to_digit(16),
            )
        {
            bytes.push((a * 16 + b) as u8);
            rest = &rest[3..];
        } else {
            bytes.push(first);
            rest = tail;
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| path.into())
}

impl Follow for Transcript {
    fn restart(&mut self) {
        self.children = Default::default();
        self.found.clear();
        self.results.clear();
        self.scripts.clear();
        self.searches = 0;
        self.metrics = super::metrics::Collector::default();
    }

    fn take(&mut self, record: &Value) {
        self.metrics.feed(record);
        if self.counting {
            return;
        }
        self.children.take(record);
        let timestamp = &record["timestamp"];
        let payload = &record["payload"];
        match record["type"].as_str() {
            Some("response_item") => {
                self.conversation_tool(timestamp, payload);
                match payload["type"].as_str() {
                    Some("message") => {
                        let Some(role @ ("assistant" | "user")) = payload["role"].as_str() else {
                            return;
                        };
                        if let Some(parts) = payload["content"].as_array() {
                            let parts: Vec<_> = parts
                                .iter()
                                .filter_map(|p| match p["type"].as_str() {
                                    Some("input_text" | "output_text") => p["text"]
                                        .as_str()
                                        .map(|text| json!({"type":"text", "text":text})),
                                    _ => None,
                                })
                                .collect();
                            if role == "user" {
                                self.feed(timestamp, "user", json!(parts));
                            } else {
                                self.found.take(
                                    &json!({"type":role, "timestamp":timestamp,
                                "message":{"content":parts, "channel":payload["channel"],
                                    "phase":payload["phase"]}}),
                                    &|p| p.is_file(),
                                );
                            }
                        }
                    }
                    Some("reasoning") => {
                        let parts: Vec<_> = payload["summary"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|p| p["type"] == "summary_text")
                            .filter_map(|p| p["text"].as_str())
                            .map(|text| json!({"type":"thinking", "thinking":text}))
                            .collect();
                        self.feed(timestamp, "assistant", json!(parts));
                    }
                    Some("function_call")
                        if payload["name"]
                            .as_str()
                            .is_some_and(|n| n == "view_image" || n == "functions.view_image") =>
                    {
                        if let Some(args) = payload["arguments"]
                            .as_str()
                            .and_then(|s| serde_json::from_str::<Value>(s).ok())
                            && let Some(path) = args["path"].as_str()
                        {
                            self.file(timestamp, path, false, &self.cwd.clone());
                        }
                    }
                    Some("function_call") => {
                        let name = payload["name"].as_str().unwrap_or_default();
                        // Shell and filesystem results contain file contents, whose
                        // addresses are not part of the conversation's links.
                        if matches!(
                            name.rsplit('.').next().unwrap_or(name),
                            "exec"
                                | "exec_command"
                                | "shell"
                                | "shell_command"
                                | "write_stdin"
                                | "apply_patch"
                                | "read_file"
                                | "write_file"
                                | "edit_file"
                                | "grep"
                                | "list_directory"
                                | "search_files"
                        ) {
                            return;
                        }
                        if let Some(input) = payload["arguments"]
                            .as_str()
                            .and_then(|s| serde_json::from_str::<Value>(s).ok())
                        {
                            let id = &payload["call_id"];
                            self.notice(
                                timestamp,
                                "assistant",
                                json!([{"type":"tool_use", "id":id,
                            "name":name, "input":input}]),
                            );
                            if let Some(id) = id.as_str() {
                                self.results.insert(id.into());
                            }
                        }
                    }
                    Some("function_call_output") => {
                        if let Some(id) = payload["call_id"].as_str()
                            && self.results.remove(id)
                        {
                            self.notice(
                                timestamp,
                                "user",
                                json!([{"type":"tool_result", "tool_use_id":id,
                            "content":payload["output"]}]),
                            );
                        }
                    }
                    _ => {}
                }
            }
            Some("event_msg") => {
                if payload["type"] == "error" {
                    self.found.turn_error(
                        payload["message"].as_str().unwrap_or_default(),
                        timestamp.as_str().and_then(crate::time::epoch_ms),
                    );
                }
                let event = if payload["type"] == "item_completed" {
                    let at_ms = payload["started_at_ms"]
                        .as_u64()
                        .or_else(|| timestamp.as_str().and_then(crate::time::epoch_ms));
                    self.conversation_item(&payload["item"], at_ms);
                    &payload["item"]
                } else {
                    payload
                };
                match event["type"].as_str() {
                    Some("exec_command_end" | "CommandExecution") if event["exit_code"] == 0 => {
                        let cwd = event["cwd"]
                            .as_str()
                            .map(local_path)
                            .map(PathBuf::from)
                            .unwrap_or_else(|| self.cwd.clone());
                        if let Some(parsed) = event["parsed_cmd"].as_array() {
                            for cmd in parsed {
                                if cmd["type"] == "read"
                                    && let Some(path) = cmd["path"].as_str()
                                {
                                    self.file(timestamp, path, false, &cwd);
                                }
                            }
                        }
                    }
                    Some("view_image_tool_call" | "ImageView") => {
                        if let Some(path) = event["path"].as_str() {
                            self.file(timestamp, path, false, &self.cwd.clone());
                        }
                    }
                    Some("ImageGeneration") if event["status"] == "completed" => {
                        if let Some(path) = event["saved_path"].as_str() {
                            self.file(timestamp, path, true, &self.cwd.clone());
                        }
                    }
                    Some("WebSearch") => {
                        self.notice(
                            timestamp,
                            "user",
                            json!([{"type":"tool_result",
                            "content":event.to_string()}]),
                        );
                    }
                    Some("patch_apply_end" | "FileChange")
                        if event["success"] == true || event["status"] == "completed" =>
                    {
                        if let Some(changes) = event["changes"].as_object() {
                            for (path, change) in changes {
                                self.file(timestamp, path, true, &self.cwd.clone());
                                if let Some(moved) = change["move_path"].as_str() {
                                    self.file(timestamp, moved, true, &self.cwd.clone());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

impl ConversationReader for Transcript {
    fn stamp(&self) -> Option<u64> {
        self.children.stamp(self.lookup.path.as_deref()?)
    }

    fn stats_stamp(&self) -> Option<u64> {
        crate::tail::file_stamp(self.lookup.path.as_deref()?)
    }

    fn pictures(&mut self) -> crate::links::Pictures {
        self.found.pictures()
    }
    fn messages(&self) -> Vec<tsumugi_model::conversation::Message> {
        self.found.messages()
    }

    fn turn_start(&self) -> usize {
        self.found.turn_start()
    }

    fn plans(&self) -> Vec<crate::links::PlanCall> {
        self.found.plans()
    }
    fn stats(&self) -> tsumugi_model::ConversationStats {
        self.metrics.stats()
    }
    fn refresh_stats(&mut self) -> tsumugi_model::ConversationStats {
        if !self.counting {
            self.counting = true;
            self.found.clear();
            self.children = Default::default();
            self.results.clear();
            self.scripts.clear();
        }
        self.refresh();
        self.stats()
    }

    fn final_stats(&mut self) -> tsumugi_model::ConversationStats {
        self.lookup.retry = None;
        self.refresh_stats()
    }

    fn read(&mut self) -> Links {
        if self.counting {
            self.counting = false;
            self.tail = Tail::default();
            self.restart();
        }
        self.refresh();
        Links {
            agents: self
                .locate
                .as_ref()
                .map(|(root, id)| self.children.agents(root, id))
                .unwrap_or_default(),
            ..self.found.links()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::{Kind, Touch};
    use crate::testing::append;
    use serde_json::{Value, json};

    #[test]
    fn codex_errors_exclude_manual_aborts() {
        let d = std::path::Path::new("/w");
        let mut t = Transcript::new("path".into(), d, d);
        for payload in [
            json!({"type":"turn_aborted","reason":"interrupted"}),
            json!({"type":"error","message":"bad"}),
        ] {
            t.take(&json!({"type":"event_msg","payload":payload}));
        }
        let ms = t.messages();
        assert_eq!(ms.iter().filter(|m| m.turn_error).count(), 1);
        assert_eq!(ms.last().unwrap().text, "bad");
    }

    fn record(kind: &str, payload: Value) -> String {
        format!(
            "{}\n",
            json!({"timestamp":"2026-10-20T12:00:00Z", "type":kind, "payload":payload})
        )
    }

    fn message(role: &str, text: &str) -> String {
        record(
            "response_item",
            json!({"type":"message", "role":role,
            "content":[{"type":"output_text", "text":text}]}),
        )
    }

    #[test]
    fn conversation_uses_message_records_once_and_preserves_progress_channels() {
        let dir = tempfile::tempdir().unwrap();
        let mut reader = rollout(
            dir.path(),
            &[
                message("user", "Hello"),
                record(
                    "response_item",
                    json!({"type":"reasoning",
                    "summary":[{"type":"summary_text","text":"A recorded thought"}],
                    "encrypted_content":"unreadable"}),
                ),
                record(
                    "event_msg",
                    json!({"type":"user_message","message":"Hello"}),
                ),
                record(
                    "response_item",
                    json!({"type":"message","role":"assistant","channel":"analysis",
                "content":[{"type":"output_text","text":"private"}]}),
                ),
                record(
                    "response_item",
                    json!({"type":"message","role":"assistant","phase":"commentary",
                "content":[{"type":"output_text","text":"Checking"}]}),
                ),
                record(
                    "event_msg",
                    json!({"type":"agent_message","message":"Done"}),
                ),
                message("assistant", "Done"),
            ],
        );
        reader.read();
        let messages = reader.messages();
        assert_eq!(
            messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            ["Hello", "A recorded thought", "private", "Checking", "Done"]
        );
        assert!(messages[1].thinking);
        assert!(messages[2].thinking);
        assert!(!messages[3].thinking);
        assert!(!messages[4].thinking);
        reader.read();
        assert_eq!(reader.messages(), messages);
    }

    #[test]
    fn a_web_search_codex_made_is_a_call_of_the_conversation() {
        use tsumugi_model::conversation::tools::Kind as Work;
        let dir = tempfile::tempdir().unwrap();
        let mut reader = rollout(
            dir.path(),
            &[
                record(
                    "response_item",
                    json!({"type":"web_search_call", "status":"completed",
                        "action":{"type":"search", "query":"nvim-dbee drivers",
                            "queries":["nvim-dbee drivers"]}}),
                ),
                record(
                    "response_item",
                    json!({"type":"web_search_call", "status":"completed",
                        "action":{"type":"open_page", "url":"https://github.com/kndndrj/nvim-dbee"}}),
                ),
                record(
                    "response_item",
                    json!({"type":"web_search_call", "status":"completed",
                        "action":{"type":"find_in_page", "pattern":"driver"}}),
                ),
            ],
        );
        let links = reader.read();
        let tools = tools(&reader);
        assert_eq!(
            tools
                .iter()
                .map(|t| (Work::of(&t.name), t.summary.as_str(), t.output.is_some()))
                .collect::<Vec<_>>(),
            [
                (Work::Web, "nvim-dbee drivers", true),
                (Work::Web, "https://github.com/kndndrj/nvim-dbee", true),
                (Work::Web, "driver", true),
            ]
        );
        assert_ne!(tools[0].id, tools[1].id);
        assert!(links.urls.is_empty(), "{:?}", links.urls);
    }

    #[test]
    fn conversation_shows_function_and_custom_tool_calls_with_their_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let mut reader = rollout(
            dir.path(),
            &[
                message("user", "Run it"),
                record(
                    "response_item",
                    json!({"type":"function_call","name":"exec_command","call_id":"c1",
                    "arguments":"{\"cmd\":\"cargo test\"}"}),
                ),
                record(
                    "response_item",
                    json!({"type":"custom_tool_call","name":"exec","call_id":"c2",
                    "input":"text(1 + 1)"}),
                ),
                record(
                    "response_item",
                    json!({"type":"function_call_output","call_id":"c1","output":"ok"}),
                ),
                record(
                    "response_item",
                    json!({"type":"custom_tool_call_output","call_id":"c2",
                    "output":[{"type":"input_text","text":"2"}]}),
                ),
                message("assistant", "Done"),
            ],
        );
        reader.read();
        let messages = reader.messages();
        assert_eq!(messages.len(), 4);
        let first = messages[1].tool.as_ref().unwrap();
        assert_eq!(
            (first.summary.as_str(), first.output.as_deref()),
            ("cargo test", Some("ok"))
        );
        let second = messages[2].tool.as_ref().unwrap();
        assert_eq!(
            (second.name.as_str(), second.output.as_deref()),
            ("exec", Some("2"))
        );
        reader.read();
        assert_eq!(reader.messages(), messages);
    }

    #[test]
    fn a_question_codex_asks_is_read_with_the_answers_by_the_id_of_each_question() {
        let dir = tempfile::tempdir().unwrap();
        let asked = r#"{"questions":[{"header":"Key","id":"key","question":"Which key?","options":[{"label":"Ctrl-g","description":"same key"},{"label":"Alt-s","description":"near"}]},{"header":"Else","id":"else","question":"And?","options":[{"label":"No","description":"none"}]}]}"#;
        let mut reader = rollout(
            dir.path(),
            &[
                message("user", "Ask me"),
                record(
                    "response_item",
                    json!({"type":"function_call","name":"request_user_input",
                    "call_id":"q1","arguments":asked}),
                ),
            ],
        );
        reader.read();
        assert!(tools(&reader)[0].asks_still());
        append(
            &dir.path().join("rollout.jsonl"),
            &record(
                "response_item",
                json!({"type":"function_call_output","call_id":"q1",
                "output":r#"{"answers":{"key":{"answers":["Alt-s"]}}}"#}),
            ),
        );
        reader.read();
        let tool = &tools(&reader)[0];
        assert!(!tool.asks_still() && !tool.dismissed());
        assert_eq!(tool.questions().unwrap()[1].id, "else");
        assert_eq!(tool.answered(), [Some("Alt-s".into()), None]);
    }

    fn tools(reader: &Transcript) -> Vec<tsumugi_model::conversation::Tool> {
        reader
            .messages()
            .into_iter()
            .filter_map(|m| m.tool)
            .collect()
    }

    #[test]
    fn a_call_shows_once_and_what_is_noticed_only_for_links_is_no_call() {
        let dir = tempfile::tempdir().unwrap();
        let mut reader = rollout(
            dir.path(),
            &[
                record(
                    "response_item",
                    json!({"type":"function_call", "name":"web.run", "call_id":"web",
                "arguments":json!({"open":[{"ref_id":"https://requested.example"}]}).to_string()}),
                ),
                record(
                    "response_item",
                    json!({"type":"function_call_output", "call_id":"web", "output":"read"}),
                ),
                record(
                    "event_msg",
                    json!({"type":"exec_command_end", "exit_code":0,
                "cwd":dir.path(), "parsed_cmd":[{"type":"read", "path":"source.rs"}]}),
                ),
                record(
                    "event_msg",
                    json!({"type":"patch_apply_end", "success":true,
                "changes":{"source.rs":{"type":"update"}}}),
                ),
            ],
        );
        reader.read();
        let tools = tools(&reader);
        assert_eq!(
            tools
                .iter()
                .map(|t| (t.name.as_str(), t.output.as_deref()))
                .collect::<Vec<_>>(),
            [("web.run", Some("read"))]
        );
    }

    fn item(item: Value) -> String {
        record(
            "event_msg",
            json!({"type":"item_completed", "item":item, "started_at_ms":1_000_u64}),
        )
    }

    #[test]
    fn a_picture_a_call_returned_belongs_to_the_call() {
        let dir = tempfile::tempdir().unwrap();
        let mut reader = rollout(
            dir.path(),
            &[
                message("user", "Look"),
                item(
                    json!({"type":"McpToolCall", "id":"exec-1", "server":"web", "tool":"shot",
                    "arguments":{}, "status":"completed", "result":{"content":[
                        {"type":"text","text":"Taken"},
                        {"type":"image","data":"AAAA","mimeType":"image/png"}]}}),
                ),
                record(
                    "response_item",
                    json!({"type":"function_call","name":"view_image","call_id":"c1",
                    "arguments":"{\"path\":\"/w/a.png\"}"}),
                ),
                record(
                    "response_item",
                    json!({"type":"function_call_output","call_id":"c1","output":[
                        {"type":"input_image","image_url":"data:image/jpeg;base64,BBBB"}]}),
                ),
            ],
        );
        reader.read();
        let pictures = reader.pictures();
        let places: Vec<_> = pictures
            .by_message
            .iter()
            .map(|(at, n)| (*at, n.len()))
            .collect();
        assert_eq!(places, [(1, 1), (2, 1)]);
        assert_eq!(pictures.fresh.len(), 2);
    }

    #[test]
    fn a_script_shows_as_the_commands_edits_and_tools_it_ran() {
        let dir = tempfile::tempdir().unwrap();
        let mut reader = rollout(
            dir.path(),
            &[
                message("user", "Fix it"),
                record(
                    "response_item",
                    json!({"type":"custom_tool_call","name":"exec","call_id":"s1",
                    "input":"text(await tools.exec_command({cmd:\"cargo test\"}))"}),
                ),
            ],
        );
        reader.read();
        let running = tools(&reader);
        assert_eq!(
            running.len(),
            1,
            "a script shows while nothing it ran is told"
        );
        assert_eq!(
            (running[0].name.as_str(), running[0].output.as_deref()),
            ("exec", None)
        );

        let path = dir.path().join("rollout.jsonl");
        append(
            &path,
            &[
                item(json!({"type":"CommandExecution", "id":"exec-1",
                    "command":["/usr/bin/zsh","-lc","cargo test"], "status":"failed",
                    "exit_code":101, "aggregated_output":"boom"})),
                item(
                    json!({"type":"FileChange", "id":"exec-2", "status":"completed",
                    "changes":{
                        "/w/a.rs":{"type":"update","unified_diff":"@@ -1 +1 @@\n-a\n+b\n"},
                        "/w/new.rs":{"type":"add","content":"x\n"}}}),
                ),
                item(json!({"type":"McpToolCall", "id":"exec-3", "server":"docs",
                    "tool":"search", "arguments":{"query":"schema"}, "status":"completed",
                    "result":{"content":[{"type":"text","text":"hits"}]}})),
                item(json!({"type":"ImageView", "id":"exec-4", "path":"file:///w/shot.png"})),
                record(
                    "response_item",
                    json!({"type":"custom_tool_call_output","call_id":"s1",
                    "output":[{"type":"input_text","text":"Script completed"}]}),
                ),
                record(
                    "response_item",
                    json!({"type":"custom_tool_call","name":"exec","call_id":"s2",
                    "input":"text(1 + 1)"}),
                ),
                record(
                    "response_item",
                    json!({"type":"custom_tool_call_output","call_id":"s2","output":"2"}),
                ),
            ]
            .concat(),
        );
        reader.read();
        let tools = tools(&reader);
        let said: Vec<_> = tools
            .iter()
            .map(|t| (t.name.as_str(), t.summary.as_str(), t.failed))
            .collect();
        assert_eq!(
            said,
            [
                ("exec_command", "cargo test", true),
                ("apply_patch", "*** Begin Patch", false),
                ("mcp__docs__search", "schema", false),
                ("view_image", "/w/shot.png", false),
                ("exec", "text(1 + 1)", false),
            ]
        );
        assert_eq!(tools[0].output.as_deref(), Some("boom"));
        assert!(tools[0].input.contains("\"command\": \"cargo test\""));
        assert!(
            tools[1]
                .input
                .contains("*** Update File: /w/a.rs\n@@ -1 +1 @@\n-a\n+b\n")
        );
        assert!(tools[1].input.contains("*** Add File: /w/new.rs\n+x\n"));
        assert_eq!(tools[1].output.as_deref(), Some(""), "an edit told is done");
        assert_eq!(tools[2].output.as_deref(), Some("hits"));
        assert_eq!(
            tools[3].output.as_deref(),
            Some(""),
            "an image viewed is done"
        );
        assert_eq!(tools[4].output.as_deref(), Some("2"));
        let at = reader
            .messages()
            .iter()
            .find(|m| m.tool.is_some())
            .unwrap()
            .at_ms;
        assert_eq!(at, Some(1_000));
    }

    /// A reader of `records`, written as a rollout in `dir`.
    fn rollout(dir: &Path, records: &[String]) -> Transcript {
        let path = dir.join("rollout.jsonl");
        std::fs::write(&path, records.concat()).unwrap();
        Transcript::new(path, dir, dir)
    }

    #[test]
    fn replies_supply_artifacts_links_and_existing_files_but_instructions_do_not() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("report.md"), "report").unwrap();
        let mut reader = rollout(
            dir.path(),
            &[
                message("developer", "https://instructions.example"),
                record(
                    "response_item",
                    json!({"type":"reasoning", "text":"https://reasoning.example"}),
                ),
                message("user", "See https://user.example"),
                message(
                    "assistant",
                    "[Report](report.md:3) https://docs.example https://claude.ai/artifact/example",
                ),
            ],
        );
        let links = reader.read();
        assert_eq!(links.artifacts.len(), 1);
        assert_eq!(
            links
                .urls
                .iter()
                .map(|l| l.target.as_str())
                .collect::<Vec<_>>(),
            ["https://docs.example", "https://user.example"]
        );
        assert_eq!(links.files.len(), 1);
        assert_eq!(links.files[0].line, Some(3));
        assert_eq!(links.files[0].kind, Kind::File(Touch::Mentioned));
    }

    #[test]
    fn completed_tools_supply_images_reads_and_edits_without_indexing_file_contents() {
        let dir = tempfile::tempdir().unwrap();
        let mut reader = rollout(
            dir.path(),
            &[
                record(
                    "event_msg",
                    json!({"type":"exec_command_end", "exit_code":0,
                "cwd":dir.path(), "parsed_cmd":[{"type":"read", "path":"source.rs"}],
                "aggregated_output":"https://inside-file.example"}),
                ),
                record(
                    "event_msg",
                    json!({"type":"view_image_tool_call", "path":dir.path().join("shot.png")}),
                ),
                record(
                    "event_msg",
                    json!({"type":"patch_apply_end", "success":false,
                "changes":{"failed.rs":{"type":"add"}}}),
                ),
                record(
                    "event_msg",
                    json!({"type":"patch_apply_end", "success":true,
                "changes":{"source.rs":{"type":"update"}}}),
                ),
                record(
                    "event_msg",
                    json!({"type":"item_completed", "item":{
                "type":"CommandExecution", "exit_code":0,
                "cwd":format!("file://{}",dir.path().display()),
                "parsed_cmd":[{"type":"read", "path":"other.rs"}]}}),
                ),
                record(
                    "event_msg",
                    json!({"type":"item_completed", "item":{
                "type":"FileChange", "status":"completed",
                "changes":{"old.rs":{"type":"update", "move_path":"new.rs"}}}}),
                ),
            ],
        );
        let links = reader.read();
        assert!(links.urls.is_empty());
        assert_eq!(links.images.len(), 1);
        assert_eq!(links.images[0].touch, Touch::Read);
        assert!(links.images[0].at_ms.is_some());
        let files: Vec<_> = links
            .files
            .iter()
            .map(|l| {
                (
                    Path::new(&l.target).file_name().unwrap().to_str().unwrap(),
                    l.kind,
                )
            })
            .collect();
        assert!(files.contains(&("source.rs", Kind::File(Touch::Edited))));
        assert!(files.contains(&("other.rs", Kind::File(Touch::Read))));
        assert!(files.contains(&("new.rs", Kind::File(Touch::Edited))));
        assert!(!files.iter().any(|(p, _)| *p == "failed.rs"));
    }

    #[test]
    fn counting_long_conversations_releases_their_bodies() {
        let dir = tempfile::tempdir().unwrap();
        let body = "x".repeat(4096);
        let mut readers = Vec::new();
        for i in 0..8 {
            let path = dir.path().join(format!("{i}.jsonl"));
            std::fs::write(&path, message("assistant", &body).repeat(32)).unwrap();
            let mut reader = Transcript::new(path.clone(), dir.path(), dir.path());
            reader.refresh_stats();
            assert!(reader.messages().is_empty());
            append(
                &path,
                &record(
                    "event_msg",
                    json!({"type":"token_count","info":{
                "total_token_usage":{"input_tokens":10,"output_tokens":2}}}),
                ),
            );
            let counted = reader.refresh_stats();
            assert_eq!(counted.tokens.unwrap().total(), 12);
            reader.read();
            assert_eq!(reader.stats(), counted);
            readers.push(reader);
        }
        // Compare the same files with all readers shown (the old retention)
        // and with only usage requested. Scale the file and message counts above.
        let bytes = |readers: &[Transcript]| {
            readers
                .iter()
                .flat_map(|r| r.messages())
                .map(|m| m.text.len())
                .sum::<usize>()
        };
        assert_eq!(bytes(&readers), 8 * 32 * body.len());
        for reader in &mut readers {
            let shown = reader.stats();
            assert_eq!(reader.refresh_stats(), shown);
        }
        assert_eq!(bytes(&readers), 0);
    }

    #[test]
    fn conversation_metrics_follow_complete_rollout_appends_and_reset_on_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("metrics.jsonl");
        let usage = |n| {
            record(
                "event_msg",
                json!({"type":"token_count","info":{
            "total_token_usage":{"input_tokens":n,"output_tokens":2}}}),
            )
        };
        std::fs::write(&path, usage(10)).unwrap();
        let mut reader = Transcript::new(path.clone(), dir.path(), dir.path());
        reader.read();
        assert_eq!(reader.stats().tokens.unwrap().total(), 12);
        reader.read();
        assert_eq!(reader.stats().tokens.unwrap().total(), 12);
        let next = usage(20);
        append(&path, next.trim_end());
        reader.read();
        assert_eq!(reader.stats().tokens.unwrap().total(), 12);
        append(&path, "\n");
        reader.read();
        assert_eq!(reader.stats().tokens.unwrap().total(), 22);
        let replacement = dir.path().join("new.jsonl");
        std::fs::write(&replacement, usage(5)).unwrap();
        std::fs::rename(replacement, &path).unwrap();
        reader.read();
        assert_eq!(reader.stats().tokens.unwrap().total(), 7);
        std::fs::remove_file(&path).unwrap();
        reader.read();
        assert_eq!(reader.stats(), tsumugi_model::ConversationStats::default());
    }

    #[test]
    fn reads_follow_appends_complete_lines_replacement_and_removal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout.jsonl");
        let mut reader = Transcript::new(path.clone(), dir.path(), dir.path());
        assert!(reader.read().is_empty());
        let first = message("assistant", "https://first.example");
        std::fs::write(&path, first.trim_end()).unwrap();
        assert!(reader.read().is_empty());
        append(&path, "\n");
        assert_eq!(reader.read().urls.len(), 1);
        assert_eq!(reader.read().urls.len(), 1);
        append(&path, &message("assistant", "https://second.example"));
        assert_eq!(reader.read().urls[0].target, "https://second.example");
        let replacement = dir.path().join("replacement");
        std::fs::write(
            &replacement,
            message("assistant", "https://replacement.example"),
        )
        .unwrap();
        std::fs::rename(replacement, &path).unwrap();
        assert_eq!(reader.read().urls.len(), 1);
        assert_eq!(reader.read().urls[0].target, "https://replacement.example");
        std::fs::remove_file(path).unwrap();
        assert!(reader.read().is_empty());
    }

    #[test]
    fn discovery_matches_the_full_thread_id_in_active_and_archived_rollouts() {
        let dir = tempfile::tempdir().unwrap();
        let id = "01234567-89ab-cdef-0123-456789abcdef";
        let folder = dir.path().join("sessions/2026/10/20");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("rollout-2026-10-20T12-00-00-{id}.jsonl"));
        std::fs::write(&path, "").unwrap();
        assert_eq!(find(dir.path(), id), Some(path.clone()));
        assert_eq!(find(dir.path(), "abcdef"), None);
        assert_eq!(find(dir.path(), ""), None);
        let archive = dir.path().join("archived_sessions");
        std::fs::create_dir(&archive).unwrap();
        let archived = archive.join(path.file_name().unwrap());
        std::fs::rename(path, &archived).unwrap();
        assert_eq!(find(dir.path(), id), Some(archived));
    }

    #[test]
    fn a_reader_waits_for_its_own_rollout_and_follows_it_into_the_archive() {
        let dir = tempfile::tempdir().unwrap();
        let id = "01234567-89ab-cdef-0123-456789abcdef";
        let mut reader = Transcript::open(dir.path().into(), id.into(), dir.path(), dir.path());
        assert_eq!(reader.stamp(), None);
        assert!(reader.read().is_empty());
        let folder = dir.path().join("sessions/2026/10/20");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("rollout-now-{id}.jsonl"));
        std::fs::write(&path, message("assistant", "https://own.example")).unwrap();
        std::fs::write(
            folder.join("rollout-other.jsonl"),
            message("assistant", "https://other.example"),
        )
        .unwrap();
        assert_eq!(reader.read().urls[0].target, "https://own.example");
        let first = reader.stamp().unwrap();
        assert_eq!(reader.stamp(), Some(first));
        append(&path, &message("user", "more"));
        assert_ne!(reader.stamp().unwrap(), first);
        let archive = dir.path().join("archived_sessions");
        std::fs::create_dir(&archive).unwrap();
        std::fs::rename(&path, archive.join(path.file_name().unwrap())).unwrap();
        assert_eq!(reader.stamp(), None);
        assert_eq!(reader.read().urls.len(), 1);
        assert_eq!(reader.read().urls[0].target, "https://own.example");
    }

    #[test]
    fn file_uris_decode_escaped_paths_without_changing_literal_percent_names() {
        assert_eq!(
            local_path("file:///tmp/my%20file%E3%81%82.png"),
            "/tmp/my fileあ.png"
        );
        assert_eq!(local_path("/tmp/my%20file.png"), "/tmp/my%20file.png");
    }

    #[test]
    fn web_tool_links_are_collected_but_shell_commands_and_their_output_are_not() {
        let dir = tempfile::tempdir().unwrap();
        let mut reader = rollout(
            dir.path(),
            &[
                record(
                    "response_item",
                    json!({"type":"function_call", "name":"web.run", "call_id":"web",
                "arguments":json!({"open":[{"ref_id":"https://requested.example"}]}).to_string()}),
                ),
                record(
                    "response_item",
                    json!({"type":"function_call_output", "call_id":"web",
                "output":"Read https://result.example"}),
                ),
                record(
                    "response_item",
                    json!({"type":"function_call", "name":"exec_command", "call_id":"shell",
                "arguments":json!({"cmd":"echo https://written.example > file.txt"}).to_string()}),
                ),
                record(
                    "response_item",
                    json!({"type":"function_call_output", "call_id":"shell",
                "output":"https://file-content.example"}),
                ),
            ],
        );
        assert_eq!(
            reader
                .read()
                .urls
                .iter()
                .map(|l| l.target.as_str())
                .collect::<Vec<_>>(),
            ["https://result.example", "https://requested.example"]
        );
    }

    #[test]
    fn current_image_and_hosted_search_events_supply_their_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let mut reader = rollout(
            dir.path(),
            &[
                record(
                    "event_msg",
                    json!({"type":"item_completed", "item":{
                "type":"ImageView", "path":format!("file://{}/view.png", dir.path().display())}}),
                ),
                record(
                    "event_msg",
                    json!({"type":"item_completed", "item":{
                "type":"ImageGeneration", "status":"completed", "saved_path":dir.path().join("made.png")}}),
                ),
                record(
                    "event_msg",
                    json!({"type":"item_completed", "item":{
                "type":"WebSearch", "action":{"type":"open_page", "url":"https://opened.example"}}}),
                ),
            ],
        );
        let links = reader.read();
        assert_eq!(links.images.len(), 2);
        assert_eq!(links.images[0].touch, Touch::Edited);
        assert_eq!(links.images[1].touch, Touch::Read);
        assert_eq!(links.urls[0].target, "https://opened.example");
    }

    #[test]
    fn the_plan_the_agent_wrote_is_kept_whole_and_each_call_once() {
        let dir = tempfile::tempdir().unwrap();
        let plan = |steps: &[(&str, &str)], id: &str| {
            let steps: Vec<_> = steps
                .iter()
                .map(|(step, status)| json!({"step": step, "status": status}))
                .collect();
            record(
                "response_item",
                json!({"type":"function_call", "name":"update_plan", "call_id":id,
                "arguments": json!({"plan": steps}).to_string()}),
            )
        };
        let mut reader = rollout(
            dir.path(),
            &[
                message("user", "go"),
                plan(&[("a", "in_progress")], "p1"),
                plan(&[("a", "completed"), ("b", "pending")], "p2"),
            ],
        );
        reader.read();
        reader.read();
        let plans = reader.plans();
        assert_eq!(
            plans.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["p1", "p2"]
        );
        assert_eq!(plans[1].tool, "update_plan");
        assert_eq!(plans[1].input["plan"][1]["step"], "b");
    }

    #[test]
    fn incoming_envelopes() {
        crate::links::check_incoming(|raw| {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join("rollout.jsonl");
            std::fs::write(&path, message("user", raw)).unwrap();
            let mut r = Transcript::new(path, root.path(), root.path());
            r.read();
            r.messages()
        });
    }

    #[test]
    fn a_turn_begun_by_a_tsumugi_message_does_not_inherit_await_reply_and_stays_hidden() {
        use tsumugi_model::conversation::reply::awaits_reply;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout.jsonl");
        let judged = |reader: &mut Transcript| {
            reader.read();
            let ms = reader.messages();
            awaits_reply(&ms[reader.turn_start().min(ms.len())..])
        };
        std::fs::write(
            &path,
            [
                message("user", "Start"),
                record(
                    "response_item",
                    json!({"type":"function_call","name":"mcp__tsumugi__await_reply","call_id":"a1","arguments":"{}"}),
                ),
                record(
                    "response_item",
                    json!({"type":"function_call_output","call_id":"a1","output":"Noted"}),
                ),
                message("assistant", "Tell me which option."),
            ]
            .concat(),
        )
        .unwrap();
        let mut reader = Transcript::new(path.clone(), dir.path(), dir.path());
        assert!(judged(&mut reader));

        // Boundary with no reply yet keeps the wait.
        append(
            &path,
            &record(
                "response_item",
                json!({"type":"message","role":"user",
                    "content":[{"type":"input_text","text":"[message] from worker (w1) working in /w:\nworker_done\noutcome: succeeded\nsummary: fixed"}]}),
            ),
        );
        assert!(judged(&mut reader));

        // Script executed and forgotten in the notification turn keeps turn_start aligned.
        append(
            &path,
            &[
                record(
                    "response_item",
                    json!({"type":"custom_tool_call","name":"exec","call_id":"s1","input":"1+1"}),
                ),
                item(json!({"type":"CommandExecution","id":"e1","command":["/bin/sh","-lc","true"],"status":"completed","exit_code":0,"aggregated_output":""})),
                record(
                    "response_item",
                    json!({"type":"custom_tool_call_output","call_id":"s1","output":"done"}),
                ),
                message("assistant", "The worker finished; nothing left."),
            ]
            .concat(),
        );
        assert!(!judged(&mut reader));
        assert!(
            reader
                .messages()
                .iter()
                .all(|m| !m.text.contains("[message] from "))
        );

        // Next notification turn ends with a question and waits again.
        append(
            &path,
            &[
                record(
                    "response_item",
                    json!({"type":"message","role":"user",
                        "content":[{"type":"input_text","text":"[message] from peer (p1) working in /w:\ncheck"}]}),
                ),
                message("assistant", "Should I merge now?"),
            ]
            .concat(),
        );
        assert!(judged(&mut reader));

        // Replacing the rollout resets turn_start cleanly.
        std::fs::write(
            &path,
            [message("user", "Fresh"), message("assistant", "Done.")].concat(),
        )
        .unwrap();
        assert!(!judged(&mut reader));
        assert_eq!(reader.turn_start(), 0);
    }
}

#[cfg(test)]
mod lookup_tests {
    use super::*;
    use std::time::Instant;

    const ID: &str = "00000000-0000-7000-8000-000000000001";

    fn write(root: &Path, dir: &str, id: &str) -> PathBuf {
        let dir = root.join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("rollout-test-{id}.jsonl"));
        std::fs::write(&path, "").unwrap();
        path
    }

    #[test]
    fn the_utc_day_and_its_neighbours_precede_the_general_search() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let flat = write(root, "sessions", ID);
        let yesterday = write(root, "sessions/1969/12/31", ID);
        let tomorrow = write(root, "sessions/1970/01/02", ID);
        let today = write(root, "sessions/1970/01/01", ID);
        for expected in [today, yesterday, tomorrow, flat] {
            assert_eq!(find(root, ID).as_ref(), Some(&expected));
            std::fs::remove_file(expected).unwrap();
        }
    }

    #[test]
    fn an_active_rollout_outside_the_expected_dates_still_precedes_the_archive() {
        let root = tempfile::tempdir().unwrap();
        let active = write(root.path(), "sessions/2000/01/01", ID);
        write(root.path(), "archived_sessions", ID);
        assert_eq!(find(root.path(), ID), Some(active));
    }

    #[test]
    fn a_new_day_directory_is_checked_during_the_retry_interval() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("sessions")).unwrap();
        let mut lookup = Lookup::default();
        let now = Instant::now();
        assert_eq!(lookup.resolve(root.path(), ID, now), None);
        let path = write(root.path(), "sessions/1970/01/02", ID);
        assert_eq!(lookup.resolve(root.path(), ID, now), Some(path.as_path()));
    }

    #[test]
    fn a_remembered_location_wins_until_it_disappears() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let mut lookup = Lookup::default();
        let now = Instant::now();
        let old = write(root, "sessions/2000/01/01", ID);
        assert_eq!(lookup.resolve(root, ID, now), Some(old.as_path()));
        let new = write(root, "sessions/1970/01/01", ID);
        assert_eq!(lookup.resolve(root, ID, now), Some(old.as_path()));
        std::fs::remove_file(old).unwrap();
        assert_eq!(lookup.resolve(root, ID, now), Some(new.as_path()));
        std::fs::remove_file(new).unwrap();
        let archive = write(root, "archived_sessions", ID);
        assert_eq!(lookup.resolve(root, ID, now), Some(archive.as_path()));
    }

    #[test]
    fn counting_ignores_a_pending_child_lookup_until_the_next_full_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let child = "01234567-89ab-cdef-0123-456789abcdef";
        let parent = write(root, "sessions", ID);
        let started = json!({"type":"event_msg","payload":{"type":"item_completed",
            "item":{"type":"SubAgentActivity","kind":"started","agent_thread_id":child}}});
        std::fs::write(&parent, format!("{started}\n")).unwrap();
        let mut reader = Transcript::open(root.into(), ID.into(), root, root);
        assert!(reader.read().agents.is_empty());

        let before = reader.stats_stamp().unwrap();
        let path = write(root, "archived_sessions", child);
        let meta = json!({"type":"session_meta","payload":{"id":child,
            "source":{"subagent":{"thread_spawned_from_id":ID}}}});
        std::fs::write(path, format!("{meta}\n")).unwrap();
        assert_eq!(reader.stamp(), None);
        assert_eq!(reader.stats_stamp(), Some(before));
        reader.refresh_stats();
        assert_eq!(reader.stats_stamp(), Some(before));
        crate::testing::append(&parent, "{}\n");
        assert_ne!(reader.stats_stamp().unwrap(), before);
        assert_eq!(reader.read().agents.len(), 1);
    }

    #[test]
    fn the_final_count_retries_a_missing_rollout_before_the_deadline() {
        for id in [ID, "01234567-89ab-cdef-0123-456789abcdef"] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            std::fs::create_dir_all(root.join("sessions/2000/01/01")).unwrap();
            let mut reader = Transcript::open(root.into(), id.into(), root, root);
            assert!(reader.refresh_stats().tokens.is_none());
            let path = write(root, "sessions/2000/01/01", id);
            let usage = json!({"type":"event_msg","payload":{"type":"token_count",
                "info":{"total_token_usage":{"input_tokens":10,"output_tokens":2}}}});
            std::fs::write(path, format!("{usage}\n")).unwrap();
            assert_eq!(reader.final_stats().tokens.unwrap().total(), 12);
        }
    }

    #[test]
    fn a_miss_delays_only_the_general_search_and_retries_even_legacy_ids() {
        for id in [ID, "01234567-89ab-cdef-0123-456789abcdef"] {
            let root = tempfile::tempdir().unwrap();
            let root = root.path();
            std::fs::create_dir_all(root.join("sessions/2000/01/01")).unwrap();
            let mut lookup = Lookup::default();
            let now = Instant::now();
            assert_eq!(lookup.resolve(root, id, now), None);
            let path = write(root, "sessions/2000/01/01", id);
            assert_eq!(lookup.resolve(root, id, now), None);
            assert_eq!(lookup.resolve(root, id, now + RETRY), Some(path.as_path()));
        }
    }
}
