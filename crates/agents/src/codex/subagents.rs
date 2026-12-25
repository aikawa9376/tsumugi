//! Direct Codex children, discovered from the parent's launch records.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

use super::transcript::{find, inside, thread_id};
use crate::subagents::*;
use crate::tail::{Tail, Tailed, file_stamp};
use crate::time::timestamp_ms;
use crate::{Followed, WorkBehind};

#[derive(Default)]
struct Rollout {
    path: Option<PathBuf>,
    missing: Vec<(PathBuf, Option<SystemTime>)>,
    tail: Tail,
}

impl Rollout {
    fn read(&mut self, root: &Path, id: &str) -> Tailed {
        if self.path.is_none() {
            if self.missing.is_empty() {
                self.missing = directories(root, id)
                    .into_iter()
                    .map(|dir| {
                        let at = modified(&dir);
                        (dir, at)
                    })
                    .collect();
                self.path = self
                    .missing
                    .iter()
                    .find_map(|(dir, _)| inside(dir, &format!("-{id}.jsonl"), 0))
                    .or_else(|| find(root, id));
            } else {
                for (dir, at) in &mut self.missing {
                    let now = modified(dir);
                    if *at != now {
                        *at = now;
                        self.path = inside(dir, &format!("-{id}.jsonl"), 0);
                        if self.path.is_some() {
                            break;
                        }
                    }
                }
            }
        }
        let lines = self.tail.read_at(self.path.as_deref());
        if matches!(lines, Tailed::Missing) && self.path.take().is_some() {
            self.missing.clear();
        }
        lines
    }
}

fn modified(dir: &Path) -> Option<SystemTime> {
    dir.metadata().ok()?.modified().ok()
}

// After the first search, watch only the likely creation directories. A
// UUIDv7 dates the launch in UTC, but Codex files it by local calendar day.
fn directories(root: &Path, id: &str) -> Vec<PathBuf> {
    let sessions = root.join("sessions");
    let mut dirs = vec![sessions.clone(), root.join("archived_sessions")];
    if let Ok(uuid) = uuid::Uuid::parse_str(id)
        && uuid.get_version_num() == 7
    {
        let day = (uuid.as_u128() >> 80) as i64 / 86_400_000;
        for d in [day, day - 1, day + 1] {
            let (y, m, d) = crate::time::civil_from_days(d);
            dirs.push(sessions.join(format!("{y:04}/{m:02}/{d:02}")));
        }
    }
    dirs
}

pub(super) struct Behind {
    root: PathBuf,
    parent: String,
    file: Rollout,
    children: Children,
}

impl Behind {
    pub(super) fn new(root: PathBuf, parent: String) -> Self {
        Self {
            root,
            parent,
            file: Rollout::default(),
            children: Children::default(),
        }
    }
}

impl WorkBehind for Behind {
    fn follow(&mut self) -> Followed {
        match self.file.read(&self.root, &self.parent) {
            Tailed::Missing => {
                self.children = Children::default();
                return Followed::default();
            }
            Tailed::Lines {
                restarted, values, ..
            } => {
                if restarted {
                    self.children = Children::default();
                }
                for v in values {
                    self.children.take(&v);
                }
            }
            Tailed::Unreadable => {}
        }
        let running = self.children.refresh(&self.root, &self.parent, false);
        Followed {
            running,
            asking: false,
        }
    }
}

struct Child {
    held: Held,
    file: Rollout,
    valid: bool,
    start: u64,
    notice: Option<(Standing, Option<u64>)>,
    turn: Option<u64>,
    outcome: Standing,
    ended: Option<u64>,
}

