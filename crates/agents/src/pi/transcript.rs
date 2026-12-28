//! Read a Pi session into the overview's shared link collector, and count
//! what it did, as the file grows.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tsumugi_model::ConversationStats;

use crate::ConversationReader;
use crate::links::{Collector, Links, file_call, unlinked};
use crate::tail::{Follow, Tail};
use crate::time::timestamp_ms;

/// The tools whose calls name no link of the conversation's own: what they
/// are given and what they find are the contents of files and of the shell.
/// They are still calls of the conversation.
const SEARCHING: [&str; 4] = ["bash", "grep", "find", "ls"];

pub(super) struct Transcript {
    root: PathBuf,
    id: String,
    path: Option<PathBuf>,
    tail: Tail,
    found: Collector,
    /// The calls fed to the collector, whose results it is given too.
    calls: HashSet<String>,
    stats: ConversationStats,
}

impl Transcript {
    /// The reader of the conversation `id`, kept under `root`, of a session
    /// in `cwd`, `~` standing for `home`.
    pub(super) fn open(root: PathBuf, id: String, cwd: &Path, home: &Path) -> Self {
        Self {
            root,
            id,
            path: None,
            tail: Tail::default(),
            found: Collector::new(cwd, home),
            calls: HashSet::new(),
            stats: ConversationStats::default(),
        }
    }

    fn refresh(&mut self) {
        if !self.path.as_ref().is_some_and(|p| p.is_file()) {
            self.path = super::sessions::find(&self.root, &self.id);
        }
        self.tail.read_at(self.path.as_deref()).feed(self);
    }

    // The shared collector owns address recognition, ordering and file
    // labels: Pi's messages are put to it in the shape it reads.
    fn feed(&mut self, timestamp: &Value, role: &str, content: Value) {
        self.found.said(role, timestamp, content, &|p| p.is_file());
    }

    /// The call `part` as the collector reads one: Pi's file tools as the
    /// ones it knows, by the file's whole path.
    fn call(&mut self, part: &Value) -> Option<Value> {
        self.stats.tool_calls += 1;
        let name = part["name"].as_str()?;
        let id = part["id"].as_str()?;
        let arguments = &part["arguments"];
        let call = file_call(id, name, arguments, arguments["path"].as_str())
            .unwrap_or_else(|| json!({"type":"tool_use", "id":id, "name":name, "input":arguments}));
        let call = if SEARCHING.contains(&name) {
            unlinked(call)
        } else {
            call
        };
        self.calls.insert(id.into());
        Some(call)
    }

    fn count(&mut self, message: &Value) {
        if let Some(model) = message["model"].as_str().filter(|m| !m.is_empty()) {
            self.stats.note_model(model, None);
        }
        let usage = &message["usage"];
        let n = |key: &str| usage[key].as_u64();
        crate::count_call(
            &mut self.stats,
            n("input"),
            n("output"),
            n("cacheRead"),
            n("cacheWrite"),
        );
    }
}

/// The text parts of `content`.
fn texts(content: &Value) -> Value {
    json!(
        content
            .as_array()
            .into_iter()
            .flatten()
            .filter(|part| part["type"] == "text")
            .map(|part| json!({"type":"text", "text":part["text"]}))
            .collect::<Vec<_>>()
    )
}

/// What a call returned: its texts and its pictures.
fn returned(content: &Value) -> Value {
    let mut parts = texts(content);
    if let (Some(parts), Some(content)) = (parts.as_array_mut(), content.as_array()) {
        parts.extend(content.iter().filter(|p| p["type"] == "image").cloned());
    }
    parts
}

impl Follow for Transcript {
    fn restart(&mut self) {
        self.found.clear();
        self.calls.clear();
        self.stats = ConversationStats::default();
    }

