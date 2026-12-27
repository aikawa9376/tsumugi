//! Consumption recorded by the sessions that worked on a shown task.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tsumugi_agents::ConversationReader;
use tsumugi_model::{ConversationStats, Session, SessionId, TaskUsage};
use tsumugi_protocol::DetailsChange;

use super::Watched;
use crate::delegation::{self, app};

struct Reader {
    conversation: String,
    reader: Box<dyn ConversationReader>,
    stats: ConversationStats,
    finalized: bool,
}

impl Reader {
    fn new(conversation: String, reader: Box<dyn ConversationReader>) -> Self {
        Self {
            conversation,
            reader,
            stats: ConversationStats::default(),
            finalized: false,
        }
    }

    fn refresh(&mut self, ended: bool) {
        if !ended || !self.finalized {
            self.stats = if ended {
                self.reader.final_stats()
            } else {
                self.reader.refresh_stats()
            };
            self.finalized = ended;
        }
    }
}

type Task = (String, PathBuf, Option<SessionId>);

#[derive(Default)]
struct Membership {
    records: Option<Arc<[delegation::Session]>>,
    tasks: Vec<Task>,
    members: Vec<Vec<(Session, bool)>>,
}

impl Membership {
    fn update(&mut self, mut tasks: Vec<Task>, records: Arc<[delegation::Session]>) {
        tasks.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        if self.tasks == tasks
            && self
                .records
                .as_ref()
                .is_some_and(|old| Arc::ptr_eq(old, &records))
        {
            return;
        }
        self.members = tasks
            .iter()
            .map(|(_, dir, leader)| {
                task_sessions(dir, *leader, &records)
                    .into_iter()
                    .map(|r| (recorded(r), r.ended))
                    .collect()
            })
            .collect();
        self.records = Some(records);
        self.tasks = tasks;
    }
}

pub(super) async fn watch(mut watched: Watched) {
    let mut readers = HashMap::<SessionId, Reader>::new();
    let mut membership = Membership::default();
    loop {
        let shown = wanted(&watched.seen());
        let (tasks, left) = {
            let host = watched.host();
            let issues = &host.work().tree().local_issues;
            let mut tasks = Vec::new();
            let mut left = Vec::new();
            for id in shown {
                if let Some(issue) = issues
                    .iter()
                    .find(|i| i.id == id && i.project.is_some() && i.was_started())
                {
                    tasks.push((id, issue.dir.clone(), issue.record));
                } else if host.work().details().task_usage.contains_key(&id) {
                    left.push(DetailsChange::TaskUsage {
                        task: id,
                        usage: None,
                    });
                }
            }
            (tasks, left)
        };
        if !left.is_empty() {
            watched.record(left);
        }
        if tasks.is_empty() {
            readers.clear();
            membership = Membership::default();
        } else if let Ok(records) =
            app::with_store(&app::root(), |store| store.session_records()).await
        {
            membership.update(tasks, records);
            let mut needed = HashMap::new();
            for (session, ended) in membership.members.iter().flatten() {
                let record = session.delegation.expect("a task session is recorded");
                if session.session_id.is_empty() || needed.insert(record, *ended).is_some() {
                    continue;
                }
                if readers
                    .get(&record)
                    .is_some_and(|reader| reader.conversation == session.session_id)
                {
                    continue;
                }
                readers.remove(&record);
                if let Ok(context) = crate::programs::of_session(session).await
                    && let Some(reader) = tsumugi_agents::adapter(session.agent).transcript(
                        &context,
                        &crate::paths::home(),
                        session,
                    )
                {
                    readers.insert(record, Reader::new(session.session_id.clone(), reader));
                }
            }
            readers.retain(|record, _| needed.contains_key(record));
            if readers
                .iter()
                .any(|(id, reader)| !reader.finalized || !needed[id])
            {
                let Ok(held) = crate::environment::spawn_blocking(move || {
                    for (id, reader) in &mut readers {
                        reader.refresh(needed[id]);
                    }
                    readers
                })
                .await
                else {
                    readers = HashMap::new();
                    watched.wait(Duration::from_secs(2), wanted).await;
                    continue;
                };
                readers = held;
            }
            let mut changes = Vec::new();
            for ((task, _, _), members) in membership.tasks.iter().zip(&membership.members) {
                let missing = ConversationStats::default();
                let mut usage = TaskUsage::default();
                for (session, _) in members {
                    usage.count_session(
                        session
                            .delegation
                            .and_then(|id| readers.get(&id))
                            .map_or(&missing, |reader| &reader.stats),
                    );
                }
                if watched.host().work().details().task_usage.get(task) != Some(&usage) {
                    changes.push(DetailsChange::TaskUsage {
                        task: task.clone(),
                        usage: Some(usage),
                    });
                }
            }
            if !changes.is_empty() {
                watched.record(changes);
            }
        }
        watched.wait(Duration::from_secs(2), wanted).await;
    }
}

fn wanted(seen: &[crate::work::Seen]) -> HashSet<String> {
    seen.iter()
        .filter_map(|s| s.sight.task_usage.clone())
        .collect()
}

