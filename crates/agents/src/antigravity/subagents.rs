//! Child conversations named by Antigravity's summary database.
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use serde_json::Value;

use super::past::transcript_path;
use crate::subagents::*;
use crate::tail::{Tail, Tailed, file_stamp};
use crate::{Followed, WorkBehind};

struct Summary {
    id: String,
    name: String,
    standing: Standing,
    waiting: bool,
    modified: Option<u64>,
}

fn query(db: &Path, parent: &str) -> rusqlite::Result<Vec<Summary>> {
    let connection = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(Duration::from_millis(10))?;
    let mut statement = connection.prepare(
        "SELECT conversation_id,agent_name,status,killed,not_fully_idle,has_waiting_steps,
                unixepoch(last_modified_time)
         FROM conversation_summaries
         WHERE spawner_conversation_id=?1
            OR (spawner_conversation_id='' AND parent_conversation_id=?1)
         ORDER BY last_modified_time,conversation_id",
    )?;
    statement
        .query_map([parent], |row| {
            let status: String = row.get(2)?;
            let waiting = row.get(5)?;
            let standing = match status.trim_start_matches("CASCADE_RUN_STATUS_") {
                _ if row.get::<_, bool>(3)? => Standing::Stopped,
                "ERROR" | "FAILED" => Standing::Failed,
                "CANCELED" | "CANCELLED" | "STOPPED" => Standing::Stopped,
                "BUSY" | "RUNNING" | "CANCELING" => Standing::Running,
                _ if waiting || row.get::<_, bool>(4)? => Standing::Running,
                _ => Standing::Done,
            };
            Ok(Summary {
                id: row.get(0)?,
                name: row.get(1)?,
                standing,
                waiting,
                modified: row
                    .get::<_, Option<i64>>(6)?
                    .and_then(|s| u64::try_from(s).ok())
                    .map(|s| s * 1000),
            })
        })?
        .collect()
}

type DatabaseStamp = (u64, Option<u64>);

pub(super) struct Behind {
    root: PathBuf,
    parent: String,
    stamp: Option<DatabaseStamp>,
    retry: bool,
    rows: Vec<Summary>,
}

impl Behind {
    pub(super) fn new(root: PathBuf, parent: String) -> Self {
        Self {
            root,
            parent,
            stamp: None,
            retry: false,
            rows: Vec::new(),
        }
    }

    fn database(&self) -> (PathBuf, Option<DatabaseStamp>) {
        let db = self.root.join("conversation_summaries.db");
        let stamp = file_stamp(&db).map(|s| (s, file_stamp(&db.with_extension("db-wal"))));
        (db, stamp)
    }

    fn refresh(&mut self) {
        let (db, stamp) = self.database();
        if !self.retry && stamp == self.stamp {
            return;
        }
        self.retry = false;
        self.rows.clear();
        self.stamp = stamp;
        if stamp.is_some() {
            match query(&db, &self.parent) {
                Ok(rows) => {
                    self.rows = rows
                        .into_iter()
                        .filter(|r| {
                            !r.id.is_empty()
                                && r.id
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                        })
                        .collect()
                }
                Err(rusqlite::Error::SqliteFailure(e, _))
                    if matches!(
                        e.code,
                        rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                    ) =>
                {
                    self.retry = true
                }
                Err(_) => {}
            }
        }
    }

    fn standing(&self, row: &Summary) -> Standing {
        if row.standing == Standing::Running
            && !recent(row.modified)
            && !recent(written(&transcript_path(&self.root, &row.id)))
        {
            Standing::Stopped
        } else {
            row.standing
        }
    }
}

impl WorkBehind for Behind {
    fn follow(&mut self) -> Followed {
        self.refresh();
        let mut result = Followed::default();
        for row in &self.rows {
            if self.standing(row) == Standing::Running {
                result.running = true;
                result.asking |= row.waiting;
            }
        }
        result
    }
}

#[derive(Default)]
struct Steps {
    tail: Tail,
    steps: Vec<Step>,
}