    fn take(&mut self, entry: &Value) {
        if entry["type"] == "compaction" {
            self.stats.context_used = None;
            return;
        }
        if entry["type"] == "model_change" {
            if let Some(model) = entry["modelId"].as_str().filter(|m| !m.is_empty()) {
                self.stats.note_model(model, None);
            }
            return;
        }
        if entry["type"] != "message" {
            return;
        }
        let timestamp = &entry["timestamp"];
        let message = &entry["message"];
        match message["role"].as_str() {
            Some("user") => {
                if !crate::links::is_incoming(&message["content"]) {
                    self.stats.user_turns += 1;
                    self.stats.last_user_ms = self.stats.last_user_ms.max(timestamp_ms(timestamp));
                }
                let content = match &message["content"] {
                    Value::String(text) => json!([{"type":"text", "text":text}]),
                    parts => texts(parts),
                };
                self.feed(timestamp, "user", content);
            }
            Some("assistant") => {
                self.count(message);
                let mut content = Vec::new();
                for part in message["content"].as_array().into_iter().flatten() {
                    match part["type"].as_str() {
                        Some("text") => content.push(json!({"type":"text", "text":part["text"]})),
                        Some("thinking") => {
                            content.push(json!({"type":"thinking", "thinking":part["thinking"]}))
                        }
                        Some("toolCall") => {
                            if let Some(call) = self.call(part) {
                                content.push(call);
                            }
                        }
                        _ => {}
                    }
                }
                self.feed(timestamp, "assistant", json!(content));
                if message["stopReason"] == "error" {
                    self.found.turn_error(
                        message["errorMessage"].as_str().unwrap_or_default(),
                        timestamp_ms(timestamp),
                    );
                }
            }
            Some("toolResult") => {
                if let Some(id) = message["toolCallId"].as_str()
                    && self.calls.remove(id)
                {
                    self.feed(
                        timestamp,
                        "user",
                        json!([{"type":"tool_result", "tool_use_id":id,
                            "is_error":message["isError"] == true,
                            "content":returned(&message["content"])}]),
                    );
                }
            }
            _ => {}
        }
    }
}

