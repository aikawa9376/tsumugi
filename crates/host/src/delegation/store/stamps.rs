//! A small read that tells whether what a session's rollup is built from
//! changed since it was last read.

use std::hash::{Hash, Hasher};

use super::{Result, Store};

const NEWEST_JOURNAL: &str = "SELECT IFNULL(MAX(seq), 0) FROM timeline";

/// What the journals, the sessions and the tasks stood at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    /// The newest call any journal holds, which grows with each call made.
    pub journal: i64,
    /// The sessions and the tasks, as far as the rollup reads them.
    pub structure: u64,
}

impl Store {
    /// How the journals, the sessions and the tasks stand now.
    pub fn stamp(&self) -> Result<Stamp> {
        self.read_cached(&self.stamp_cache, (), || self.read_stamp())
    }

    fn read_stamp(&self) -> Result<Stamp> {
        let journal = self
            .connection
            .prepare_cached(NEWEST_JOURNAL)?
            .query_row([], |row| row.get(0))?;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let mut sessions = self.connection.prepare_cached(
            "SELECT id, ended, parent, brought_back_by, name FROM sessions ORDER BY rowid",
        )?;
        let mut rows = sessions.query([])?;
        while let Some(row) = rows.next()? {
            row.get::<_, String>(0)?.hash(&mut hasher);
            row.get::<_, bool>(1)?.hash(&mut hasher);
            row.get::<_, Option<String>>(2)?.hash(&mut hasher);
            row.get::<_, Option<String>>(3)?.hash(&mut hasher);
            row.get::<_, String>(4)?.hash(&mut hasher);
        }
        let mut issues = self.connection.prepare_cached(
            "SELECT i.id, i.state, i.session, i.hidden, i.title, r.session, r.bot
             FROM local_issues i LEFT JOIN task_requesters r ON r.issue = i.id ORDER BY i.seq",
        )?;
        let mut rows = issues.query([])?;
        while let Some(row) = rows.next()? {
            row.get::<_, String>(0)?.hash(&mut hasher);
            row.get::<_, String>(1)?.hash(&mut hasher);
            row.get::<_, Option<String>>(2)?.hash(&mut hasher);
            row.get::<_, bool>(3)?.hash(&mut hasher);
            row.get::<_, String>(4)?.hash(&mut hasher);
            row.get::<_, Option<String>>(5)?.hash(&mut hasher);
            row.get::<_, Option<String>>(6)?.hash(&mut hasher);
        }
        Ok(Stamp {
            journal,
            structure: hasher.finish(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "measures delegation store costs in an isolated database"]
    async fn measure_store_costs() {
        use crate::delegation::app::with_store;
        use std::hint::black_box;
        use std::time::Instant;
        use tsumugi_model::{NewLocalIssue, Priority, SessionId};

        const SAMPLES: u32 = 2_000;
        let (dir, mut store) = open();
        let path = dir.path().join("state.sqlite3");
        for n in 0..200 {
            store
                .register(super::super::tests::new(None, &format!("session {n}")))
                .unwrap();
            store
                .add_local_issue(NewLocalIssue {
                    id: SessionId::new().to_string(),
                    dir: "/repo".into(),
                    title: format!("task {n}"),
                    body: "do it".into(),
                    project: None,
                    priority: Priority::default(),
                    after: Vec::new(),
                    bot: None,
                })
                .unwrap();
        }
        let start = Instant::now();
        for _ in 0..SAMPLES {
            drop(black_box(Store::open(&path).unwrap()));
        }
        eprintln!("Store::open + drop: {:?}", start.elapsed() / SAMPLES);

        black_box(store.stamp().unwrap());
        let start = Instant::now();
        for _ in 0..SAMPLES {
            black_box(store.stamp().unwrap());
        }
        eprintln!("stamp: {:?}", start.elapsed() / SAMPLES);

        let start = Instant::now();
        for _ in 0..SAMPLES {
            black_box(store.sessions().unwrap());
        }
        eprintln!("sessions: {:?}", start.elapsed() / SAMPLES);

        let start = Instant::now();
        for _ in 0..SAMPLES {
            black_box(store.local_issues().unwrap());
        }
        eprintln!("local_issues: {:?}", start.elapsed() / SAMPLES);

        let start = Instant::now();
        for _ in 0..SAMPLES {
            black_box(store.session_records().unwrap());
        }
        eprintln!("session_records (shared): {:?}", start.elapsed() / SAMPLES);

        let start = Instant::now();
        for _ in 0..SAMPLES {
            black_box(store.local_issue_records().unwrap());
        }
        eprintln!(
            "local_issue_records (shared): {:?}",
            start.elapsed() / SAMPLES
        );

        with_store(dir.path(), |_| Ok(())).await.unwrap();
        let start = Instant::now();
        for _ in 0..SAMPLES {
            with_store(dir.path(), |_| Ok(())).await.unwrap();
        }
        eprintln!("with_store (no-op): {:?}", start.elapsed() / SAMPLES);

        let start = Instant::now();
        for _ in 0..SAMPLES {
            black_box(crate::delegation::app::stamp_at(dir.path()).await.unwrap());
        }
        eprintln!("with_store (stamp): {:?}", start.elapsed() / SAMPLES);
    }

    fn open() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("state.sqlite3")).unwrap();
        (dir, store)
    }

    #[test]
    fn cached_reads_follow_commits_on_both_connections() {
        use rusqlite::StatementStatus;
        use std::sync::Arc;
        use tsumugi_model::{NewLocalIssue, SessionId};

        let (dir, mut store) = open();
        let (id, _) = store
            .register(super::super::tests::new(None, "root"))
            .unwrap();
        let issue = SessionId::new().to_string();
        store
            .add_local_issue(NewLocalIssue {
                id: issue.clone(),
                dir: "/repo".into(),
                title: "task".into(),
                body: "do it".into(),
                project: None,
                priority: Default::default(),
                after: Vec::new(),
                bot: None,
            })
            .unwrap();

        let sessions = store.session_records().unwrap();
        let issues = store.local_issue_records().unwrap();
        let stamp = store.stamp().unwrap();
        assert!(Arc::ptr_eq(&sessions, &store.session_records().unwrap()));
        assert!(Arc::ptr_eq(&issues, &store.local_issue_records().unwrap()));
        assert_eq!(stamp, store.stamp().unwrap());
        assert_eq!(
            store
                .connection
                .prepare_cached(NEWEST_JOURNAL)
                .unwrap()
                .get_status(StatementStatus::Run),
            1
        );

        store.end(id).unwrap();
        assert!(store.session_records().unwrap()[0].ended);
        assert_ne!(stamp.structure, store.stamp().unwrap().structure);
        store.close_local_issue(&issue).unwrap();
        assert_eq!(
            store.local_issue_records().unwrap()[0].state,
            tsumugi_model::LocalIssueState::Closed
        );

        let stamp = store.stamp().unwrap();
        let mut writer = rusqlite::Connection::open(dir.path().join("state.sqlite3")).unwrap();
        let tx = writer.transaction().unwrap();
        tx.execute("UPDATE sessions SET name = 'other'", [])
            .unwrap();
        tx.execute("UPDATE local_issues SET title = 'renamed'", [])
            .unwrap();
        assert_eq!(store.session_records().unwrap()[0].name, "root");
        assert_eq!(store.local_issue_records().unwrap()[0].title, "task");
        assert_eq!(stamp, store.stamp().unwrap());
        tx.commit().unwrap();
        assert_eq!(store.session_records().unwrap()[0].name, "other");
        assert_eq!(store.local_issue_records().unwrap()[0].title, "renamed");
        assert_ne!(stamp.structure, store.stamp().unwrap().structure);
    }

    #[test]
    fn a_read_inside_a_transaction_cannot_poison_the_cache() {
        let (_dir, mut store) = open();
        store
            .register(super::super::tests::new(None, "root"))
            .unwrap();
        let stamp = store.stamp().unwrap();
        store.session_records().unwrap();
        store
            .connection
            .execute_batch("BEGIN; UPDATE sessions SET name = 'pending';")
            .unwrap();
        assert_eq!(store.session_records().unwrap()[0].name, "pending");
        assert_ne!(stamp, store.stamp().unwrap());
        store.connection.execute_batch("ROLLBACK").unwrap();
        assert_eq!(store.session_records().unwrap()[0].name, "root");
        assert_eq!(stamp, store.stamp().unwrap());
    }

    #[test]
    fn a_running_session_matches_its_starting_directory_by_path_components() {
        use std::path::Path;

        let (_dir, mut store) = open();
        let mut new = super::super::tests::new(None, "chat");
        new.cwd = "/bots//review/./home/".into();
        let (first, _) = store.register(new.clone()).unwrap();
        let (second, _) = store.register(new).unwrap();
        store
            .connection
            .execute(
                "INSERT INTO moves (session, dir) VALUES (?1, '/elsewhere')",
                [first.to_string()],
            )
            .unwrap();

        let running = store.running_session_dirs().unwrap();
        let home = Path::new("/bots/review/home");
        assert_eq!(running.first_at(home), Some(first));
        assert_eq!(running.first_at(Path::new("/elsewhere")), None);
        assert_eq!(
            running.first_at(Path::new("/bots/review/../review/home")),
            None
        );
        assert_eq!(running.first_at(Path::new("/bots/review/home/child")), None);
        store.end(first).unwrap();
        assert_eq!(
            store.running_session_dirs().unwrap().first_at(home),
            Some(second)
        );
    }

    #[test]
    fn the_stamp_holds_while_nothing_changes_and_moves_with_a_session_a_task_or_a_call() {
        let (_dir, mut store) = open();
        let first = store.stamp().unwrap();
        assert_eq!(first, store.stamp().unwrap());
        let (opener, _) = store
            .register(super::super::tests::new(None, "root"))
            .unwrap();
        let sessions = store.stamp().unwrap();
        assert_ne!(sessions.structure, first.structure);
        let (worker, _) = store
            .register(super::super::tests::new(Some(opener), "worker"))
            .unwrap();
        let code = store.known(worker).unwrap().code;
        let after_worker = store.stamp().unwrap();
        assert_ne!(after_worker.structure, sessions.structure);
        store.end(worker).unwrap();
        let ended = store.stamp().unwrap();
        assert_ne!(ended.structure, after_worker.structure);
        store
            .record_timeline(
                &code,
                &tsumugi_model::timeline::Entry {
                    at_ms: 1,
                    ops: Vec::new(),
                },
            )
            .unwrap();
        let called = store.stamp().unwrap();
        assert!(called.journal > ended.journal);
        assert_eq!(called.structure, ended.structure);
    }

    #[test]
    fn a_rollup_built_from_the_store_follows_the_requesters_and_the_openers() {
        use std::collections::HashMap;
        use tsumugi_model::timeline::rollup::Kind;
        use tsumugi_model::{NewLocalIssue, Priority, SessionId};

        let (_dir, mut store) = open();
        let (root, _) = store
            .register(super::super::tests::new(None, "chat"))
            .unwrap();
        let (leader, _) = store
            .register(super::super::tests::new(Some(root), "leader"))
            .unwrap();
        let (worker, _) = store
            .register(super::super::tests::new(Some(leader), "worker"))
            .unwrap();
        let ids = [SessionId::new().to_string(), SessionId::new().to_string()];
        for (id, title) in ids.iter().zip(["led task", "queued task"]) {
            store
                .add_local_issue(NewLocalIssue {
                    id: id.clone(),
                    dir: "/repo".into(),
                    title: title.into(),
                    body: "do it".into(),
                    project: None,
                    priority: Priority::default(),
                    after: Vec::new(),
                    bot: None,
                })
                .unwrap();
            Store::keep_requester(
                &store.connection,
                id,
                &super::super::Asker {
                    session: root,
                    bot: None,
                },
            )
            .unwrap();
        }
        store
            .connection
            .execute(
                "UPDATE local_issues SET session = ?1, state = 'running' WHERE id = ?2",
                [leader.to_string(), ids[0].clone()],
            )
            .unwrap();
        store.end(worker).unwrap();
        let sessions = store.sessions().unwrap();
        let issues = store.local_issues().unwrap();
        let live = HashMap::new();
        let facts = crate::rollup::Facts {
            sessions: &sessions,
            issues: &issues,
            live: &live,
        };
        let rollup =
            crate::rollup::build(root, &facts, &mut |code| store.timeline_of(code).unwrap())
                .unwrap();
        let kinds: Vec<_> = rollup
            .nodes
            .iter()
            .map(|n| (n.kind, n.title.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [(Kind::Task, "led task"), (Kind::Task, "queued task")]
        );
        // The worker ended, so it has left the rollup.
        assert!(rollup.nodes[0].children.is_empty());
        assert_eq!(rollup.nodes[1].record, None);
    }
}