impl Steps {
    fn read(&mut self, path: &Path) -> Vec<Step> {
        match self.tail.read(path) {
            Tailed::Missing => self.steps.clear(),
            Tailed::Unreadable => {}
            Tailed::Lines {
                restarted, values, ..
            } => {
                if restarted {
                    self.steps.clear();
                }
                for record in values {
                    if record["type"] != "PLANNER_RESPONSE" {
                        continue;
                    }
                    if let Some(text) = record["content"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        self.steps.push(Step::Said(clip(text)));
                    }
                    for call in calls(&record) {
                        if let Some(name) = call["name"].as_str() {
                            self.steps.push(Step::Tool {
                                name: name.into(),
                                about: clip(&call["args"].to_string()),
                            });
                        }
                    }
                    trim(&mut self.steps);
                }
            }
        }
        self.steps.clone()
    }
}

fn calls(record: &Value) -> impl Iterator<Item = &Value> {
    record["tool_calls"].as_array().into_iter().flatten()
}

pub(super) struct Assignment {
    role: Option<String>,
    kind: Option<String>,
    prompt: String,
    started_ms: Option<u64>,
}

impl Assignment {
    pub(super) fn new(input: &Value) -> Self {
        let text = |key: &str| input[key].as_str().map(str::to_owned);
        Self {
            role: text("Role"),
            kind: text("TypeName"),
            prompt: text("Prompt").unwrap_or_default(),
            started_ms: None,
        }
    }
}

pub(super) struct Children {
    behind: Behind,
    assignments: HashMap<String, Assignment>,
    files: HashMap<String, Steps>,
}

impl Children {
    pub(super) fn new(root: PathBuf, id: String) -> Self {
        Self {
            behind: Behind::new(root, id),
            assignments: HashMap::new(),
            files: HashMap::new(),
        }
    }

    pub(super) fn stamp(&self, hash: &mut impl Hasher) -> Option<()> {
        // Unlocking SQLite need not change either file.
        if self.behind.retry {
            return None;
        }
        self.behind.database().1.hash(hash);
        for row in &self.behind.rows {
            row.id.hash(hash);
            std::mem::discriminant(&self.behind.standing(row)).hash(hash);
            file_stamp(&transcript_path(&self.behind.root, &row.id)).hash(hash);
        }
        Some(())
    }

    pub(super) fn restart(&mut self) {
        // Only the assignments came from the parent. Its absence must not
        // invalidate the database stamp or the children's read offsets.
        self.assignments.clear();
    }

    pub(super) fn created(&mut self, mut assignment: Assignment, content: &str, at: Option<u64>) {
        // The result embeds a JSON object between two blocks of prose.
        let Some((_, body)) = content.split_once("Created the following subagent:") else {
            return;
        };
        if let Ok(value) = Value::deserialize(&mut serde_json::Deserializer::from_str(body))
            && let Some(id) = value["conversationId"].as_str()
        {
            assignment.started_ms = at;
            self.assignments.insert(id.into(), assignment);
        }
    }

    pub(super) fn agents(&mut self) -> Vec<Agent> {
        self.behind.refresh();
        let mut held = Vec::new();
        for row in &self.behind.rows {
            let standing = self.behind.standing(row);
            let assignment = self.assignments.get(&row.id);
            held.push(Held {
                agent: Agent {
                    call: row.id.clone(),
                    id: Some(row.id.clone()),
                    description: assignment
                        .and_then(|a| a.role.clone())
                        .unwrap_or_else(|| row.name.clone()),
                    kind: assignment.and_then(|a| a.kind.clone()),
                    title: None,
                    prompt: assignment.map(|a| a.prompt.clone()).unwrap_or_default(),
                    standing,
                    started_ms: assignment.and_then(|a| a.started_ms),
                    ended_ms: (standing != Standing::Running)
                        .then_some(row.modified)
                        .flatten(),
                    steps: Vec::new(),
                },
                ended: row.modified.unwrap_or_default(),
            });
        }
        held.sort_by_key(|h| h.agent.started_ms);
        let mut agents = latest(&held);
        self.files
            .retain(|id, _| agents.iter().any(|a| a.call == *id));
        for agent in &mut agents {
            let path = transcript_path(&self.behind.root, &agent.call);
            agent.steps = self
                .files
                .entry(agent.call.clone())
                .or_default()
                .read(&path);
        }
        agents
    }
}