impl ConversationReader for Transcript {
    fn stamp(&self) -> Option<u64> {
        self.path.as_deref().and_then(crate::tail::file_stamp)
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
    fn stats(&self) -> ConversationStats {
        self.stats.clone()
    }

    fn refresh_stats(&mut self) -> tsumugi_model::ConversationStats {
        self.refresh();
        self.stats()
    }

    fn read(&mut self) -> Links {
        self.refresh();
        self.found.links()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::{Kind, Touch};
    use crate::testing::append;

    #[test]
    fn stamp_follows_the_transcript() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut t = Transcript::open(root.into(), "c1".into(), root, root);
        t.read();
        assert_eq!(t.stamp(), None);
        let path = reader(root, root, "c1").1;
        t.read();
        let initial = t.stamp().unwrap();
        assert_eq!(t.stamp(), Some(initial));
        append(&path, "{}\n");
        let appended = t.stamp().unwrap();
        assert_ne!(initial, appended);
        std::fs::write(&path, "").unwrap();
        let rewritten = t.stamp().unwrap();
        assert_ne!(appended, rewritten);
        std::fs::remove_file(path).unwrap();
        assert_eq!(t.stamp(), None);
    }

    #[test]
    fn latest_context_counts_cached_input_once() {
        let d = std::path::Path::new("/w");
        let mut t = Transcript::open(d.into(), "id".into(), d, d);
        t.count(&json!({"usage":{"input":500}}));
        t.count(&json!({"usage":{"input":10,"cacheRead":2,"cacheWrite":3,"output":90}}));
        t.count(&json!({}));
        assert_eq!(t.stats.context_used, Some(15));
        t.take(&json!({"type":"compaction"}));
        assert_eq!(t.stats.context_used, None);
    }

    #[test]
    fn pi_errors_exclude_aborted_replies() {
        let d = std::path::Path::new("/w");
        let mut t = Transcript::open(d.into(), "id".into(), d, d);
        for reason in ["aborted", "error"] {
            t.take(&json!({"type":"message","message":{"role":"assistant","stopReason":reason,"errorMessage":"bad"}}));
        }
        let ms = t.messages();
        assert_eq!(ms.iter().filter(|m| m.turn_error).count(), 1);
        assert_eq!(ms.last().unwrap().text, "bad");
    }

    fn entry(message: Value) -> String {
        format!(
            "{}\n",
            json!({"type":"message", "id":"e", "parentId":null,
                "timestamp":"2026-10-24T10:00:00.000Z", "message":message})
        )
    }

    /// A reader of the conversation `id`, its file under `root` holding the
    /// header alone.
    fn reader(root: &Path, cwd: &Path, id: &str) -> (Transcript, PathBuf) {
        let path = root.join(format!("2026-10-24T10-00-00-000Z_{id}.jsonl"));
        std::fs::write(
            &path,
            format!(
                "{}\n",
                json!({"type":"session","version":3,"id":id,"cwd":cwd})
            ),
        )
        .unwrap();
        (Transcript::open(root.into(), id.into(), cwd, root), path)
    }

    #[test]
    fn replies_and_prompts_supply_links_and_the_conversation_is_counted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("report.md"), "report").unwrap();
        let (mut reader, path) = reader(dir.path(), dir.path(), "c1");
        append(
            &path,
            &[
                entry(json!({"role":"system", "content":"https://system.example"})),
                entry(json!({"role":"user", "content":[{"type":"text", "text":"see https://user.example"}]})),
                entry(json!({"role":"assistant", "model":"slow", "provider":"fake",
                    "usage":{"input":10, "output":6, "cacheRead":4, "cacheWrite":0},
                    "content":[{"type":"thinking", "thinking":"https://thought.example"},
                        {"type":"text", "text":"[Report](report.md:3) https://docs.example"}]})),
            ]
            .concat(),
        );
        let links = reader.read();
        let urls: Vec<&str> = links.urls.iter().map(|l| l.target.as_str()).collect();
        assert_eq!(
            reader
                .messages()
                .iter()
                .map(|m| m.text.as_str())
                .collect::<Vec<_>>(),
            [
                "see https://user.example",
                "https://thought.example",
                "[Report](report.md:3) https://docs.example"
            ]
        );
        assert!(reader.messages()[1].thinking);
        assert!(!reader.messages()[2].thinking);
        assert_eq!(urls, ["https://docs.example", "https://user.example"]);
        assert_eq!(links.files.len(), 1);
        assert_eq!(links.files[0].line, Some(3));
        let stats = reader.stats();
        assert_eq!(stats.model.as_deref(), Some("slow"));
        assert_eq!(stats.user_turns, 1);
        assert_eq!(
            stats.tokens,
            Some(tsumugi_model::Tokens {
                input: 14,
                output: 6,
                cached: Some(4),
                cache_write: Some(0),
            })
        );
    }

    #[test]
    fn model_change_entries_update_overview_stats_before_the_next_reply() {
        let dir = tempfile::tempdir().unwrap();
        let (mut reader, path) = reader(dir.path(), dir.path(), "model-change");
        append(
            &path,
            &format!(
                "{}\n{}",
                json!({"type":"model_change", "id":"change", "parentId":null,
                    "timestamp":"2026-10-24T10:01:00.000Z", "provider":"openai", "modelId":"gpt-4o"}),
                entry(json!({"role":"user", "content":"continue"}))
            ),
        );
        reader.read();
        assert_eq!(reader.stats().model.as_deref(), Some("gpt-4o"));
    }

    #[test]
    fn file_tools_supply_reads_and_edits_and_searches_supply_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("src.rs"), "fn main() {}").unwrap();
        std::fs::write(dir.path().join("out.rs"), "").unwrap();
        let (mut reader, path) = reader(dir.path(), dir.path(), "c2");
        append(
            &path,
            &[
                entry(json!({"role":"assistant", "content":[
                    {"type":"toolCall", "id":"t1", "name":"read", "arguments":{"path":"src.rs"}},
                    {"type":"toolCall", "id":"t2", "name":"edit", "arguments":{"path":"out.rs", "edits":[]}},
                    {"type":"toolCall", "id":"t3", "name":"bash", "arguments":{"command":"curl https://shell.example"}}]})),
                entry(json!({"role":"toolResult", "toolCallId":"t1", "toolName":"read",
                    "content":[{"type":"text", "text":"https://inside-file.example"}]})),
                entry(json!({"role":"toolResult", "toolCallId":"t3", "toolName":"bash",
                    "content":[{"type":"text", "text":"https://shell-output.example"}]})),
            ]
            .concat(),
        );
        let links = reader.read();
        assert!(links.urls.is_empty(), "{:?}", links.urls);
        let touched: Vec<(String, Kind)> = links
            .files
            .iter()
            .map(|l| (l.target.clone(), l.kind))
            .collect();
        assert!(touched.contains(&(
            dir.path().join("src.rs").display().to_string(),
            Kind::File(Touch::Read)
        )));
        assert!(touched.contains(&(
            dir.path().join("out.rs").display().to_string(),
            Kind::File(Touch::Edited)
        )));
        assert_eq!(reader.stats().tool_calls, 3);
    }

    #[test]
    fn a_picture_a_call_returned_belongs_to_the_call() {
        let dir = tempfile::tempdir().unwrap();
        let (mut reader, path) = reader(dir.path(), dir.path(), "c9");
        append(
            &path,
            &[
                entry(json!({"role":"assistant", "content":[
                    {"type":"toolCall", "id":"t1", "name":"read", "arguments":{"path":"a.png"}}]})),
                entry(
                    json!({"role":"toolResult", "toolCallId":"t1", "toolName":"read", "content":[
                    {"type":"text", "text":"Read image file"},
                    {"type":"image", "data":"AAAA", "mimeType":"image/png"}]}),
                ),
            ]
            .concat(),
        );
        reader.read();
        let tool = reader.messages()[0].tool.clone().unwrap();
        assert_eq!(tool.output.as_deref(), Some("Read image file"));
        let pictures = reader.pictures();
        assert_eq!(pictures.by_message[0].0, 0);
        assert_eq!(pictures.fresh.len(), 1);
    }

    #[test]
    fn every_call_is_in_the_conversation_with_what_it_was_given_and_whether_it_failed() {
        use tsumugi_model::conversation::tools;
        let dir = tempfile::tempdir().unwrap();
        let (mut reader, path) = reader(dir.path(), dir.path(), "c4");
        append(
            &path,
            &[
                entry(json!({"role":"assistant", "content":[
                    {"type":"toolCall", "id":"t1", "name":"edit", "arguments":{"path":"a.rs",
                        "edits":[{"oldText":"1", "newText":"2\n3"}]}},
                    {"type":"toolCall", "id":"t2", "name":"write", "arguments":{"path":"b.rs", "content":"x"}},
                    {"type":"toolCall", "id":"t3", "name":"bash", "arguments":{"command":"cargo test"}},
                    {"type":"toolCall", "id":"t4", "name":"grep", "arguments":{"pattern":"main"}},
                    {"type":"toolCall", "id":"t5", "name":"find", "arguments":{"pattern":"*.rs"}},
                    {"type":"toolCall", "id":"t6", "name":"ls", "arguments":{"path":"src"}}]})),
                entry(json!({"role":"toolResult", "toolCallId":"t3", "toolName":"bash", "isError":true,
                    "content":[{"type":"text", "text":"exit 1"}]})),
                entry(json!({"role":"toolResult", "toolCallId":"t4", "toolName":"grep", "isError":false,
                    "content":[{"type":"text", "text":"a.rs:1: main"}]})),
            ]
            .concat(),
        );
        reader.read();
        let calls: Vec<_> = reader
            .messages()
            .into_iter()
            .filter_map(|m| m.tool)
            .collect();
        let said: Vec<_> = calls.iter().map(|t| (t.name.as_str(), t.failed)).collect();
        assert_eq!(
            said,
            [
                ("Edit", false),
                ("Write", false),
                ("bash", true),
                ("grep", false),
                ("find", false),
                ("ls", false)
            ]
        );
        assert_eq!(
            tools::edit(&calls[0]).map(|e| tools::counts(&e)),
            Some((2, 1))
        );
        assert_eq!(
            tools::edit(&calls[1]).map(|e| tools::counts(&e)),
            Some((1, 0))
        );
        assert_eq!(tools::command(&calls[2]).as_deref(), Some("cargo test"));
        assert_eq!(calls[2].output.as_deref(), Some("exit 1"));
    }

    #[test]
    fn the_file_is_read_as_it_grows_and_again_when_it_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let (mut reader, path) = reader(dir.path(), dir.path(), "c3");
        assert!(reader.read().urls.is_empty());
        append(
            &path,
            &entry(json!({"role":"user", "content":"https://first.example"})),
        );
        assert_eq!(reader.read().urls.len(), 1);
        append(
            &path,
            "{\"type\":\"message\",\"message\":{\"role\":\"user\"",
        );
        assert_eq!(reader.read().urls.len(), 1);
        std::fs::remove_file(&path).unwrap();
        let (_, path) = super::tests::reader(dir.path(), dir.path(), "c3");
        append(
            &path,
            &entry(json!({"role":"user", "content":"https://second.example"})),
        );
        let urls: Vec<String> = reader.read().urls.into_iter().map(|l| l.target).collect();
        assert_eq!(urls, ["https://second.example"]);
    }

    #[test]
    fn incoming_envelopes() {
        crate::links::check_incoming(|raw| {
            let root = tempfile::tempdir().unwrap();
            let (mut r, path) = reader(root.path(), root.path(), "c1");
            append(&path, &entry(json!({"role":"user","content":raw})));
            r.read();
            r.messages()
        });
    }

    #[test]
    fn a_turn_begun_by_a_tsumugi_message_clears_earlier_await_reply_once_it_answers() {
        use tsumugi_model::conversation::reply::awaits_reply;
        let dir = tempfile::tempdir().unwrap();
        let (mut reader, path) = reader(dir.path(), dir.path(), "c5");
        let judged = |reader: &mut Transcript| {
            reader.read();
            let ms = reader.messages();
            awaits_reply(&ms[reader.turn_start().min(ms.len())..])
        };
        append(
            &path,
            &[
                entry(json!({"role": "user", "content": "Start"})),
                entry(json!({"role": "assistant", "content": [
                    {"type": "toolCall", "id": "a1", "name": "await_reply", "arguments": {}},
                    {"type": "text", "text": "Choose A or B."}
                ]})),
                entry(json!({"role": "toolResult", "toolCallId": "a1", "toolName": "await_reply",
                    "isError": false, "content": [{"type": "text", "text": "Noted"}]})),
                entry(json!({"role": "user", "content": "[message] from worker (w1) working in /w:\nworker_done\noutcome: succeeded\nsummary: done"})),
            ]
            .concat(),
        );
        assert!(judged(&mut reader), "boundary alone keeps wait");

        append(
            &path,
            &entry(
                json!({"role": "assistant", "content": [{"type": "text", "text": "Worker completed."}]}),
            ),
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
            &[
                entry(json!({"role": "user", "content": "[message] from peer (p1) working in /w:\ncheck"})),
                entry(json!({"role": "assistant", "content": [{"type": "text", "text": "Merge now?"}]})),
            ]
            .concat(),
        );
        assert!(judged(&mut reader));
    }
}
