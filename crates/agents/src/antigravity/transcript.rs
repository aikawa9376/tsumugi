//! Read an Antigravity CLI transcript into the shared link collector and
//! conversation stats as the file grows.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use tsumugi_model::ConversationStats;

use super::subagents::Assignment;
use crate::ConversationReader;
use crate::links::{Collector, Links};
use crate::tail::{Follow, Tail};

pub(super) struct Transcript {
    children: super::subagents::Children,
    root: PathBuf,
    id: String,
    encoded_args: bool,
    counting: bool,
    tail: Tail,
    found: Collector,
    stats: ConversationStats,
    /// How many calls were taken in, which names the next.
    calls: usize,
    /// Tool call ids waiting for their `GENERIC` result records, oldest first.
    open: VecDeque<(String, Option<Assignment>)>,
}

impl Transcript {
    /// The reader of the conversation `id`, kept under `root`, of a session
    /// in `cwd`, `~` standing for `home`.
    pub(super) fn open(root: PathBuf, id: String, cwd: &Path, home: &Path) -> Self {
        Self {
            children: super::subagents::Children::new(root.clone(), id.clone()),
            root,
            id,
            encoded_args: false,
            counting: false,
            tail: Tail::default(),
            found: Collector::new(cwd, home),
            stats: ConversationStats::default(),
            calls: 0,
            open: VecDeque::new(),
        }
    }

    fn active(&self) -> (bool, Option<PathBuf>) {
        let full = super::past::transcript_full_path(&self.root, &self.id);
        let encoded_args = !full.is_file();
        let path = if encoded_args {
            super::past::transcript(&self.root, &self.id)
        } else {
            Some(full)
        };
        (encoded_args, path)
    }

    fn refresh(&mut self) {
        let (encoded_args, path) = self.active();
        if self.encoded_args != encoded_args {
            self.tail = Tail::default();
            self.restart();
            self.encoded_args = encoded_args;
        }
        self.tail.read_at(path.as_deref()).feed(self);
    }

    /// Close any tool calls that did not receive a `GENERIC` result before the
    /// next turn so none are left stuck running.
    fn close_open(&mut self) {
        while let Some((id, _)) = self.open.pop_front() {
            self.found.returned(&id, &json!(""), false);
        }
    }
}

/// Normalize an Antigravity tool call into Claude Code's tool shape so the
/// shared collector recognizes file reads/edits, commands, and summaries.
fn normalize_tool(raw_name: &str, raw_args: &Value, encoded_args: bool) -> (String, Value) {
    let mut map = raw_args.as_object().cloned().unwrap_or_default();
    // Only the compact transcript JSON-encodes each argument separately.
    if encoded_args {
        for value in map.values_mut() {
            if let Some(text) = value.as_str()
                && let Ok(decoded) = serde_json::from_str(text)
            {
                *value = decoded;
            }
        }
    }
    let name = match raw_name {
        "read_file" => {
            if let Some(path) = map.get("Path").cloned() {
                map.entry("file_path".to_string()).or_insert(path);
            }
            "Read".to_string()
        }
        "write_file" => {
            moved(&mut map, "Path", "file_path");
            moved(&mut map, "Content", "content");
            "Write".to_string()
        }
        "edit_file" => {
            moved(&mut map, "Path", "file_path");
            moved(&mut map, "Target", "old_string");
            moved(&mut map, "Replacement", "new_string");
            if let Some(Value::Array(edits)) = map.remove("Edits") {
                let edits = edits.into_iter().map(|mut e| {
                    if let Some(e) = e.as_object_mut() {
                        moved(e, "Target", "old_string");
                        moved(e, "Replacement", "new_string");
                    }
                    e
                });
                map.insert("edits".into(), Value::Array(edits.collect()));
            }
            "Edit".to_string()
        }
        "list_dir" => {
            if let Some(dir) = map.get("DirectoryPath").cloned() {
                map.entry("path".to_string()).or_insert(dir);
            }
            "list_dir".to_string()
        }
        // The tool a call of the agent's MCP client reached, by the name the
        // conversation tells MCP tools by.
        "call_mcp_tool" => {
            let named = |key: &str| map.get(key).and_then(Value::as_str).map(str::to_string);
            if let (Some(server), Some(tool)) = (named("ServerName"), named("ToolName")) {
                let arguments = map.remove("Arguments").unwrap_or_default();
                return (format!("mcp__{server}__{tool}"), arguments);
            }
            "call_mcp_tool".to_string()
        }
        "run_command" => {
            if let Some(cmd) = map.get("CommandLine").cloned() {
                map.entry("command".to_string()).or_insert(cmd);
            }
            "Bash".to_string()
        }
        other => {
            if let Some(path) = map.get("Path").cloned() {
                map.entry("path".to_string()).or_insert(path);
            }
            if let Some(cmd) = map.get("CommandLine").cloned() {
                map.entry("command".to_string()).or_insert(cmd);
            }
            other.to_string()
        }
    };
    (name, Value::Object(map))
}

