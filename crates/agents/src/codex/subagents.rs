//! Direct Codex children, discovered from the parent's launch records.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::transcript::{find, thread_id};
use crate::subagents::*;
use crate::tail::{Tail, Tailed, file_stamp};
use crate::time::timestamp_ms;
use crate::{Followed, WorkBehind};

#[derive(Default)]
struct Rollout {
    path: Option<PathBuf>,
    tried: Option<Instant>,
    tail: Tail,
}

impl Rollout {
    fn read(&mut self, root: &Path, id: &str) -> Tailed {
        if self.path.is_none() && self.due() {
            self.path = find(root, id);
            self.tried = Some(Instant::now());
        }
        let lines = self.tail.read_at(self.path.as_deref());
        if matches!(lines, Tailed::Missing) {
            self.path = None;
        }
        lines
    }

    fn due(&self) -> bool {
        self.tried
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(30))
    }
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
            Tailed::Missing => return Followed::default(),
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
    notice: Option<Standing>,
    outcome: Standing,
    ended: Option<u64>,
}

impl Child {
    fn read(&mut self, root: &Path, parent: &str, steps: bool) {
        let agent = &mut self.held.agent;
        let id = agent.id.as_deref().unwrap();
        match self.file.read(root, id) {
            Tailed::Missing => self.valid = false,
            Tailed::Unreadable => {}
            Tailed::Lines {
                restarted, values, ..
            } => {
                if restarted {
                    self.valid = false;
                    self.start = 0;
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
                            Some("task_started" | "turn_started") => Standing::Running,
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
        agent.standing = self.notice.unwrap_or(self.outcome);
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
    children: Vec<Child>,
}

impl Children {
    fn notice(&mut self, id: &str, status: &Value) {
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
            child.notice = (state != Standing::Running).then_some(state);
        }
    }

    pub(super) fn take(&mut self, v: &Value) {
        let p = &v["payload"];
        let item = &p["item"];
        let call = p["call_id"].as_str().unwrap_or_default();
        let (id, call, name) = match (v["type"].as_str(), p["type"].as_str()) {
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
                if self.launches.contains_key(call) =>
            {
                let Some(output) = p["output"]
                    .as_str()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                else {
                    return;
                };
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
                    self.notice(id, &item["kind"]);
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
                        self.notice(id, &data["status"]);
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
            self.notice(&id, &Value::String("started".into()));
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
                    started_ms: timestamp_ms(&v["timestamp"]),
                    ended_ms: None,
                    steps: Vec::new(),
                },
                ended: 0,
            },
            file: Rollout::default(),
            valid: false,
            start: 0,
            notice: None,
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
        latest(
            &self
                .children
                .iter()
                .filter(|c| c.valid)
                .map(|c| c.held.clone())
                .collect::<Vec<_>>(),
        )
    }

    pub(super) fn stamp(&self, path: &Path) -> Option<u64> {
        let mut hash = DefaultHasher::new();
        file_stamp(path)?.hash(&mut hash);
        for child in &self.children {
            let path = child.file.path.as_deref();
            path.and_then(file_stamp).hash(&mut hash);
            recent(path.and_then(written)).hash(&mut hash);
            if path.is_none() {
                child.file.due().hash(&mut hash);
            }
        }
        Some(hash.finish())
    }
}
