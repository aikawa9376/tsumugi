use std::path::PathBuf;

use rusqlite::{OptionalExtension, params};
use tsumugi_model::github::PullKey;

use super::{Error, Result, Store};
use crate::pull_request_comments::Inbox;

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS pull_request_comments (
        repository TEXT NOT NULL,
        number INTEGER NOT NULL,
        inbox TEXT NOT NULL,
        PRIMARY KEY (repository, number)
    );
";

impl Store {
    pub(crate) fn pull_request_inbox(&self, pull: &PullKey) -> Result<Inbox> {
        let number = i64::try_from(pull.number).map_err(Error::storage)?;
        let encoded = self
            .connection
            .query_row(
                "SELECT inbox FROM pull_request_comments WHERE repository = ?1 AND number = ?2",
                params![pull.repository, number],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        encoded
            .map(|inbox| serde_json::from_str(&inbox).map_err(Error::storage))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    pub(crate) fn keep_pull_request_inbox(&mut self, pull: &PullKey, inbox: &Inbox) -> Result<()> {
        let number = i64::try_from(pull.number).map_err(Error::storage)?;
        let encoded = serde_json::to_string(inbox).map_err(Error::storage)?;
        self.connection.execute(
            "INSERT INTO pull_request_comments (repository, number, inbox) VALUES (?1, ?2, ?3)
             ON CONFLICT (repository, number) DO UPDATE SET inbox = excluded.inbox",
            params![pull.repository, number, encoded],
        )?;
        Ok(())
    }

    pub(crate) fn pull_request_checkouts(&self, pull: &PullKey) -> Result<Vec<(PathBuf, String)>> {
        let number = i64::try_from(pull.number).map_err(Error::storage)?;
        let mut query = self.connection.prepare_cached(
            "SELECT primary_path, branch FROM linked_pulls WHERE repository = ?1 COLLATE NOCASE AND number = ?2",
        )?;
        let paths = query.query_map(params![pull.repository, number], |row| {
            Ok((PathBuf::from(row.get::<_, String>(0)?), row.get(1)?))
        })?;
        Ok(paths.collect::<std::result::Result<_, _>>()?)
    }
}
