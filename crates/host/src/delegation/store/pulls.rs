use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

use rusqlite::{Transaction, TransactionBehavior, params};
use tsumugi_model::github::{LinkedPull, PullKey};
use tsumugi_model::time::now_ms;

use super::{Error, Result, Store};

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS linked_pulls (
        issue TEXT NOT NULL REFERENCES local_issues(id) ON DELETE CASCADE,
        repository TEXT NOT NULL,
        number INTEGER NOT NULL,
        primary_path TEXT NOT NULL,
        branch TEXT NOT NULL,
        head_commit TEXT NOT NULL,
        title TEXT NOT NULL,
        url TEXT NOT NULL,
        stage TEXT NOT NULL,
        stale INTEGER NOT NULL,
        PRIMARY KEY (issue, repository, number)
    );
    CREATE INDEX IF NOT EXISTS linked_pulls_by_key ON linked_pulls (repository, number);
";

impl Store {
    pub(crate) fn keep_linked_pull(
        &self,
        issue: &str,
        primary: &Path,
        branch: &str,
        commit: &str,
        link: &LinkedPull,
    ) -> Result<()> {
        let number = i64::try_from(link.key.number).map_err(Error::storage)?;
        let stage = serde_json::to_string(&link.stage).map_err(Error::storage)?;
        let tx = Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO linked_pulls
             (issue, repository, number, primary_path, branch, head_commit, title, url, stage, stale)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (issue, repository, number) DO UPDATE SET
               primary_path = excluded.primary_path, branch = excluded.branch, head_commit = excluded.head_commit,
               title = excluded.title, url = excluded.url, stage = excluded.stage, stale = excluded.stale",
            params![issue, link.key.repository, number, primary.to_string_lossy(), branch, commit, link.title, link.url, stage, link.stale],
        )?;
        if !link.stale && link.stage.is_some() {
            super::catch_up::observe_pull(&tx, &link.key, Some(link), Instant::now(), now_ms())?;
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn linked_pulls(&self) -> Result<BTreeMap<String, Vec<LinkedPull>>> {
        let mut query = self.connection.prepare_cached(
            "SELECT issue, repository, number, title, url, stage, stale FROM linked_pulls
             ORDER BY issue, repository, number",
        )?;
        let mut issues = BTreeMap::<_, Vec<_>>::new();
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let stage: String = row.get(5)?;
            issues.entry(row.get(0)?).or_default().push(LinkedPull {
                key: PullKey {
                    repository: row.get(1)?,
                    number: u64::try_from(row.get::<_, i64>(2)?).map_err(Error::storage)?,
                },
                title: row.get(3)?,
                url: row.get(4)?,
                stage: serde_json::from_str(&stage).map_err(Error::storage)?,
                stale: row.get(6)?,
            });
        }
        Ok(issues)
    }

    pub(crate) fn handed_off_heads(
        &self,
        issue: &str,
        primary: &Path,
        branch: &str,
    ) -> Result<Vec<String>> {
        let mut query = self.connection.prepare_cached(
            "SELECT head_commit FROM linked_pulls WHERE issue = ?1 AND primary_path = ?2 AND branch = ?3",
        )?;
        Ok(query
            .query_map(params![issue, primary.to_string_lossy(), branch], |row| {
                row.get(0)
            })?
            .collect::<std::result::Result<_, _>>()?)
    }

    pub(crate) fn observe_linked_pull(
        &self,
        key: &PullKey,
        read: Option<&LinkedPull>,
        started: Instant,
        finished_ms: u64,
    ) -> Result<bool> {
        self.observe_linked_pulls([(key, read, started, finished_ms)])
    }

    pub(crate) fn observe_linked_pulls<'a>(
        &self,
        reads: impl IntoIterator<Item = (&'a PullKey, Option<&'a LinkedPull>, Instant, u64)>,
    ) -> Result<bool> {
        let tx = Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        let mut changed = false;
        for (key, read, started, finished_ms) in reads {
            changed |= super::catch_up::observe_pull(&tx, key, read, started, finished_ms)?;
        }
        tx.commit()?;
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::github::PullStage;

    #[test]
    fn a_database_at_the_previous_version_keeps_a_handoff_after_restart_and_stage_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite3");
        let store = Store::open(&path).unwrap();
        let id = tsumugi_model::SessionId::new().to_string();
        store.connection.execute(
            "INSERT INTO local_issues (id, dir, title, body, state) VALUES (?1, '/repo', 'title', 'body', 'open')",
            [&id],
        ).unwrap();
        store
            .connection
            .execute_batch("DROP TABLE linked_pulls; PRAGMA user_version = 37;")
            .unwrap();
        drop(store);

        let store = Store::open(&path).unwrap();
        assert!(store.linked_pulls().unwrap().is_empty());
        let mut link = LinkedPull {
            key: PullKey {
                repository: "org/repo".into(),
                number: 1,
            },
            title: "Handed off".into(),
            url: "https://github.com/org/repo/pull/1".into(),
            stage: Some(PullStage::Draft),
            stale: false,
        };
        for _ in 0..2 {
            store
                .keep_linked_pull(&id, Path::new("/repo"), "feature", "abc", &link)
                .unwrap();
        }
        assert_eq!(
            store.local_issues().unwrap()[0].state,
            tsumugi_model::LocalIssueState::Open
        );
        drop(store);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.linked_pulls().unwrap()[&id], [link.clone()]);
        assert_eq!(
            store
                .handed_off_heads(&id, Path::new("/repo"), "feature")
                .unwrap(),
            ["abc"]
        );
        store
            .observe_linked_pull(&link.key, None, Instant::now(), now_ms())
            .unwrap();
        link.stale = true;
        assert_eq!(store.linked_pulls().unwrap()[&id], [link.clone()]);
        link.stage = Some(PullStage::Merged);
        link.stale = false;
        store
            .observe_linked_pull(&link.key, Some(&link), Instant::now(), now_ms())
            .unwrap();
        assert_eq!(store.linked_pulls().unwrap()[&id], [link]);
        assert_eq!(
            store.local_issues().unwrap()[0].state,
            tsumugi_model::LocalIssueState::Open
        );
    }
}