/// The pictures a call returned, which Antigravity keeps as files beside the
/// transcript.
fn looked_at(media: &Value) -> impl Iterator<Item = Value> + '_ {
    media
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| {
            m["mime_type"]
                .as_str()
                .is_some_and(|t| t.starts_with("image/"))
        })
        .filter_map(|m| m["uri"].as_str())
        // Written as an address or as a bare path.
        .map(|uri| match uri.strip_prefix("file://") {
            Some(path) => super::past::percent_decode(path),
            None => uri.to_string(),
        })
        .filter(|path| path.starts_with('/') && Path::new(path).is_file())
        .map(|path| json!({"type": "image", "path": path}))
}

/// The value of `from` under the name `to`, where Claude Code's shape has
/// one; the agent's own name is no longer kept beside it.
fn moved(map: &mut Map<String, Value>, from: &str, to: &str) {
    if let Some(value) = map.remove(from) {
        map.entry(to.to_string()).or_insert(value);
    }
}

impl Follow for Transcript {
    fn restart(&mut self) {
        self.children.restart();
        self.found.clear();
        self.stats = ConversationStats::default();
        self.calls = 0;
        self.open.clear();
    }

    fn take(&mut self, record: &Value) {
        let timestamp = &record["created_at"];
        let at_ms = timestamp.as_str().and_then(crate::time::epoch_ms);
        match record["type"].as_str() {
            Some("COMPACTION") => self.stats.context_used = None,
            Some("USER_INPUT") => {
                self.close_open();
                let Some(content) = record["content"].as_str() else {
                    return;
                };
                let super::past::Request { text, messages } = super::past::request(content);
                if text.is_empty() && self.counting {
                    return;
                }
                if text.is_empty() {
                    if !messages.is_empty() {
                        self.found.note_turn_boundary();
                    }
                } else {
                    if !tsumugi_model::conversation::incoming::recognizes(text) {
                        self.stats.user_turns += 1;
                        if at_ms.is_some() {
                            self.stats.last_user_ms = at_ms;
                        }
                    }
                    if self.counting {
                        return;
                    }
                    self.found.said(
                        "user",
                        timestamp,
                        json!([{"type": "text", "text": text}]),
                        &|p| p.is_file(),
                    );
                }
                for body in messages {
                    if tsumugi_model::conversation::incoming::recognizes(body) {
                        self.found
                            .said("user", timestamp, json!(body), &|p| p.is_file());
                    }
                }
            }
            Some("PLANNER_RESPONSE") => {
                self.close_open();
                if let Some(model) = record["model"].as_str().filter(|m| !m.is_empty()) {
                    self.stats.note_model(
                        model,
                        tsumugi_model::fixed_effort(tsumugi_model::Agent::Antigravity, model),
                    );
                }
                crate::count_call(
                    &mut self.stats,
                    record["input_tokens"].as_u64(),
                    record["output_tokens"].as_u64(),
                    record["cache_read_tokens"].as_u64(),
                    None,
                );

                if self.counting {
                    if let Some(calls) = record["tool_calls"].as_array() {
                        self.stats.tool_calls +=
                            calls.iter().filter(|call| call["name"].is_string()).count() as u64;
                    }
                    return;
                }
                let diagnostic = match record["status"].as_str() {
                    Some("CANCELLED" | "CANCELED" | "ABORTED") => None,
                    status => record["error"]
                        .as_str()
                        .or_else(|| record["error"]["message"].as_str())
                        .filter(|text| !text.trim().is_empty())
                        .or_else(|| {
                            record["content"]
                                .as_str()
                                .filter(|_| status == Some("ERROR"))
                        }),
                };
                let mut parts = Vec::new();
                if let Some(thinking) = record["thinking"].as_str().filter(|t| !t.trim().is_empty())
                {
                    parts.push(json!({"type": "thinking", "thinking": thinking.trim()}));
                }
                if let Some(content) = record["content"]
                    .as_str()
                    .filter(|t| !t.trim().is_empty() && Some(t.trim()) != diagnostic.map(str::trim))
                {
                    parts.push(json!({"type": "text", "text": content}));
                }
                if let Some(calls) = record["tool_calls"].as_array() {
                    for call in calls {
                        let Some(raw_name) = call["name"].as_str() else {
                            continue;
                        };
                        self.calls += 1;
                        self.stats.tool_calls += 1;
                        let id = format!("antigravity-{}", self.calls);
                        let (name, input) =
                            normalize_tool(raw_name, &call["args"], self.encoded_args);
                        let assignment =
                            (raw_name == "invoke_subagent").then(|| Assignment::new(&input));
                        self.open.push_back((id.clone(), assignment));
                        parts.push(json!({
                            "type": "tool_use",
                            "id": id,
                            "name": name,
                            "input": input,
                        }));
                    }
                }
                if !parts.is_empty() {
                    self.found
                        .said("assistant", timestamp, json!(parts), &|p| p.is_file());
                }
                if let Some(text) = diagnostic {
                    self.found.turn_error(text, at_ms);
                }
            }
            Some("GENERIC") => {
                if let Some((id, assignment)) = self.open.pop_front() {
                    let content = record["content"].as_str().unwrap_or_default();
                    let failed = matches!(
                        record["status"].as_str(),
                        Some("ERROR" | "FAILED" | "CANCELLED")
                    );
                    if !failed && let Some(assignment) = assignment {
                        self.children.created(assignment, content, at_ms);
                    }
                    let mut parts = vec![json!({"type": "text", "text": content})];
                    parts.extend(looked_at(&record["media"]));
                    self.found.returned(&id, &json!(parts), failed);
                }
            }
            _ => {}
        }
    }
}

