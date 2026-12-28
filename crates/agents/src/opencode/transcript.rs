//! Read an OpenCode conversation, as `opencode session export` hands it
//! over, into the overview's shared link collector, and count what it did.
//! OpenCode keeps it in a database of its own, which every conversation of
//! the login writes to, so it is exported again once the database changes,
//! apart from the reader that asks and no more often than a busy login
//! warrants.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};
use tsumugi_model::ConversationStats;

use crate::links::{Collector, Links, Pictures, file_call, unlinked};
use crate::{AgentContext, ConversationReader};

/// The tools whose calls name no link of the conversation's own: what they
/// are given and what they find are the contents of files and of the shell.
/// They are still calls of the conversation.
const SEARCHING: [&str; 3] = ["shell", "grep", "glob"];

/// How long an export stands for the conversation when the database cannot
/// tell whether it changed.
const STALE_AFTER: Duration = Duration::from_secs(30);

/// How long an export stands for the conversation while the database keeps
/// being written: some conversation of the login is running a turn.
const BUSY_FOR: Duration = Duration::from_secs(20);

/// How long the database is left unwritten before every conversation of the
/// login counts as settled, and is exported however recently it was.
const SETTLED_AFTER: Duration = Duration::from_secs(3);

/// When the database was last written as of an export, and when that export
/// was asked for.
type FileStamp = Option<(SystemTime, u64)>;
type Asked = (Vec<FileStamp>, Instant);

/// An export running apart from the reader: what it was asked for at, and
/// the conversation as it was exported, if it was.
type Running = std::thread::JoinHandle<(Asked, Option<Value>)>;

pub(super) struct Transcript {
    context: AgentContext,
    id: String,
    cwd: PathBuf,
    home: PathBuf,
    /// The folder OpenCode keeps its data in for the login.
    data: PathBuf,
    /// The last export asked for, whether or not OpenCode made it.
    exported: Option<Asked>,
    running: Option<Running>,
    links: Links,
    messages: Vec<tsumugi_model::conversation::Message>,
    pictures: Pictures,
    turn_start: usize,
    stats: ConversationStats,
}

impl Transcript {
    /// The reader of the conversation `id`, which `context`'s login keeps,
    /// of a session in `cwd`, `~` standing for `home`.
    pub(super) fn open(context: AgentContext, id: String, cwd: &Path, home: &Path) -> Self {
        let data = match &context.home {
            Some(home) => home.join("data"),
            None => tsumugi_model::paths::data_dir(),
        };
        Self {
            context,
            data,
            id,
            cwd: cwd.into(),
            home: home.into(),
            exported: None,
            running: None,
            links: Links::default(),
            messages: Vec::new(),
            pictures: Pictures::default(),
            turn_start: 0,
            stats: ConversationStats::default(),
        }
    }

    /// The files OpenCode keeps its database in for `context`'s login.
    fn database(&self) -> [PathBuf; 2] {
        let db = self.data.join("opencode").join("opencode.db");
        [db.with_extension("db-wal"), db]
    }

    /// Takes in the export that ended since last asked, and asks for another
    /// once one is due and none is running. OpenCode takes seconds to export,
    /// so the reader goes on with what it read before rather than wait.
    fn refresh(&mut self) {
        if let Some(done) = self.running.take_if(|running| running.is_finished())
            && let Ok((asked, exported)) = done.join()
        {
            if let Some(exported) = exported {
                self.take(&exported);
            }
            self.exported = Some(asked);
        }
        if self.running.is_some() {
            return;
        }
        let written: Vec<FileStamp> = self
            .database()
            .iter()
            .map(|file| {
                let metadata = std::fs::metadata(file).ok()?;
                Some((metadata.modified().ok()?, metadata.len()))
            })
            .collect();
        let last = self
            .exported
            .as_ref()
            .map(|(was, at)| (was.as_slice(), at.elapsed()));
        if !due(last, &written, SystemTime::now()) {
            return;
        }
        let args = ["session", "export", &self.id, super::STANDALONE]
            .map(String::from)
            .to_vec();
        let start = crate::launch_in(&self.context, args, Vec::new());
        let cwd = self
            .cwd
            .ancestors()
            .find(|dir| dir.is_dir())
            .unwrap_or(&self.home)
            .to_path_buf();
        self.running = Some(std::thread::spawn(move || {
            let asked = (written, Instant::now());
            let exported = match super::cli::ask_blocking(start, &cwd, super::cli::ASKED_FOR) {
                Some((Some(0), out)) => serde_json::from_str::<Value>(&out).ok(),
                _ => None,
            };
            (asked, exported)
        }));
    }

