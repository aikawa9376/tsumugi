//! The starts the usage guard keeps waiting: an issue's, which stays queued,
//! and one a session asked for, kept whole until it can be made.

use rusqlite::{OptionalExtension, params};
use tsumugi_model::{LocalIssue, SessionId};
use tsumugi_protocol::HeldStart;

use super::{Error, Result, Session, Store};
use crate::usage_guard::Held;

/// A key is never given twice, so an answer names the question it answers.
pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS held_starts (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    issue TEXT UNIQUE REFERENCES local_issues(id) ON DELETE CASCADE,
    opener TEXT REFERENCES sessions(id) ON DELETE CASCADE,
    held TEXT NOT NULL,
    CHECK ((issue IS NULL) <> (opener IS NULL))
);";

/// One held start: an issue's, or one `opener` asked for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HeldRow {
    pub key: u64,
    pub issue: Option<String>,
    pub opener: Option<SessionId>,
    pub held: Held,
}

fn written(held: &Held) -> Result<String> {
    serde_json::to_string(held).map_err(Error::storage)
}

impl Store {
    /// Every held start, the oldest first. One another version wrote that
    /// cannot be read is left out.
    pub(crate) fn held_starts(&self) -> Result<Vec<HeldRow>> {
        let mut query = self
            .connection
            .prepare_cached("SELECT seq, issue, opener, held FROM held_starts ORDER BY seq")?;
        let rows = query
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut read = Vec::with_capacity(rows.len());
        for (key, issue, opener, held) in rows {
            match serde_json::from_str(&held) {
                Ok(held) => read.push(HeldRow {
                    key: u64::try_from(key).map_err(Error::storage)?,
                    issue,
                    opener: opener
                        .map(|id| id.parse().map_err(Error::storage))
                        .transpose()?,
                    held,
                }),
                Err(error) => tracing::warn!(%error, key, "cannot read a held start"),
            }
        }
        Ok(read)
    }

    /// Hold the queued issue `issue` as `held` says, in place of how it was
    /// held before.
    pub(crate) fn hold_issue(&mut self, issue: &str, held: &Held) -> Result<()> {
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM held_starts WHERE issue = ?1", [issue])?;
        // Cancelled or taken up meanwhile, it is not the queue's to hold.
        transaction.execute(
            "INSERT INTO held_starts (issue, held)
             SELECT id, ?2 FROM local_issues WHERE id = ?1 AND state = 'queued'",
            params![issue, written(held)?],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Hold the start `opener` asked for.
    pub(crate) fn hold_session(&mut self, opener: SessionId, held: &Held) -> Result<()> {
        self.connection.execute(
            "INSERT INTO held_starts (opener, held) VALUES (?1, ?2)",
            params![opener.to_string(), written(held)?],
        )?;
        Ok(())
    }

    /// The held start `key` as `held` says now, under a key of its own.
    pub(crate) fn replace_held_start(&mut self, key: u64, held: &Held) -> Result<()> {
        let key = i64::try_from(key).map_err(Error::storage)?;
        let transaction = self.connection.transaction()?;
        let whose: Option<(Option<String>, Option<String>)> = transaction
            .query_row(
                "DELETE FROM held_starts WHERE seq = ?1 RETURNING issue, opener",
                [key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((issue, opener)) = whose {
            transaction.execute(
                "INSERT INTO held_starts (issue, opener, held) VALUES (?1, ?2, ?3)",
                params![issue, opener, written(held)?],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Take the held start `key` out, to be made; whether it was still there.
    pub(crate) fn take_held_start(&mut self, key: u64) -> Result<bool> {
        let key = i64::try_from(key).map_err(Error::storage)?;
        Ok(self
            .connection
            .execute("DELETE FROM held_starts WHERE seq = ?1", [key])?
            == 1)
    }

    /// Forget the held starts of issues the queue no longer waits to start.
    pub(crate) fn forget_idle_held_issues(&mut self) -> Result<()> {
        self.connection.execute(
            "DELETE FROM held_starts WHERE issue IN
                 (SELECT id FROM local_issues WHERE state <> 'queued')",
            [],
        )?;
        Ok(())
    }

    /// The session that stands for `opener` now, brought back meanwhile or
    /// not; none once it ended for good.
    pub(crate) fn standing_opener(&self, opener: SessionId) -> Result<Option<Session>> {
        let Some(asked) = self.session(opener)? else {
            return Ok(None);
        };
        let stands = self.by_code(&asked.code)?.unwrap_or(asked);
        Ok(Some(stands).filter(|session| !session.ended || session.rest.is_some()))
    }

    /// The held starts as clients are told of them.
    pub(crate) fn shown_held_starts(&self) -> Result<Vec<HeldStart>> {
        self.held_starts()?
            .into_iter()
            .map(|row| {
                let opener = match row.opener {
                    Some(opener) => self
                        .standing_opener(opener)?
                        .and_then(|session| session.terminal)
                        .map(tsumugi_model::daemon::hex),
                    None => None,
                };
                Ok(crate::usage_guard::shown(
                    row.key, row.issue, opener, &row.held,
                ))
            })
            .filter_map(Result::transpose)
            .collect()
    }

    /// The issues the queue would start now.
    pub(crate) fn due_local_issues(&self) -> Result<Vec<LocalIssue>> {
        let ids = super::issues::due(&self.connection)?;
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(self
            .local_issue_records()?
            .iter()
            .filter(|issue| ids.contains(&issue.id))
            .cloned()
            .collect())
    }
}