impl Child {
    fn read(&mut self, root: &Path, parent: &str, steps: bool) {
        let agent = &mut self.held.agent;
        let id = agent.id.as_deref().unwrap();
        match self.file.read(root, id) {
            Tailed::Missing => {
                self.valid = false;
                self.ended = None;
                self.turn = None;
                self.outcome = Standing::Running;
                agent.steps.clear();
            }
            Tailed::Unreadable => {}
            Tailed::Lines {
                restarted, values, ..
            } => {
                if restarted {
                    self.valid = false;
                    self.start = 0;
                    self.turn = None;
                    self.outcome = Standing::Running;
                    self.ended = None;
                    agent.steps.clear();
                }
                for v in values {
                    let p = &v["payload"];
                    if v["type"] == "session_meta" && p["id"] == id {
                        let source = &p["source"]["subagent"];
                        self.valid = source["thread_spawned_from_id"] == parent
                            || source["thread_spawn"]["parent_thread_id"] == parent;
                        self.start = p["subagent_history_start_ordinal"]
                            .as_u64()
                            .unwrap_or_default();
                        continue;
                    }
                    if !self.valid || v["ordinal"].as_u64().is_some_and(|n| n < self.start) {
                        continue;
                    }
                    if v["type"] == "event_msg" {
                        self.outcome = match p["type"].as_str() {
                            Some("task_started" | "turn_started") => {
                                self.turn = timestamp_ms(&v["timestamp"]);
                                Standing::Running
                            }
                            Some("task_complete" | "turn_complete") => Standing::Done,
                            Some("error" | "task_failed") => Standing::Failed,
                            Some("turn_aborted" | "shutdown_complete") => Standing::Stopped,
                            _ => continue,
                        };
                        self.ended = timestamp_ms(&v["timestamp"]);
                    } else if steps && v["type"] == "response_item" {
                        match p["type"].as_str() {
                            Some("function_call" | "custom_tool_call") => {
                                if let Some(name) = p["name"].as_str() {
                                    let about = p["arguments"]
                                        .as_str()
                                        .or_else(|| p["input"].as_str())
                                        .unwrap_or_default();
                                    agent.steps.push(Step::Tool {
                                        name: name.into(),
                                        about: clip(about),
                                    });
                                }
                            }
                            Some("message") if p["role"] == "assistant" => {
                                for text in texts(p) {
                                    agent.steps.push(Step::Said(clip(text)));
                                }
                            }
                            _ => {}
                        }
                        trim(&mut agent.steps);
                    }
                }
            }
        }
        let modified = self.file.path.as_deref().and_then(written);
        // Parent and child files can be flushed in either order.
        if let (Some((_, Some(at))), Some(start)) = (self.notice, self.turn)
            && start > at
        {
            self.notice = None;
        }
        agent.standing = self.notice.map_or(self.outcome, |(standing, _)| standing);
        if agent.standing == Standing::Running && !recent(modified) {
            agent.standing = Standing::Stopped;
        }
        agent.ended_ms = if agent.standing == Standing::Running {
            None
        } else {
            self.ended.or(modified)
        };
        self.held.ended = agent.ended_ms.unwrap_or_default();
    }
}

