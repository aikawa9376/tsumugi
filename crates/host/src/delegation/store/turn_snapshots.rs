use super::*;

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS turn_snapshot_scopes (
    session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    git_dir TEXT NOT NULL,
    task TEXT,
    retired INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (session, git_dir)
);";

const ACTIVE: &str = "('starting', 'running', 'waiting')";

impl Store {
    /// Keep a pointer before writing any refs, so a restarted host can
    /// retire them even if the session moved out of that worktree.
    pub(crate) fn keep_turn_scope(
        &mut self,
        session: SessionId,
        git_dir: &Path,
        worktree: &Path,
    ) -> Result<bool> {
        if let Some(active) = self.turn_scope_active(session, git_dir)? {
            return Ok(active);
        }
        if self.known(session)?.ended {
            return Ok(false);
        }
        let issues = self.local_issues()?;
        let task = issues.iter().find(|issue| {
            issue.record == Some(session)
                || issue
                    .attempts
                    .iter()
                    .any(|attempt| attempt.record == Some(session))
                || (issue.project.is_some() && worktree.starts_with(&issue.dir))
        });
        if task.is_some_and(|task| !task.state.is_active()) {
            return Ok(false);
        }
        self.connection.execute(
            "INSERT OR IGNORE INTO turn_snapshot_scopes (session, git_dir, task) VALUES (?1, ?2, ?3)",
            params![session.to_string(), git_dir.to_string_lossy(), task.map(|task| &task.id)],
        )?;
        Ok(self.turn_scope_active(session, git_dir)?.unwrap_or(false))
    }

    pub(crate) fn turn_scope_active(
        &self,
        session: SessionId,
        git_dir: &Path,
    ) -> Result<Option<bool>> {
        Ok(self
            .connection
            .query_row(
                &format!(
                    "SELECT s.ended = 0 AND p.retired = 0
                        AND (p.task IS NULL OR COALESCE(t.state IN {ACTIVE}, 0))
                FROM turn_snapshot_scopes p JOIN sessions s ON s.id = p.session
                LEFT JOIN local_issues t ON t.id = p.task
                WHERE p.session = ?1 AND p.git_dir = ?2"
                ),
                params![session.to_string(), git_dir.to_string_lossy()],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub(crate) fn retired_turn_scopes(&self) -> Result<Vec<(SessionId, PathBuf)>> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT p.session, p.git_dir FROM turn_snapshot_scopes p
             JOIN sessions s ON s.id = p.session
             LEFT JOIN local_issues t ON t.id = p.task
             WHERE s.ended != 0
                OR (p.retired = 0 AND p.task IS NOT NULL AND COALESCE(t.state IN {ACTIVE}, 0) = 0)"
        ))?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.map(|row| {
            let (id, path) = row?;
            Ok((id.parse().map_err(Error::storage)?, PathBuf::from(path)))
        })
        .collect()
    }

    pub(crate) fn retired_turn_scope(&mut self, session: SessionId, git_dir: &Path) -> Result<()> {
        let session = session.to_string();
        let git_dir = git_dir.to_string_lossy();
        let tx = self.connection.transaction()?;
        let removed = tx.execute(
            "DELETE FROM turn_snapshot_scopes WHERE session = ?1 AND git_dir = ?2
             AND EXISTS (SELECT 1 FROM sessions WHERE id = ?1 AND ended != 0)",
            params![session, git_dir],
        )?;
        if removed == 0 {
            // An agent can still be here when its task ends. Leave the
            // scope retired until the agent goes, even if the task is deleted.
            tx.execute(
                "UPDATE turn_snapshot_scopes SET retired = 1 WHERE session = ?1 AND git_dir = ?2",
                params![session, git_dir],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}
