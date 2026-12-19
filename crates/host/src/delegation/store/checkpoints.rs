//! The line and the status each worktree shows, beside the sessions that
//! set them.

use std::path::{Path, PathBuf};

use rusqlite::params;
use tsumugi_model::{Checkpoint, Set, WorktreeStatus};

use super::{Result, Store};

impl Store {
    /// Change the checkpoint of `worktree` at `now_ms`: what is `Keep` stays,
    /// what is `Clear` is left empty. A checkpoint that comes to say nothing
    /// is not kept. What it now says is returned.
    pub fn set_checkpoint(
        &mut self,
        worktree: &Path,
        comment: Set<String>,
        status: Set<WorktreeStatus>,
        now_ms: u64,
    ) -> Result<Checkpoint> {
        let transaction = self.connection.transaction()?;
        let key = worktree.to_string_lossy().into_owned();
        let before = transaction
            .query_row(
                "SELECT comment, status, noted FROM checkpoints WHERE worktree = ?1",
                [&key],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .ok();
        let (old_comment, old_status, noted) = before.unwrap_or_default();
        let comment = match comment {
            Set::Keep => old_comment,
            Set::Clear => String::new(),
            Set::To(text) => text,
        };
        let status = match status {
            Set::Keep => old_status.as_deref().and_then(WorktreeStatus::parse),
            Set::Clear => None,
            Set::To(status) => Some(status),
        };
        let now = Checkpoint {
            worktree: PathBuf::from(&key),
            comment,
            status,
            noted,
            updated_ms: now_ms,
        };
        if now.is_empty() {
            transaction.execute("DELETE FROM checkpoints WHERE worktree = ?1", [&key])?;
        } else {
            transaction.execute(
                "INSERT INTO checkpoints (worktree, comment, status, noted, updated_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(worktree) DO UPDATE SET comment = excluded.comment,
                     status = excluded.status, updated_ms = excluded.updated_ms",
                params![
                    key,
                    now.comment,
                    now.status.map(WorktreeStatus::word),
                    now.noted,
                    now_ms as i64
                ],
            )?;
        }
        transaction.commit()?;
        Ok(now)
    }

    /// Keep `note`, the latest an agent working in `worktree` wrote on its
    /// timeline, to show while the worktree has no comment. A note that is
    /// empty leaves what is kept, and the time the checkpoint was set is
    /// not changed: a note is not something anyone set.
    pub fn note_checkpoint(&mut self, worktree: &Path, note: &str) -> Result<()> {
        if note.is_empty() {
            return Ok(());
        }
        self.connection.execute(
            "INSERT INTO checkpoints (worktree, comment, status, noted, updated_ms)
             VALUES (?1, '', NULL, ?2, 0)
             ON CONFLICT(worktree) DO UPDATE SET noted = excluded.noted",
            params![worktree.to_string_lossy(), note],
        )?;
        Ok(())
    }

    /// Forget what is kept for worktrees that are no longer on disk, and
    /// how many were. A path is only judged missing when it is absolute, its
    /// parent folder is there and it is not: an unmounted drive or an
    /// unreadable folder keeps what it holds.
    pub fn prune_missing_checkpoints(&mut self) -> Result<usize> {
        let transaction = self.connection.transaction()?;
        let kept: Vec<String> = transaction
            .prepare("SELECT worktree FROM checkpoints")?
            .query_map([], |row| row.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        let mut forgotten = 0;
        for worktree in kept.iter().filter(|w| is_missing(Path::new(w))) {
            forgotten +=
                transaction.execute("DELETE FROM checkpoints WHERE worktree = ?1", [worktree])?;
        }
        transaction.commit()?;
        Ok(forgotten)
    }

    /// Every checkpoint that says something, the latest set last.
    pub fn checkpoints(&self) -> Result<Vec<Checkpoint>> {
        let mut query = self.connection.prepare(
            "SELECT worktree, comment, status, updated_ms, noted FROM checkpoints
             ORDER BY updated_ms, worktree",
        )?;
        let rows = query.query_map([], |row| {
            Ok(Checkpoint {
                worktree: PathBuf::from(row.get::<_, String>(0)?),
                comment: row.get(1)?,
                status: row
                    .get::<_, Option<String>>(2)?
                    .as_deref()
                    .and_then(WorktreeStatus::parse),
                noted: row.get(4)?,
                updated_ms: row.get::<_, i64>(3)? as u64,
            })
        })?;
        rows.collect::<std::result::Result<_, _>>()
            .map_err(Into::into)
    }
}

fn is_missing(worktree: &Path) -> bool {
    worktree.is_absolute()
        && worktree
            .parent()
            .is_some_and(|parent| matches!(parent.try_exists(), Ok(true)))
        && matches!(worktree.try_exists(), Ok(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The schema versions a database is at before the step that makes the
    /// checkpoints table, and the one that gives it the timeline's notes.
    const TABLE_STEP: i64 = 17;
    const NOTES_STEP: i64 = 18;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("state.sqlite3")).unwrap();
        (dir, store)
    }

    fn said(store: &Store) -> Vec<(String, String, Option<WorktreeStatus>)> {
        store
            .checkpoints()
            .unwrap()
            .into_iter()
            .map(|c| (c.worktree.display().to_string(), c.comment, c.status))
            .collect()
    }

    #[test]
    fn the_comment_and_the_status_are_set_apart_and_what_is_not_named_is_kept() {
        let (_dir, mut store) = store();
        let w = Path::new("/w");
        store
            .set_checkpoint(
                w,
                Set::To("tests are red".into()),
                Set::To(WorktreeStatus::InProgress),
                1,
            )
            .unwrap();
        store
            .set_checkpoint(w, Set::Keep, Set::To(WorktreeStatus::InReview), 2)
            .unwrap();
        assert_eq!(
            said(&store),
            [(
                "/w".into(),
                "tests are red".into(),
                Some(WorktreeStatus::InReview)
            )]
        );
        let now = store
            .set_checkpoint(w, Set::To("green".into()), Set::Keep, 3)
            .unwrap();
        assert_eq!(
            (now.comment.as_str(), now.status, now.updated_ms),
            ("green", Some(WorktreeStatus::InReview), 3)
        );
    }

    #[test]
    fn a_checkpoint_cleared_of_both_parts_is_no_longer_kept() {
        let (_dir, mut store) = store();
        let w = Path::new("/w");
        store
            .set_checkpoint(w, Set::To("x".into()), Set::To(WorktreeStatus::Todo), 1)
            .unwrap();
        store.set_checkpoint(w, Set::Clear, Set::Keep, 2).unwrap();
        assert_eq!(said(&store).len(), 1);
        store.set_checkpoint(w, Set::Keep, Set::Clear, 3).unwrap();
        assert!(said(&store).is_empty());
        let none = store.set_checkpoint(w, Set::Keep, Set::Keep, 4).unwrap();
        assert!(none.is_empty());
        assert!(said(&store).is_empty());
    }

    #[test]
    fn each_worktree_keeps_its_own_and_the_latest_set_is_listed_last() {
        let (_dir, mut store) = store();
        store
            .set_checkpoint(Path::new("/b"), Set::To("b".into()), Set::Keep, 5)
            .unwrap();
        store
            .set_checkpoint(Path::new("/a"), Set::To("a".into()), Set::Keep, 9)
            .unwrap();
        let worktrees: Vec<_> = said(&store).into_iter().map(|c| c.0).collect();
        assert_eq!(worktrees, ["/b", "/a"]);
    }

    #[test]
    fn a_timeline_note_is_kept_beside_what_was_set_and_survives_clearing_it() {
        let (_dir, mut store) = store();
        let w = Path::new("/w");
        store.note_checkpoint(w, "read the diff").unwrap();
        let [only] = &store.checkpoints().unwrap()[..] else {
            panic!("one checkpoint")
        };
        assert_eq!(
            (only.noted.as_str(), only.comment.as_str()),
            ("read the diff", "")
        );
        store
            .set_checkpoint(w, Set::To("mine".into()), Set::To(WorktreeStatus::Todo), 5)
            .unwrap();
        store.note_checkpoint(w, "wrote the test").unwrap();
        store.note_checkpoint(w, "").unwrap();
        let now = store.set_checkpoint(w, Set::Clear, Set::Clear, 6).unwrap();
        assert_eq!(now.noted, "wrote the test");
        assert!(!now.is_empty());
        assert_eq!(store.checkpoints().unwrap().len(), 1);
    }

    #[test]
    fn a_database_from_before_timeline_notes_keeps_what_worktrees_said() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        drop(Store::open(&path).unwrap());
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(&format!(
                "DROP TABLE checkpoints;
                 CREATE TABLE checkpoints (worktree TEXT PRIMARY KEY, comment TEXT NOT NULL, status TEXT, updated_ms INTEGER NOT NULL);
                 INSERT INTO checkpoints VALUES ('/w', 'tests are red', 'in_review', 4);
                 PRAGMA user_version = {};",
                NOTES_STEP
            ))
            .unwrap();
        drop(connection);
        let store = Store::open(&path).unwrap();
        assert_eq!(
            said(&store),
            [(
                "/w".into(),
                "tests are red".into(),
                Some(WorktreeStatus::InReview)
            )]
        );
        assert_eq!(store.checkpoints().unwrap()[0].noted, "");
    }

    #[test]
    fn a_database_from_before_checkpoints_gains_the_table() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        drop(Store::open(&path).unwrap());
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(&format!(
                "DROP TABLE checkpoints; PRAGMA user_version = {};",
                TABLE_STEP
            ))
            .unwrap();
        drop(connection);
        let mut store = Store::open(&path).unwrap();
        store
            .set_checkpoint(Path::new("/w"), Set::To("x".into()), Set::Keep, 1)
            .unwrap();
        assert_eq!(said(&store).len(), 1);
    }