impl ConversationReader for Transcript {
    fn stamp(&self) -> Option<u64> {
        let (encoded_args, path) = self.active();
        let mut hash = DefaultHasher::new();
        encoded_args.hash(&mut hash);
        crate::tail::file_stamp(&path?).hash(&mut hash);
        self.children.stamp(&mut hash)?;
        Some(hash.finish())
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

    fn stats(&self) -> ConversationStats {
        self.stats.clone()
    }

    fn refresh_stats(&mut self) -> tsumugi_model::ConversationStats {
        if !self.counting {
            self.counting = true;
            self.found.clear();
            self.children.restart();
            self.open.clear();
        }
        self.refresh();
        self.stats()
    }

    fn read(&mut self) -> Links {
        if self.counting {
            self.counting = false;
            self.tail = Tail::default();
            self.restart();
        }
        self.refresh();
        Links {
            agents: self.children.agents(),
            ..self.found.links()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::append;
    use tsumugi_model::conversation::Role;
    use tsumugi_model::links::{Kind, Touch};

    #[test]
    fn stamp_tracks_summaries_and_child_logs_and_retries_locked_reads() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        kept(root, "parent", &[]);
        let mut t = Transcript::open(root.into(), "parent".into(), root, root);
        let initial = t.stamp().unwrap();
        let db = rusqlite::Connection::open(root.join("conversation_summaries.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE conversation_summaries AS SELECT
            'child' AS conversation_id,'parent' AS parent_conversation_id,'' AS spawner_conversation_id,
            'Read' AS agent_name,'RUNNING' AS status,0 AS killed,0 AS not_fully_idle,
            0 AS has_waiting_steps,NULL AS last_modified_time;
            BEGIN EXCLUSIVE;",
        ).unwrap();
        assert_ne!(initial, t.stamp().unwrap());
        assert!(t.read().agents.is_empty());
        assert_eq!(t.stamp(), None);
        db.execute_batch("ROLLBACK").unwrap();
        assert_eq!(t.read().agents.len(), 1);
        let missing = t.stamp().unwrap();
        let child = kept(root, "child", &[]);
        let created = t.stamp().unwrap();
        assert_ne!(missing, created);
        append(&child, "{}\n");
        let appended = t.stamp().unwrap();
        assert_ne!(created, appended);
        assert_eq!(t.stamp(), Some(appended));
        db.execute_batch("CREATE TABLE extra(x)").unwrap();
        let changed = t.stamp().unwrap();
        assert_ne!(appended, changed);
        drop(db);
        std::fs::write(root.join("conversation_summaries.db-wal"), "wal").unwrap();
        assert_ne!(changed, t.stamp().unwrap());
    }

    #[test]
    fn stamp_follows_the_transcript() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut t = Transcript::open(root.into(), "c1".into(), root, root);
        t.read();
        assert_eq!(t.stamp(), None);
        let path = kept(root, "c1", &[]);
        t.read();
        let initial = t.stamp().unwrap();
        assert_eq!(t.stamp(), Some(initial));
        append(&path, "{}\n");
        let appended = t.stamp().unwrap();
        assert_ne!(initial, appended);
        std::fs::write(&path, "").unwrap();
        let rewritten = t.stamp().unwrap();
        assert_ne!(appended, rewritten);
        let full = path.with_file_name("transcript_full.jsonl");
        std::fs::hard_link(&path, &full).unwrap();
        assert_ne!(t.stamp().unwrap(), rewritten);
        std::fs::remove_file(full).unwrap();
        assert_eq!(t.stamp(), Some(rewritten));
        std::fs::remove_file(path).unwrap();
        assert_eq!(t.stamp(), None);
    }

    #[test]
    fn latest_context_counts_cached_input_once() {
        let d = std::path::Path::new("/w");
        let mut t = Transcript::open(d.into(), "id".into(), d, d);
        t.take(&json!({"type":"PLANNER_RESPONSE","input_tokens":500}));
        t.take(&json!({"type":"PLANNER_RESPONSE","input_tokens":10,"cache_read_tokens":2,"output_tokens":90}));
        t.take(&json!({"type":"PLANNER_RESPONSE"}));
        assert_eq!(t.stats.context_used, Some(12));
        t.take(&json!({"type":"COMPACTION"}));
        assert_eq!(t.stats.context_used, None);
        t.take(&json!({"type":"PLANNER_RESPONSE","input_tokens":5}));
        assert_eq!(t.stats.context_used, Some(5));
        t.restart();
        assert_eq!(t.stats.context_used, None);
    }

    #[test]
    fn a_planner_error_repeated_as_content_stays_beside_its_calls() {
        let d = std::path::Path::new("/w");
        let mut t = Transcript::open(d.into(), "id".into(), d, d);
        t.take(&json!({"type":"PLANNER_RESPONSE","status":"ERROR","error":" "}));
        t.take(&json!({"type":"PLANNER_RESPONSE","status":"CANCELLED","error":"stop"}));
        t.take(&json!({"type":"PLANNER_RESPONSE","content":"bad","error":"bad","tool_calls":[{"name":"shell","args":{}}]}));
        let ms = t.messages();
        assert_eq!(ms.len(), 2);
        assert!(ms[0].tool.is_some());
        assert!(ms[1].turn_error);
    }

    #[test]
    fn a_planner_error_follows_partial_output() {
        let d = std::path::Path::new("/w");
        let mut t = Transcript::open(d.into(), "id".into(), d, d);
        t.take(&json!({"type":"PLANNER_RESPONSE","status":"ERROR","thinking":"why","content":"partial","error":"bad"}));
        assert_eq!(t.messages().len(), 3);
        let ms = t.messages();
        assert_eq!(ms.iter().filter(|m| m.turn_error).count(), 1);
        assert_eq!(ms.last().unwrap().text, "bad");
    }

    fn line(v: Value) -> String {
        format!("{v}\n")
    }

    fn kept(root: &Path, id: &str, lines: &[String]) -> PathBuf {
        let path = super::super::past::transcript_path(root, id);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, lines.concat()).unwrap();
        path
    }

    #[test]
    #[cfg_attr(windows, ignore = "written with Unix paths")]
    fn a_picture_a_call_returned_belongs_to_the_call() {
        let root = tempfile::tempdir().unwrap();
        let shot = root.path().join("shot 1.jpg");
        std::fs::write(&shot, "jpg").unwrap();
        let bare = root.path().join("bare.png").display().to_string();
        std::fs::write(&bare, "png").unwrap();
        let media = |name: &str, mime: &str| {
            let uri = format!("file://{}/{name}", root.path().display());
            json!({"mime_type": mime, "uri": uri})
        };
        kept(
            root.path(),
            "c1",
            &[
                line(json!({"type": "PLANNER_RESPONSE", "tool_calls": [
                    {"name": "generate_image", "args": {"Prompt": "\"a cat\""}}]})),
                line(
                    json!({"type": "GENERIC", "status": "DONE", "content": "Made", "media": [
                    media("shot%201.jpg", "image/jpeg"),
                    media("gone.jpg", "image/jpeg"),
                    {"mime_type": "image/png", "uri": bare},
                    media("shot%201.jpg", "video/mp4")]}),
                ),
            ],
        );
        let mut reader =
            Transcript::open(root.path().into(), "c1".into(), root.path(), root.path());
        reader.read();
        let tool = reader.messages()[0].tool.clone().unwrap();
        assert_eq!(tool.output.as_deref(), Some("Made"));
        let pictures = reader.pictures();
        assert_eq!(
            pictures.by_message,
            [(0, vec![shot.display().to_string(), bare])]
        );
        assert!(pictures.fresh.is_empty());
    }

    #[test]
    fn messages_tool_calls_file_links_and_stats_are_read_incrementally() {
        let root = tempfile::tempdir().unwrap();
        let path = kept(
            root.path(),
            "c1",
            &[
                line(json!({
                    "step_index": 0,
                    "type": "USER_INPUT",
                    "created_at": "2026-12-08T02:51:28Z",
                    "content": "<USER_REQUEST>\nfix the login\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nnow\n</ADDITIONAL_METADATA>"
                })),
                line(json!({
                    "step_index": 1,
                    "type": "PLANNER_RESPONSE",
                    "created_at": "2026-12-08T02:51:29Z",
                    "model": "gemini-4-neon-high",
                    "input_tokens": 1000,
                    "cache_read_tokens": 250,
                    "output_tokens": 100,
                    "thinking": "checking the file",
                    "content": "Looking at it.",
                    "tool_calls": [
                        {"name": "read_file", "args": {"Path": "\"/r/a.rs\""}},
                        {"name": "run_command", "args": {"CommandLine": "\"cargo test\""}}
                    ]
                })),
            ],
        );
        let mut reader =
            Transcript::open(root.path().into(), "c1".into(), root.path(), root.path());
        let counted = reader.refresh_stats();
        assert!(reader.messages().is_empty());
        let links = reader.read();
        assert_eq!(reader.stats(), counted);
        let messages = reader.messages();
        assert_eq!(messages.len(), 5);
        assert_eq!(
            (messages[0].role, messages[0].text.as_str()),
            (Role::User, "fix the login")
        );
        assert!(messages[1].thinking && messages[1].text == "checking the file");
        assert_eq!(messages[2].text, "Looking at it.");
        assert_eq!(messages[3].tool.as_ref().unwrap().name, "Read");
        assert_eq!(messages[3].tool.as_ref().unwrap().summary, "/r/a.rs");
        assert!(messages[3].tool.as_ref().unwrap().output.is_none());
        assert_eq!(messages[4].tool.as_ref().unwrap().name, "Bash");
        assert_eq!(messages[4].tool.as_ref().unwrap().summary, "cargo test");

        assert!(
            links
                .files
                .iter()
                .any(|f| f.target == "/r/a.rs" && f.kind == Kind::File(Touch::Read)),
            "{links:?}"
        );

        let stats = reader.stats();
        assert_eq!(stats.model.as_deref(), Some("gemini-4-neon-high"));
        assert_eq!(stats.effort.as_deref(), Some("high"));
        assert_eq!(stats.user_turns, 1);
        assert_eq!(stats.tool_calls, 2);
        assert_eq!(
            stats.tokens,
            Some(tsumugi_model::Tokens {
                input: 1250,
                output: 100,
                cached: Some(250),
                cache_write: None,
            })
        );

        append(
            &path,
            &line(json!({
                "step_index": 2,
                "type": "GENERIC",
                "status": "DONE",
                "content": "file contents"
            })),
        );
        append(
            &path,
            &line(json!({
                "step_index": 3,
                "type": "GENERIC",
                "status": "ERROR",
                "content": "test failed"
            })),
        );
        reader.read();
        let messages = reader.messages();
        assert_eq!(
            messages[3].tool.as_ref().unwrap().output.as_deref(),
            Some("file contents")
        );
        assert!(!messages[3].tool.as_ref().unwrap().failed);
        assert_eq!(
            messages[4].tool.as_ref().unwrap().output.as_deref(),
            Some("test failed")
        );
        assert!(messages[4].tool.as_ref().unwrap().failed);
    }

    #[test]
    fn a_reader_waits_for_its_transcript() {
        let root = tempfile::tempdir().unwrap();
        let mut reader =
            Transcript::open(root.path().into(), "c1".into(), root.path(), root.path());
        reader.read();
        assert!(reader.messages().is_empty());
        kept(
            root.path(),
            "c1",
            &[line(json!({
                "type": "USER_INPUT",
                "content": "<USER_REQUEST>\nhi\n</USER_REQUEST>"
            }))],
        );
        reader.read();
        assert_eq!(reader.messages()[0].text, "hi");
    }

    #[test]
    fn the_steps_the_agent_wrote_are_kept_whole_with_their_arguments_decoded() {
        let root = tempfile::tempdir().unwrap();
        kept(
            root.path(),
            "c1",
            &[line(json!({
                "type": "PLANNER_RESPONSE",
                "created_at": "2026-12-08T02:51:29Z",
                "tool_calls": [{"name": "update_steps", "args": {
                    "steps": r#"[{"status":"done","title":"a"},{"status":"pending","title":"b"}]"#
                }}]
            }))],
        );
        let mut reader =
            Transcript::open(root.path().into(), "c1".into(), root.path(), root.path());
        reader.read();
        reader.read();
        let plans = reader.plans();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].tool, "update_steps");
        assert_eq!(plans[0].input["steps"][1]["title"], "b");
    }

    #[test]
    fn a_question_asked_and_its_answers_are_read_as_questions_however_long() {
        let root = tempfile::tempdir().unwrap();
        let long = "o".repeat(5_000);
        let questions = json!([
            {"is_multi_select": false, "question": "Which one?", "options": [long, "B"]},
            {"is_multi_select": true, "question": "Which more?", "options": ["C", "D"]},
        ]);
        let compact = kept(
            root.path(),
            "c1",
            &[line(json!({
                "type":"PLANNER_RESPONSE", "content":"o\n<truncated 4999 bytes>",
                "truncated_fields":["content","tool_calls"],
                "tool_calls":[{"name":"ask_question","args":{"questions":"[{\n<truncated 5100 bytes>"}}]
            }))],
        );
        let path = compact.with_file_name("transcript_full.jsonl");
        std::fs::write(
            &path,
            line(json!({
                "type":"PLANNER_RESPONSE", "content":long,
                "tool_calls":[{"name":"ask_question","args":{"questions":questions}}]
            })),
        )
        .unwrap();
        let mut reader =
            Transcript::open(root.path().into(), "c1".into(), root.path(), root.path());
        reader.read();
        assert_eq!(reader.messages()[0].text, long);
        let waiting = reader.messages()[1].tool.clone().unwrap();
        assert!(waiting.asks_still());
        let asked = waiting.questions().unwrap();
        assert_eq!(asked[0].options[0].0, long);
        assert!(asked[1].multiple);

        append(
            &path,
            &line(json!({
                "type": "GENERIC", "status": "DONE",
                "content": format!("Created At: 2026-12-08T14:01:17+09:00\nDuration: 30s\nA1: {long}\nA2: C, D"),
            })),
        );
        reader.read();
        let answered = reader.messages()[1].tool.clone().unwrap();
        assert!(!answered.asks_still());
        assert_eq!(answered.answered(), [Some(long), Some("C, D".into())]);
    }

    #[test]
    fn full_transcript_preserves_json_like_file_contents() {
        let root = tempfile::tempdir().unwrap();
        let questions =
            json!([{"question":"Which?", "options":["A","B"], "is_multi_select":false}]);
        let compact = kept(
            root.path(),
            "c1",
            &[line(json!({
                "type":"PLANNER_RESPONSE",
                "tool_calls":[{"name":"ask_question","args":{"questions":questions.to_string()}}]
            }))],
        );
        let mut reader =
            Transcript::open(root.path().into(), "c1".into(), root.path(), root.path());
        reader.read();
        assert!(reader.messages()[0].tool.as_ref().unwrap().asks_still());

        let path = compact.with_file_name("transcript_full.jsonl");
        std::fs::write(
            path,
            line(json!({
                "type":"PLANNER_RESPONSE", "tool_calls":[
                    {"name":"write_file","args":{"Path":"/a","Content":"true"}},
                    {"name":"write_file","args":{"Path":"/b","Content":"123"}}
                ]
            })),
        )
        .unwrap();
        reader.read();
        let messages = reader.messages();
        assert_eq!(
            serde_json::from_str::<Value>(&messages[0].tool.as_ref().unwrap().input).unwrap()["content"],
            "true"
        );
        assert_eq!(
            serde_json::from_str::<Value>(&messages[1].tool.as_ref().unwrap().input).unwrap()["content"],
            "123"
        );
    }

    #[test]
    fn a_long_antigravity_write_file_keeps_its_diff_and_exact_counts() {
        use tsumugi_model::conversation::{CUT, tools};
        let root = tempfile::tempdir().unwrap();
        let body: String = (0..900).map(|i| format!("agy line {i}\n")).collect();
        kept(
            root.path(),
            "c1",
            &[line(json!({
                "type": "PLANNER_RESPONSE",
                "created_at": "2026-12-08T02:51:29Z",
                "tool_calls": [{"name": "write_file", "args": {
                    "Path": serde_json::to_string("/r/new.rs").unwrap(),
                    "Content": serde_json::to_string(&body).unwrap(),
                    "Overwrite": "true"}}]
            }))],
        );
        let mut reader =
            Transcript::open(root.path().into(), "c1".into(), root.path(), root.path());
        reader.read();
        let call = reader.messages().remove(0).tool.unwrap();
        let changes = tools::edit(&call).expect("an edit");
        assert_eq!(tools::counted(&call, &changes), (900, 0));
        assert_eq!(
            changes.first(),
            Some(&tools::Change::Added("agy line 0".into()))
        );
        assert_eq!(changes.last(), Some(&tools::Change::Gap(CUT.into())));
    }

    #[test]
    fn edits_files_written_searches_and_agents_are_told_as_the_work_they_did() {
        use tsumugi_model::conversation::tools::{self, Kind as Work};
        let root = tempfile::tempdir().unwrap();
        let one = |s: &str| json!(format!("\"{s}\""));
        let edits = json!([
            {"Target": "a", "Replacement": "b\nc"},
            {"Target": "d", "Replacement": "e"},
        ]);
        kept(
            root.path(),
            "c1",
            &[line(json!({
                "type": "PLANNER_RESPONSE",
                "created_at": "2026-12-08T02:51:29Z",
                "tool_calls": [
                    {"name": "edit_file", "args": {"Path": one("/r/a.rs"),
                        "Target": one("a\nb"), "Replacement": one("a\nc\nd")}},
                    {"name": "edit_file", "args": {"Path": one("/r/a.rs"),
                        "Edits": edits.to_string()}},
                    {"name": "write_file", "args": {"Path": one("/r/new.rs"),
                        "Content": one("x\ny"), "Overwrite": "true"}},
                    {"name": "search_web", "args": {"query": one("agy tools")}},
                    {"name": "invoke_subagent", "args": {"Prompt": one("audit it"),
                        "Role": one("auditor"), "TypeName": one("general")}},
                    {"name": "list_dir", "args": {"DirectoryPath": one("/r/src")}},
                    {"name": "call_mcp_tool", "args": {"ServerName": one("tsumugi"),
                        "ToolName": one("resources"), "Arguments": "{\"id\":\"1\"}"}}
                ]
            }))],
        );
        let mut reader =
            Transcript::open(root.path().into(), "c1".into(), root.path(), root.path());
        let links = reader.read();
        let calls: Vec<_> = reader
            .messages()
            .into_iter()
            .filter_map(|m| m.tool)
            .collect();
        let counted = |t: &_| tools::edit(t).map(|e| tools::counts(&e));
        assert_eq!(counted(&calls[0]), Some((2, 1)));
        assert_eq!(counted(&calls[1]), Some((3, 2)));
        assert_eq!(counted(&calls[2]), Some((2, 0)));
        assert_eq!(tools::edited_file(&calls[0]).as_deref(), Some("/r/a.rs"));
        assert!(
            links
                .files
                .iter()
                .any(|f| f.target == "/r/new.rs" && f.kind == Kind::File(Touch::Edited))
        );
        assert_eq!(Work::of(&calls[3].name), Work::Web);
        assert_eq!(calls[3].summary, "agy tools");
        assert_eq!(Work::of(&calls[4].name), Work::Agent);
        assert_eq!(calls[4].summary, "audit it");
        assert_eq!(Work::of(&calls[5].name), Work::List);
        assert_eq!(calls[5].summary, "/r/src");
        assert_eq!(calls[6].name, "mcp__tsumugi__resources");
        assert_eq!(calls[6].summary, "1");
    }

    #[test]
    fn notifications_are_delivered_in_order_with_or_without_a_prompt() {
        for prompt in ["", "<USER_REQUEST>hello</USER_REQUEST>"] {
            let root = tempfile::tempdir().unwrap();
            let content = format!(
                "{prompt}<SYSTEM_MESSAGE>[schedule]\nfirst</SYSTEM_MESSAGE><SYSTEM_MESSAGE>ignored</SYSTEM_MESSAGE><SYSTEM_MESSAGE>[schedule]\nsecond</SYSTEM_MESSAGE><SYSTEM_MESSAGE>[schedule]\npartial"
            );
            kept(
                root.path(),
                "c1",
                &[line(json!({"type":"USER_INPUT","content":content}))],
            );
            let mut r = Transcript::open(root.path().into(), "c1".into(), root.path(), root.path());
            r.read();
            let count = usize::from(!prompt.is_empty());
            assert_eq!(r.stats().user_turns, count as u64);
            let messages = r.messages();
            assert_eq!(messages.len(), count + 2);
            if count == 1 {
                assert_eq!(messages[0].text, "hello");
            }
            for (message, body) in messages[count..].iter().zip(["first", "second"]) {
                assert!(message.incoming.is_some());
                assert_eq!(message.tool.as_ref().unwrap().output.as_deref(), Some(body));
            }
        }
    }

    #[test]
    fn incoming_envelopes() {
        for system in [true, false] {
            crate::links::check_incoming(|raw| {
                let root = tempfile::tempdir().unwrap();
                let content = if system {
                    format!(
                        "<USER_REQUEST></USER_REQUEST>\n<SYSTEM_MESSAGE>\n{raw}\n</SYSTEM_MESSAGE>"
                    )
                } else {
                    format!("<USER_REQUEST>\n{raw}\n</USER_REQUEST>")
                };
                kept(
                    root.path(),
                    "c1",
                    &[line(json!({"type":"USER_INPUT","content":content}))],
                );
                let mut r =
                    Transcript::open(root.path().into(), "c1".into(), root.path(), root.path());
                r.read();
                assert_eq!(r.stats().user_turns, 0);
                r.messages()
            });
        }
    }

    #[test]
    fn a_turn_begun_by_a_tsumugi_message_clears_earlier_await_reply_once_it_answers() {
        use tsumugi_model::conversation::reply::awaits_reply;
        let root = tempfile::tempdir().unwrap();
        let path = kept(
            root.path(),
            "c1",
            &[
                line(json!({
                    "type": "USER_INPUT",
                    "content": "<USER_REQUEST>\nStart\n</USER_REQUEST>"
                })),
                line(json!({
                    "type": "PLANNER_RESPONSE",
                    "content": "Choose A or B.",
                    "tool_calls": [{"name": "call_mcp_tool", "args": {
                        "ServerName": "\"tsumugi\"",
                        "ToolName": "\"await_reply\"",
                        "Arguments": "{}"
                    }}]
                })),
                line(json!({"type": "GENERIC", "status": "DONE", "content": "Noted"})),
            ],
        );
        let mut reader =
            Transcript::open(root.path().into(), "c1".into(), root.path(), root.path());
        let judged = |reader: &mut Transcript| {
            reader.read();
            let ms = reader.messages();
            awaits_reply(&ms[reader.turn_start().min(ms.len())..])
        };
        assert!(judged(&mut reader));

        append(
            &path,
            &line(json!({
                "type": "USER_INPUT",
                "content": "<USER_REQUEST>\n[message] from worker (w1) working in /w:\nworker_done\noutcome: succeeded\nsummary: done\n</USER_REQUEST>"
            })),
        );
        assert!(judged(&mut reader), "boundary alone keeps wait");

        append(
            &path,
            &line(json!({
                "type": "PLANNER_RESPONSE",
                "content": "The worker finished cleanly."
            })),
        );
        assert!(!judged(&mut reader));
        assert!(
            reader
                .messages()
                .iter()
                .all(|m| !m.text.contains("[message] from "))
        );

        append(
            &path,
            &line(json!({
                "type": "USER_INPUT",
                "content": "<USER_REQUEST>\n</USER_REQUEST>\n<SYSTEM_MESSAGE>\n[message] from peer (p1):\nask\n</SYSTEM_MESSAGE>"
            })),
        );
        append(
            &path,
            &line(json!({
                "type": "PLANNER_RESPONSE",
                "content": "Shall I close the worktree?"
            })),
        );
        assert!(judged(&mut reader));

        // Switching from compact transcript.jsonl to transcript_full.jsonl recomputes turn_start.
        let full = path.with_file_name("transcript_full.jsonl");
        std::fs::write(
            &full,
            [
                line(json!({"type": "USER_INPUT", "content": "<USER_REQUEST>\nStart\n</USER_REQUEST>"})),
                line(json!({
                    "type": "PLANNER_RESPONSE",
                    "content": "Choose A or B.",
                    "tool_calls": [{"name": "call_mcp_tool", "args": {
                        "ServerName": "tsumugi",
                        "ToolName": "await_reply",
                        "Arguments": {}
                    }}]
                })),
                line(json!({"type": "GENERIC", "status": "DONE", "content": "Noted"})),
                line(json!({"type": "USER_INPUT", "content": "<USER_REQUEST>\n[message] from worker (w1) working in /w:\ndone\n</USER_REQUEST>"})),
                line(json!({"type": "PLANNER_RESPONSE", "content": "All settled."})),
            ]
            .concat(),
        )
        .unwrap();
        assert!(!judged(&mut reader));
    }
}
