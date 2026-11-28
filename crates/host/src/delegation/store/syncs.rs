//! The main checkouts synced with a task's worktrees, each with where it
//! stood before, to go back to.

use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, params};
use tsumugi_model::project::{Sync, SyncBefore};

use super::{Result, Store};

impl Store {
    /// Every main checkout synced, in the order it was first synced.
    pub fn syncs(&self) -> Result<Vec<Sync>> {
        let mut query = self.connection.prepare(
            "SELECT repository, issue, alias, worktree, branch, head, tree, error FROM syncs ORDER BY seq",
        )?;
        let rows = query.query_map([], read)?;
        rows.collect::<std::result::Result<_, _>>()
            .map_err(Into::into)
    }

    /// The sync of the main checkout at `repository`, if it is synced.
    pub fn sync_of(&self, repository: &Path) -> Result<Option<Sync>> {
        self.connection
            .query_row(
                "SELECT repository, issue, alias, worktree, branch, head, tree, error FROM syncs
                 WHERE repository = ?1",
                [repository.to_string_lossy()],
                read,
            )
            .optional()
            .map_err(Into::into)
    }

    /// Keep `sync` as the one of its main checkout, in place of any before.
    pub fn keep_sync(&mut self, sync: &Sync) -> Result<()> {
        self.connection.execute(
            "INSERT INTO syncs (repository, issue, alias, worktree, branch, head, tree, error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(repository) DO UPDATE SET issue = excluded.issue, alias = excluded.alias,
                 worktree = excluded.worktree, branch = excluded.branch, head = excluded.head,
                 tree = excluded.tree, error = excluded.error",
            params![
                sync.repository.to_string_lossy(),
                sync.task,
                sync.alias,
                sync.worktree.to_string_lossy(),
                sync.before.branch,
                sync.before.head,
                sync.tree,
                sync.error,
            ],
        )?;
        Ok(())
    }

    /// Keep the main checkout at `repository` synced no more.
    pub fn drop_sync(&mut self, repository: &Path) -> Result<()> {
        self.connection.execute(
            "DELETE FROM syncs WHERE repository = ?1",
            [repository.to_string_lossy()],
        )?;
        Ok(())
    }
}

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Sync> {
    Ok(Sync {
        repository: PathBuf::from(row.get::<_, String>(0)?),
        task: row.get(1)?,
        alias: row.get(2)?,
        worktree: PathBuf::from(row.get::<_, String>(3)?),
        before: SyncBefore {
            branch: row.get(4)?,
            head: row.get(5)?,
        },
        tree: row.get(6)?,
        error: row.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use tsumugi_model::project::{Sync, SyncBefore};

    fn sync(task: &str) -> Sync {
        Sync {
            repository: "/src/api".into(),
            task: task.into(),
            alias: "api".into(),
            worktree: format!("/tasks/{task}/api").into(),
            before: SyncBefore {
                branch: Some("main".into()),
                head: "abc".into(),
            },
            tree: Some("t1".into()),
            error: None,
        }
    }

    #[test]
    fn a_main_checkout_is_synced_with_one_task_at_a_time_and_keeps_where_it_stood() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite3");
        let mut store = Store::open(&path).unwrap();
        store.keep_sync(&sync("a")).unwrap();
        store.keep_sync(&sync("b")).unwrap();
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.syncs().unwrap(), [sync("b")]);
        assert_eq!(
            store
                .sync_of(Path::new("/src/api"))
                .unwrap()
                .unwrap()
                .before
                .branch
                .as_deref(),
            Some("main")
        );
        store.drop_sync(Path::new("/src/api")).unwrap();
        assert!(store.syncs().unwrap().is_empty());
        assert_eq!(store.sync_of(Path::new("/src/api")).unwrap(), None);
    }
}