fn task_sessions<'a>(
    folder: &Path,
    leader: Option<SessionId>,
    records: &'a [delegation::Session],
) -> Vec<&'a delegation::Session> {
    let mut conversations = HashMap::new();
    let mut members: Vec<&delegation::Session> = Vec::new();
    for r in records.iter().filter(|r| {
        Some(r.id) == leader || r.cwd.starts_with(folder) || r.started_dir().starts_with(folder)
    }) {
        if let Some(id) = r.conversation.as_deref().filter(|id| !id.is_empty()) {
            let index = *conversations
                .entry((r.agent, r.home.as_deref(), id))
                .or_insert(members.len());
            if index < members.len() {
                // A resume can register a new session for an old conversation.
                if members[index].ended || !r.ended {
                    members[index] = r;
                }
                continue;
            }
        } else if r.terminal.is_none() {
            continue;
        }
        members.push(r);
    }
    members
}

/// A session as its record tells of it, enough to find its conversation once
/// it is no longer listed.
pub(crate) fn recorded(record: &delegation::Session) -> Session {
    Session {
        delegation: Some(record.id),
        agent: record.agent,
        profile: record.profile.clone(),
        home: record.home.clone(),
        name: record.name.clone(),
        cwd: record.cwd.clone(),
        started_in: record.started_in.clone(),
        session_id: record.conversation.clone().unwrap_or_default(),
        ..Session::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delegation::store::{NewSession, tests::prepared_at};
    use std::path::Path;
    use tsumugi_model::Agent;

    #[test]
    fn a_reader_takes_one_final_sample_and_refreshes_again_on_resume() {
        struct Counter(u64);
        impl ConversationReader for Counter {
            fn read(&mut self) -> tsumugi_agents::links::Links {
                unreachable!()
            }
            fn final_stats(&mut self) -> ConversationStats {
                self.0 += 10;
                self.refresh_stats()
            }
            fn refresh_stats(&mut self) -> ConversationStats {
                self.0 += 1;
                ConversationStats {
                    tokens: Some(tsumugi_model::Tokens {
                        input: self.0,
                        ..Default::default()
                    }),
                    ..Default::default()
                }
            }
        }
        let mut reader = Reader::new("one".into(), Box::new(Counter(0)));
        for (ended, expected) in [
            (false, 1),
            (true, 12),
            (true, 12),
            (false, 13),
            (false, 14),
            (true, 25),
            (true, 25),
        ] {
            reader.refresh(ended);
            assert_eq!(reader.stats.tokens.unwrap().input, expected);
        }
    }

    #[test]
    fn a_task_counts_its_leader_and_workers_in_its_folder_including_ended_ones() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = prepared_at(&dir.path().join("state.sqlite3"));
        let mut record = |cwd: &str, conversation: Option<&str>, terminal, ended: bool| {
            let (id, _) = store
                .register(NewSession {
                    cwd: cwd.into(),
                    agent: Agent::Claude,
                    parent: None,
                    profile: tsumugi_model::profile::ProfileId::builtin(Agent::Claude),
                    home: None,
                    name: cwd.into(),
                    launch: crate::settings::Settings::default(),
                    model: None,
                    permissions: Default::default(),
                    started_ms: 0,
                    name_given: false,
                    code: None,
                })
                .unwrap();
            if let Some(terminal) = terminal {
                store.attach(id, terminal, None).unwrap();
            }
            if let Some(conversation) = conversation {
                store.learn_conversation(id, conversation).unwrap();
            }
            if ended {
                store.end(id).unwrap();
            }
            id
        };
        let leader = record("/outside", Some("leader"), Some(1), false);
        record("/tasks/one", Some("folder"), Some(2), false);
        record(
            "/tasks/one/tree/nested",
            Some("ended-worker"),
            Some(3),
            true,
        );
        let resumed = record(
            "/tasks/one/tree/nested",
            Some("ended-worker"),
            Some(4),
            false,
        );
        record("/tasks/one/tree", None, Some(5), true);
        record("/tasks/one", None, None, true);
        record("/tasks/one-other", Some("other"), Some(6), true);
        let records = store.session_records().unwrap();
        assert!(std::sync::Arc::ptr_eq(
            &records,
            &store.session_records().unwrap()
        ));
        let sessions = task_sessions(Path::new("/tasks/one"), Some(leader), &records);
        let conversations: Vec<_> = sessions
            .iter()
            .map(|s| s.conversation.as_deref().unwrap_or_default())
            .collect();
        assert_eq!(conversations, ["leader", "folder", "ended-worker", ""]);
        assert_eq!(sessions[2].id, resumed);
        assert!(!sessions[2].ended);
        store.end(resumed).unwrap();
        let ended = store.session_records().unwrap();
        assert!(!std::sync::Arc::ptr_eq(&records, &ended));
        let sessions = task_sessions(Path::new("/tasks/one"), Some(leader), &ended);
        assert_eq!(sessions[2].id, resumed);
        assert!(sessions[2].ended);
    }
}