    #[test]
    fn what_is_kept_for_a_deleted_worktree_is_forgotten_and_a_worktree_on_disk_keeps_it() {
        let (dir, mut store) = store();
        let present = dir.path().join("present");
        let gone = dir.path().join("gone");
        std::fs::create_dir(&present).unwrap();
        for worktree in [&present, &gone] {
            store
                .set_checkpoint(worktree, Set::To("x".into()), Set::Keep, 1)
                .unwrap();
        }
        assert_eq!(store.prune_missing_checkpoints().unwrap(), 1);
        let kept: Vec<_> = said(&store).into_iter().map(|c| c.0).collect();
        assert_eq!(kept, [present.display().to_string()]);
        assert_eq!(store.prune_missing_checkpoints().unwrap(), 0);
    }

    #[test]
    fn nothing_is_forgotten_for_an_empty_or_relative_path_or_a_missing_parent_folder() {
        let (dir, mut store) = store();
        let orphaned = dir.path().join("unmounted").join("w");
        for worktree in [Path::new(""), Path::new("relative/w"), orphaned.as_path()] {
            store
                .set_checkpoint(worktree, Set::To("x".into()), Set::Keep, 1)
                .unwrap();
        }
        assert_eq!(store.prune_missing_checkpoints().unwrap(), 0);
        assert_eq!(said(&store).len(), 3);
    }
}
