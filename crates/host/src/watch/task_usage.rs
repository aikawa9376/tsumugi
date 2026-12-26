//! Consumption recorded by the sessions that worked on a shown task.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use tsumugi_agents::ConversationReader;
use tsumugi_model::{Session, SessionId, TaskUsage};
use tsumugi_protocol::DetailsChange;

use super::Watched;
use crate::delegation::{self, app};

type Readers = HashMap<SessionId, (String, Box<dyn ConversationReader>)>;

pub(super) async fn watch(mut watched: Watched) {
    let mut readers = Readers::new();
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
                } else {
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
        } else if let Ok(records) = app::sessions(&app::root()).await {
            let tasks: Vec<_> = tasks
                .into_iter()
                .map(|(id, dir, leader)| (id, task_sessions(&dir, leader, &records)))
                .collect();
            let mut needed = HashSet::new();
            for session in tasks.iter().flat_map(|(_, members)| members) {
                let record = session.delegation.expect("a task session is recorded");
                if session.session_id.is_empty() || !needed.insert(record) {
                    continue;
                }
                if readers
                    .get(&record)
                    .is_some_and(|(id, _)| id == &session.session_id)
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
                    readers.insert(record, (session.session_id.clone(), reader));
                }
            }
            readers.retain(|record, _| needed.contains(record));
            if let Ok((held, changes)) = crate::environment::spawn_blocking(move || {
                let mut readers = readers;
                let stats: HashMap<_, _> = readers
                    .iter_mut()
                    .map(|(id, (_, reader))| (*id, reader.refresh_stats()))
                    .collect();
                let changes = tasks
                    .into_iter()
                    .map(|(task, members)| {
                        let missing = Default::default();
                        let mut usage = TaskUsage::default();
                        for session in members {
                            usage.count_session(
                                session
                                    .delegation
                                    .and_then(|id| stats.get(&id))
                                    .unwrap_or(&missing),
                            );
                        }
                        DetailsChange::TaskUsage {
                            task,
                            usage: Some(usage),
                        }
                    })
                    .collect::<Vec<_>>();
                (readers, changes)
            })
            .await
            {
                readers = held;
                watched.record(changes);
            } else {
                readers = Readers::new();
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

fn task_sessions(
    folder: &Path,
    leader: Option<SessionId>,
    records: &[delegation::Session],
) -> Vec<Session> {
    let mut conversations = HashSet::new();
    records
        .iter()
        .filter(|r| {
            Some(r.id) == leader || r.cwd.starts_with(folder) || r.started_dir().starts_with(folder)
        })
        .filter(|r| {
            r.terminal.is_some() || r.conversation.as_ref().is_some_and(|id| !id.is_empty())
        })
        .filter(|r| {
            r.conversation
                .as_deref()
                .filter(|id| !id.is_empty())
                .is_none_or(|id| conversations.insert((r.agent, r.home.as_deref(), id)))
        })
        .map(recorded)
        .collect()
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
    use crate::delegation::store::{NewSession, Store};
    use std::path::Path;
    use tsumugi_model::Agent;

    #[test]
    fn a_reader_takes_one_final_sample_and_refreshes_again_on_resume() {
        struct Counter(u64);
        impl ConversationReader for Counter {
            fn read(&mut self) -> tsumugi_agents::links::Links {
                unreachable!()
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
            (true, 2),
            (true, 2),
            (false, 3),
            (false, 4),
            (true, 5),
            (true, 5),
        ] {
            reader.refresh(ended);
            assert_eq!(reader.stats.tokens.unwrap().input, expected);
        }
    }

    #[test]
    fn a_task_counts_its_leader_and_workers_in_its_folder_including_ended_ones() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("state.sqlite3")).unwrap();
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