fn texts(payload: &Value) -> impl Iterator<Item = &str> {
    payload["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["text"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

#[derive(Default)]
pub(super) struct Children {
    launches: HashMap<String, Value>,
    closing: HashMap<String, String>,
    waiting: std::collections::HashSet<String>,
    children: Vec<Child>,
}

impl Children {
    fn notice(&mut self, id: &str, status: &Value, at: Option<u64>) {
        let state = match status
            .as_str()
            .or_else(|| status.as_object()?.keys().next().map(String::as_str))
        {
            Some("completed") => Standing::Done,
            Some("errored" | "failed") => Standing::Failed,
            Some("closed" | "shutdown" | "stopped" | "interrupted") => Standing::Stopped,
            Some("started" | "running") => Standing::Running,
            _ => return,
        };
        if let Some(child) = self
            .children
            .iter_mut()
            .find(|c| c.held.agent.id.as_deref() == Some(id))
        {
            child.notice = (state != Standing::Running).then_some((state, at));
        }
    }

    pub(super) fn take(&mut self, v: &Value) {
        let p = &v["payload"];
        let item = &p["item"];
        let at = timestamp_ms(&v["timestamp"]);
        let call = p["call_id"].as_str().unwrap_or_default();
        let (id, call, name) = match (v["type"].as_str(), p["type"].as_str()) {
            (Some("response_item"), Some("function_call"))
                if matches!(p["name"].as_str(), Some("wait" | "wait_agent")) =>
            {
                self.waiting.insert(call.into());
                return;
            }
            (Some("response_item"), Some("function_call")) if p["name"] == "close_agent" => {
                if let Some(args) = p["arguments"]
                    .as_str()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                    && let Some(id) = args["id"].as_str()
                {
                    self.closing.insert(call.into(), id.into());
                }
                return;
            }
            (Some("response_item"), Some("function_call")) if p["name"] == "spawn_agent" => {
                if let Some(args) = p["arguments"]
                    .as_str()
                    .and_then(|s| serde_json::from_str(s).ok())
                {
                    self.launches.insert(call.into(), args);
                }
                return;
            }
            (Some("response_item"), Some("function_call_output"))
                if self.launches.contains_key(call)
                    || self.closing.contains_key(call)
                    || self.waiting.contains(call) =>
            {
                let Some(output) = p["output"]
                    .as_str()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                else {
                    return;
                };
                if self.waiting.remove(call) {
                    if let Some(statuses) = output["status"].as_object() {
                        for (id, status) in statuses {
                            self.notice(id, status, at);
                        }
                    }
                    return;
                }
                if let Some(id) = self.closing.remove(call) {
                    let status = &output["previous_status"];
                    if matches!(status.as_str(), Some("running" | "pending_init")) {
                        self.notice(&id, &Value::String("stopped".into()), at);
                    } else {
                        self.notice(&id, status, at);
                    }
                    return;
                }
                let Some(id) = output["agent_id"].as_str() else {
                    return;
                };
                (
                    id.to_owned(),
                    call,
                    output["nickname"].as_str().unwrap_or(id).to_owned(),
                )
            }
            (Some("event_msg"), Some("item_completed")) if item["type"] == "SubAgentActivity" => {
                let Some(id) = item["agent_thread_id"].as_str() else {
                    return;
                };
                if item["kind"] != "started" {
                    self.notice(id, &item["kind"], at);
                    return;
                }
                (
                    id.to_owned(),
                    item["id"].as_str().unwrap_or(id),
                    item["agent_path"].as_str().unwrap_or(id).to_owned(),
                )
            }
            (Some("response_item"), Some("message")) if p["role"] == "user" => {
                for text in texts(p) {
                    if let Some(inner) = text
                        .strip_prefix("<subagent_notification>")
                        .and_then(|s| s.strip_suffix("</subagent_notification>"))
                        && let Ok(data) = serde_json::from_str::<Value>(inner)
                        && let Some(id) = data["agent_id"].as_str()
                    {
                        self.notice(id, &data["status"], at);
                    }
                }
                return;
            }
            _ => return,
        };
        if !thread_id(&id) {
            return;
        }
        let args = self.launches.remove(call).unwrap_or_default();
        if self
            .children
            .iter()
            .any(|c| c.held.agent.id.as_ref() == Some(&id))
        {
            self.notice(&id, &Value::String("started".into()), at);
            return;
        }
        let prompt = args["message"]
            .as_str()
            .filter(|s| !s.starts_with("gAAAA"))
            .unwrap_or_default()
            .to_owned();
        self.children.push(Child {
            held: Held {
                agent: Agent {
                    call: call.into(),
                    id: Some(id),
                    description: name,
                    kind: args["agent_type"].as_str().map(str::to_owned),
                    title: None,
                    prompt,
                    standing: Standing::Running,
                    started_ms: at,
                    ended_ms: None,
                    steps: Vec::new(),
                },
                ended: 0,
            },
            file: Rollout::default(),
            valid: false,
            start: 0,
            notice: None,
            turn: None,
            outcome: Standing::Running,
            ended: None,
        });
    }

    fn refresh(&mut self, root: &Path, parent: &str, steps: bool) -> bool {
        let mut running = false;
        for child in &mut self.children {
            child.read(root, parent, steps);
            running |= child.valid && child.held.agent.standing == Standing::Running;
        }
        running
    }

    pub(super) fn agents(&mut self, root: &Path, parent: &str) -> Vec<Agent> {
        self.refresh(root, parent, true);
        latest(self.children.iter().filter(|c| c.valid).map(|c| &c.held))
    }

    pub(super) fn stamp(&self, path: &Path) -> Option<u64> {
        let mut hash = DefaultHasher::new();
        file_stamp(path)?.hash(&mut hash);
        for child in &self.children {
            let path = child.file.path.as_deref();
            path.and_then(file_stamp).hash(&mut hash);
            recent(path.and_then(written)).hash(&mut hash);
            if path.is_none() {
                for (dir, _) in &child.file.missing {
                    modified(dir).hash(&mut hash);
                }
            }
        }
        Some(hash.finish())
    }
}