    /// Everything read from the conversation `exported`, in place of what was
    /// read before.
    fn take(&mut self, exported: &Value) {
        let mut found = Collector::new(&self.cwd, &self.home);
        let mut stats = ConversationStats::default();
        for message in exported["messages"].as_array().into_iter().flatten() {
            let at = message["time"]["created"].as_u64();
            let timestamp = json!(at.map(iso));
            let feed = |found: &mut Collector, role: &str, content: Value| {
                found.said(role, &timestamp, content, &|p| p.is_file());
            };
            match message["type"].as_str() {
                Some("compaction") => stats.context_used = None,
                Some("user") => {
                    if !crate::links::is_incoming(&message["text"]) {
                        stats.user_turns += 1;
                        stats.last_user_ms = stats.last_user_ms.max(at);
                    }
                    feed(
                        &mut found,
                        "user",
                        json!([{"type":"text", "text":message["text"]}]),
                    );
                }
                Some("idle") if message["outcome"] == "failed" => {
                    turn_error(&mut found, &message["error"], at)
                }
                Some("assistant") => {
                    count(&mut stats, message);
                    let mut content = Vec::new();
                    let mut results = Vec::new();
                    for part in message["content"].as_array().into_iter().flatten() {
                        match part["type"].as_str() {
                            Some("text") => {
                                content.push(json!({"type":"text", "text":part["text"]}));
                            }
                            Some("reasoning") => {
                                content.push(json!({"type":"thinking", "thinking":part["text"]}));
                            }
                            Some("tool") => {
                                stats.tool_calls += 1;
                                if let Some((call, result)) = self.call(part) {
                                    content.push(call);
                                    results.extend(result);
                                }
                            }
                            _ => {}
                        }
                    }
                    feed(&mut found, "assistant", json!(content));
                    turn_error(&mut found, &message["error"], at);
                    if !results.is_empty() {
                        feed(&mut found, "user", json!(results));
                    }
                }
                _ => {}
            }
        }
        self.links = found.links();
        self.messages = found.messages();
        self.pictures = found.pictures();
        self.turn_start = found.turn_start();
        self.stats = stats;
    }

    /// The call `part` as the collector reads one, OpenCode's file tools as
    /// the ones it knows by the file's whole path, and its result once it
    /// has one.
    fn call(&self, part: &Value) -> Option<(Value, Option<Value>)> {
        let name = part["name"].as_str()?;
        let id = part["id"].as_str()?;
        let input = &part["state"]["input"];
        let path = input["filePath"].as_str().or(input["path"].as_str());
        let call = file_call(id, name, input, path)
            .unwrap_or_else(|| json!({"type":"tool_use", "id":id, "name":name, "input":input}));
        let call = if SEARCHING.contains(&name) {
            unlinked(call)
        } else {
            call
        };
        let state = &part["state"];
        let result = match state["status"].as_str() {
            Some("completed") => {
                let parts: Vec<Value> = state["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| match c["type"].as_str()? {
                        "text" => Some(json!({"type":"text", "text":c["text"]})),
                        "file" => Some(json!({"type":"file", "uri":c["uri"]})),
                        _ => None,
                    })
                    .collect();
                Some(json!({"type":"tool_result", "tool_use_id":id, "content":parts}))
            }
            // A call that failed, as a question the user dismissed does.
            Some("error") => Some(json!({"type":"tool_result", "tool_use_id":id,
                "is_error":true, "content":state["error"]})),
            _ => None,
        };
        Some((call, result))
    }
}

/// Whether the conversation is exported again, the database written as
/// `written` at `now`, the `last` export asked for when it was as the files
/// say and how long ago. A database that keeps changing is some conversation
/// of the login at work, maybe another one, so it is exported at most once
/// in [`BUSY_FOR`], and once more as soon as the writing stops.
fn due(last: Option<(&[FileStamp], Duration)>, written: &[FileStamp], now: SystemTime) -> bool {
    let Some((was, ago)) = last else {
        return true;
    };
    if was == written {
        return written.iter().all(Option::is_none) && ago >= STALE_AFTER;
    }
    let quiet = written
        .iter()
        .flatten()
        .map(|(modified, _)| modified)
        .max()
        .and_then(|newest| now.duration_since(*newest).ok());
    ago >= BUSY_FOR || quiet.is_some_and(|quiet| quiet >= SETTLED_AFTER)
}

