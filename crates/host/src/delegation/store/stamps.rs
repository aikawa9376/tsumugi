//! A small read that tells whether what a session's rollup is built from
//! changed since it was last read.

use std::hash::{Hash, Hasher};

use super::{Result, Store};

/// What the journals, the sessions and the tasks stood at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    /// The newest call any journal holds, which grows with each call made.
    pub journal: i64,
    /// The sessions and the tasks, as far as the rollup reads them.
    pub structure: u64,
}

impl Store {
    /// How the journals, the sessions and the tasks stand now. It reads the
    /// newest journal row and one short row for each session and task, and
    /// no journal.
    pub fn stamp(&self) -> Result<Stamp> {
        let journal = self
            .connection
            .prepare_cached("SELECT IFNULL(MAX(seq), 0) FROM timeline")?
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
        for n in 0..100 {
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