fn turn_error(found: &mut Collector, error: &Value, at: Option<u64>) {
    if error["name"] == "MessageAbortedError" {
        return;
    }
    let message = error["message"]
        .as_str()
        .or_else(|| error["data"]["message"].as_str())
        .or_else(|| error.as_str())
        .unwrap_or_default();
    match error["response"]["body"].as_str() {
        Some(body) if !body.trim().is_empty() && !message.contains(body) => {
            found.turn_error(&format!("{message}\n{body}"), at)
        }
        _ => found.turn_error(message, at),
    }
}

/// What the assistant's `message` tells of the model and the tokens used.
fn count(stats: &mut ConversationStats, message: &Value) {
    if let Some(model) = message["model"]["id"].as_str().filter(|m| !m.is_empty()) {
        stats.model = Some(model.into());
    }
    let used = &message["tokens"];
    crate::count_call(
        stats,
        used["input"].as_u64(),
        used["output"].as_u64(),
        used["cache"]["read"].as_u64(),
        used["cache"]["write"].as_u64(),
    );
}

/// `ms`, milliseconds since the epoch, as the time the collector reads.
fn iso(ms: u64) -> String {
    let (days, rest) = ((ms / 86_400_000) as i64, ms % 86_400_000);
    let (year, month, day) = crate::time::civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3_600_000,
        rest / 60_000 % 60,
        rest / 1000 % 60,
        rest % 1000
    )
}

impl ConversationReader for Transcript {
    fn pictures(&mut self) -> Pictures {
        Pictures {
            by_message: self.pictures.by_message.clone(),
            fresh: std::mem::take(&mut self.pictures.fresh),
        }
    }

    fn messages(&self) -> Vec<tsumugi_model::conversation::Message> {
        self.messages.clone()
    }
    fn turn_start(&self) -> usize {
        self.turn_start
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
        self.links.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::{Kind, Touch};
    use tsumugi_model::Agent;

    #[test]
    fn latest_context_counts_cached_input_once() {
        let mut t = reader(std::path::Path::new("/w"), &json!({})).0;
        let mut messages = vec![
            json!({"type":"assistant","tokens":{"input":500}}),
            json!({"type":"assistant","tokens":{"input":10,"output":90,"cache":{"read":2,"write":3}}}),
            json!({"type":"assistant"}),
        ];
        t.take(&json!({"messages":messages}));
        assert_eq!(t.stats.context_used, Some(15));
        messages.push(json!({"type":"compaction"}));
        t.take(&json!({"messages":messages}));
        assert_eq!(t.stats.context_used, None);
    }

    #[test]
    fn a_failed_idle_marker_keeps_the_response_body_once() {
        let mut t = reader(std::path::Path::new("/w"), &json!({})).0;
        let error =
            json!({"type":"provider.auth","message":"denied","response":{"body":"details"}});
        t.take(&json!({"messages":[
        {"type":"idle","outcome":"interrupted","error":{"message":"stop"}},
        {"type":"assistant","error":error},
        {"type":"idle","outcome":"failed","error":error},
        {"type":"idle","outcome":"failed","error":{"message":"other"}}
        ]}));
        let ms = t.messages();
        assert_eq!(ms.len(), 2);
        assert_eq!(ms[0].text, "denied\ndetails");
        assert_eq!(ms[1].text, "other");
    }

    #[test]
    fn opencode_errors_exclude_aborted_messages() {
        let d = std::path::Path::new("/w");
        let mut t = reader(d, &json!({})).0;
        t.take(&json!({"messages":[{"type":"assistant","error":{"name":"MessageAbortedError","data":{"message":"stop"}}},{"type":"assistant","error":{"name":"APIError","data":{"message":"bad"}}}]}));
        let ms = t.messages();
        assert_eq!(ms.iter().filter(|m| m.turn_error).count(), 1);
        assert_eq!(ms.last().unwrap().text, "bad");
    }

    /// A reader of `exported`, as an `opencode` standing in for OpenCode's
    /// hands it over, of a session in `cwd`; the stand-in counts the times
    /// it is asked in `asked`.
    fn reader(cwd: &Path, exported: &Value) -> (Transcript, tempfile::TempDir, PathBuf) {
        let (dir, opencode) = crate::testing::program(
            "opencode",
            &format!(
                "echo x >> \"$0.asked\"\n[ \"$*\" = 'session export ses_a --standalone' ] || exit 1\ncat <<'EOF'\n{exported}\nEOF"
            ),
        );
        let mut context = AgentContext::builtin(Agent::OpenCode);
        context.launch.command = vec![opencode.display().to_string()];
        let asked = opencode.with_extension("asked");
        let mut reader = Transcript::open(context, "ses_a".into(), cwd, cwd);
        reader.data = dir.path().join("data");
        (reader, dir, asked)
    }

    fn asked(path: &Path) -> usize {
        std::fs::read_to_string(path).map_or(0, |s| s.lines().count())
    }

    /// What `reader` reads once the export it asks for has ended.
    fn settled(reader: &mut Transcript) -> Links {
        let mut links = reader.read();
        for _ in 0..3000 {
            if reader.running.is_none() {
                return links;
            }
            std::thread::sleep(Duration::from_millis(10));
            links = reader.read();
        }
        panic!("the export did not end");
    }

    #[test]
    #[cfg_attr(windows, ignore = "written with Unix paths")]
    fn a_picture_a_call_returned_belongs_to_the_call() {
        let dir = tempfile::tempdir().unwrap();
        let exported = json!({"messages":[
            {"type":"assistant", "id":"m1", "time":{"created":1_792_859_012_100_u64}, "content":[
                {"type":"tool", "id":"t1", "name":"shot", "state":{"status":"completed", "input":{},
                    "content":[{"type":"text", "text":"Taken"},
                        {"type":"file", "uri":"data:image/png;base64,AAAA", "mime":"image/png"},
                        {"type":"file", "uri":"data:text/plain;base64,AAAA", "mime":"text/plain"}]}}]}
        ]});
        let (mut reader, _held, _) = reader(dir.path(), &exported);
        settled(&mut reader);
        let tool = reader.messages()[0].tool.clone().unwrap();
        assert_eq!(tool.output.as_deref(), Some("Taken"));
        let pictures = reader.pictures();
        assert_eq!(
            (pictures.by_message[0].0, pictures.by_message[0].1.len()),
            (0, 1)
        );
        assert_eq!(pictures.fresh.len(), 1);
        assert!(reader.pictures().fresh.is_empty());
    }

    #[test]
    #[cfg_attr(windows, ignore = "written with Unix paths")]
    fn prompts_replies_and_file_tools_supply_links_and_the_conversation_is_counted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("src.rs"), "fn main() {}").unwrap();
        std::fs::write(dir.path().join("report.md"), "report").unwrap();
        let exported = json!({"info":{"id":"ses_a"}, "messages":[
            {"type":"user", "id":"m1", "time":{"created":1_792_859_012_076_u64}, "text":"see https://user.example"},
            {"type":"assistant", "id":"m2", "time":{"created":1_792_859_012_088_u64},
                "model":{"id":"slow", "providerID":"fake"},
                "tokens":{"input":10, "output":6, "reasoning":0, "cache":{"read":4, "write":0}},
                "content":[
                    {"type":"reasoning", "text":"https://thought.example"},
                    {"type":"text", "text":"[Report](report.md:3) https://docs.example"},
                    {"type":"tool", "id":"t1", "name":"read",
                        "state":{"status":"completed", "input":{"filePath":"src.rs"},
                            "content":[{"type":"text", "text":"https://inside-file.example"}]}},
                    {"type":"tool", "id":"t2", "name":"shell",
                        "state":{"status":"completed", "input":{"command":"curl https://shell.example"},
                            "content":[{"type":"text", "text":"https://shell-output.example"}]}}]},
            {"type":"idle", "id":"m3", "time":{"created":1_792_859_013_981_u64}, "outcome":"succeeded"}
        ]});
        let (mut reader, _held, _) = reader(dir.path(), &exported);
        let links = settled(&mut reader);
        let urls: Vec<&str> = links.urls.iter().map(|l| l.target.as_str()).collect();
        assert_eq!(
            reader
                .messages()
                .iter()
                .filter(|m| m.tool.is_none())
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
        let touched: Vec<(String, Kind)> = links
            .files
            .iter()
            .map(|l| (l.target.clone(), l.kind))
            .collect();
        assert!(touched.contains(&(
            dir.path().join("src.rs").display().to_string(),
            Kind::File(Touch::Read)
        )));
        let stats = reader.stats();
        assert_eq!(stats.model.as_deref(), Some("slow"));
        assert_eq!(stats.user_turns, 1);
        assert_eq!(stats.tool_calls, 2);
        assert_eq!(stats.last_user_ms, Some(1_792_859_012_076));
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
    #[cfg_attr(windows, ignore = "written with Unix paths")]
    fn every_call_is_in_the_conversation_with_what_it_was_given_and_whether_it_failed() {
        use tsumugi_model::conversation::tools;
        let dir = tempfile::tempdir().unwrap();
        let tool = |id: &str, name: &str, state: Value| json!({"type":"tool", "id":id, "name":name, "state":state});
        let done = |input: Value, text: &str| {
            json!({"status":"completed", "input":input,
            "content":[{"type":"text", "text":text}]})
        };
        let exported = json!({"messages":[
            {"type":"assistant", "id":"m1", "time":{"created":1_u64}, "content":[
                tool("t1", "edit", done(json!({"path":"a.rs", "oldString":"1", "newString":"2\n3"}), "")),
                tool("t2", "write", done(json!({"filePath":"b.rs", "content":"x"}), "")),
                tool("t3", "shell", json!({"status":"error", "input":{"command":"curl https://given.example"},
                    "error":"exit 1 https://error.example"})),
                tool("t4", "grep", done(json!({"pattern":"main"}), "https://found.example")),
                tool("t5", "glob", done(json!({"pattern":"*.rs"}), "a.rs"))]}
        ]});
        let (mut reader, _held, _) = reader(dir.path(), &exported);
        let links = settled(&mut reader);
        assert!(links.urls.is_empty(), "{:?}", links.urls);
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
                ("shell", true),
                ("grep", false),
                ("glob", false)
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
        assert_eq!(
            tools::command(&calls[2]).as_deref(),
            Some("curl https://given.example")
        );
        assert_eq!(
            calls[2].output.as_deref(),
            Some("exit 1 https://error.example")
        );
        assert_eq!(reader.stats().tool_calls, 5);
    }

    #[test]
    #[cfg_attr(windows, ignore = "written with Unix paths")]
    fn a_question_is_read_asked_answered_and_turned_away() {
        let dir = tempfile::tempdir().unwrap();
        let long = "o".repeat(5_000);
        let input = json!({"questions":[{"header":"Way", "question":long, "multiple":false,
            "options":[{"label":"A", "description":"a"}, {"label":"B", "description":"b"}]}]});
        let question = |id: &str, state: Value| json!({"type":"tool", "id":id, "name":"question", "state":state});
        let exported = json!({"messages":[
            {"type":"assistant", "id":"m1", "time":{"created":1_u64}, "content":[
                question("q1", json!({"status":"completed", "input":input,
                    "content":[{"type":"text", "text":format!(
                        "User has answered your questions: \"{long}\"=\"B\". Go on.")}]})),
                question("q2", json!({"status":"error", "input":input,
                    "error":"The user dismissed this question"})),
                question("q3", json!({"status":"running", "input":input}))]}
        ]});
        let (mut reader, _held, _) = reader(dir.path(), &exported);
        settled(&mut reader);
        let asked: Vec<_> = reader
            .messages()
            .into_iter()
            .filter_map(|m| m.tool)
            .collect();
        assert_eq!(asked[0].questions().unwrap()[0].text, long);
        assert_eq!(asked[0].answered(), [Some("B".into())]);
        assert!(!asked[0].dismissed() && !asked[0].asks_still());
        assert!(asked[1].dismissed() && !asked[1].asks_still());
        assert!(asked[2].asks_still());
    }

    #[test]
    #[cfg_attr(windows, ignore = "written with Unix paths")]
    fn the_conversation_is_exported_apart_from_the_reader_and_again_only_once_the_database_changes()
    {
        let dir = tempfile::tempdir().unwrap();
        let exported = json!({"messages":[{"type":"user", "text":"hi", "time":{"created":1}}]});
        let (mut reader, _held, count) = reader(dir.path(), &exported);
        let db = reader.database()[1].clone();
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        std::fs::write(&db, "").unwrap();
        let earlier = SystemTime::now() - SETTLED_AFTER;
        let modified = |at: SystemTime| {
            std::fs::File::options()
                .write(true)
                .open(&db)
                .unwrap()
                .set_modified(at)
                .unwrap()
        };
        modified(earlier);
        // The first read goes on without the export it asked for.
        assert_eq!(reader.read().urls, Vec::new());
        settled(&mut reader);
        settled(&mut reader);
        assert_eq!(asked(&count), 1);
        assert_eq!(reader.stats().user_turns, 1);
        modified(earlier - Duration::from_secs(1));
        settled(&mut reader);
        assert_eq!(asked(&count), 2);
    }

    #[test]
    fn a_busy_database_is_exported_at_most_once_in_a_while_and_again_once_it_settles() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let then = [Some((at, 0)), Some((at, 0))];
        let written = [Some((at + Duration::from_secs(5), 0)), Some((at, 0))];
        let unknown = [None, None];
        let just = Duration::from_secs(1);
        let busy = at + Duration::from_secs(5);
        let settled = busy + SETTLED_AFTER;
        assert!(due(None, &written, busy));
        // Unchanged, it is not asked again, unless the files cannot say.
        assert!(!due(Some((&then, BUSY_FOR * 10)), &then, settled));
        assert!(!due(Some((&unknown, just)), &unknown, settled));
        assert!(due(Some((&unknown, STALE_AFTER)), &unknown, settled));
        // Changed while written to, it waits out the while.
        assert!(!due(Some((&then, just)), &written, busy));
        assert!(due(Some((&then, BUSY_FOR)), &written, busy));
        // Changed and left alone, it is asked at once.
        assert!(due(Some((&then, just)), &written, settled));
    }

    #[test]
    fn times_are_written_as_the_collector_reads_them() {
        assert_eq!(iso(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso(1_792_859_012_076), "2026-10-24T16:23:32.076Z");
        assert_eq!(
            crate::time::timestamp_ms(&json!(iso(1_792_859_012_076))),
            Some(1_792_859_012_076)
        );
    }

    #[test]
    fn incoming_envelopes() {
        crate::links::check_incoming(|raw| {
            let root = tempfile::tempdir().unwrap();
            let mut r = reader(root.path(), &json!({})).0;
            r.take(&json!({"messages":[{"type":"user","text":raw}]}));
            r.messages()
        });
    }

    #[test]
    fn a_turn_begun_by_a_tsumugi_message_clears_earlier_await_reply_once_it_answers() {
        use tsumugi_model::conversation::reply::awaits_reply;
        let d = Path::new("/w");
        let mut t = reader(d, &json!({})).0;
        let judged = |t: &Transcript| {
            let ms = t.messages();
            awaits_reply(&ms[t.turn_start().min(ms.len())..])
        };
        let await_call = json!({
            "type": "tool", "id": "t1", "name": "tsumugi_await_reply",
            "state": {"status": "completed", "input": {}, "content": [{"type": "text", "text": "Noted"}]}
        });
        t.take(&json!({"messages": [
            {"type": "user", "text": "Start"},
            {"type": "assistant", "content": [await_call, {"type": "text", "text": "Choose A or B."}]},
            {"type": "idle", "outcome": "succeeded"},
            {"type": "user", "text": "[message] from worker (w1) working in /w:\nworker_done\noutcome: succeeded\nsummary: done"}
        ]}));
        assert!(judged(&t), "boundary alone keeps wait");

        t.take(&json!({"messages": [
            {"type": "user", "text": "Start"},
            {"type": "assistant", "content": [await_call, {"type": "text", "text": "Choose A or B."}]},
            {"type": "idle", "outcome": "succeeded"},
            {"type": "user", "text": "[message] from worker (w1) working in /w:\nworker_done\noutcome: succeeded\nsummary: done"},
            {"type": "assistant", "content": [{"type": "text", "text": "Worker completed."}]},
            {"type": "idle", "outcome": "succeeded"}
        ]}));
        assert!(!judged(&t));
        assert!(
            t.messages()
                .iter()
                .all(|m| !m.text.contains("[message] from "))
        );

        t.take(&json!({"messages": [
            {"type": "user", "text": "Start"},
            {"type": "assistant", "content": [await_call, {"type": "text", "text": "Choose A or B."}]},
            {"type": "idle", "outcome": "succeeded"},
            {"type": "user", "text": "[message] from worker (w1) working in /w:\nworker_done\noutcome: succeeded\nsummary: done"},
            {"type": "assistant", "content": [{"type": "text", "text": "Worker completed. Merge now?"}]},
            {"type": "idle", "outcome": "succeeded"}
        ]}));
        assert!(judged(&t));
    }
}
