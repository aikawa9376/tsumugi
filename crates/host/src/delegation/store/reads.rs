use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{Error, Result, SessionId, Store};

#[derive(PartialEq, Eq)]
pub(super) struct Generation {
    external: i64,
    local: u64,
}

pub(super) type ReadCache<T, Scope = ()> = RefCell<Option<((Generation, Scope), T)>>;

#[derive(Default)]
pub(crate) struct RunningSessionDirs {
    by_hash: HashMap<u64, Vec<(PathBuf, SessionId)>>,
}

impl RunningSessionDirs {
    pub(super) fn read(connection: &rusqlite::Connection) -> Result<Arc<Self>> {
        // cwd is the starting directory. A later move is in moves.dir.
        let mut statement = connection.prepare_cached(
            "SELECT id, cwd FROM sessions WHERE ended = 0 AND started_as IS NULL ORDER BY rowid",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut dirs = RunningSessionDirs::default();
        for row in rows {
            let (id, path) = row?;
            let dir = PathBuf::from(path);
            let hash = dirs.by_hash.hasher().hash_one(&dir);
            dirs.by_hash
                .entry(hash)
                .or_default()
                .push((dir, id.parse().map_err(Error::storage)?));
        }
        Ok(Arc::new(dirs))
    }

    /// The first registered session still running from this directory.
    pub(crate) fn first_at(&self, directory: &Path) -> Option<SessionId> {
        // Path hashes follow component equality (repeated separators, dots,
        // and platform prefixes). Full equality only checks hash matches.
        let hash = self.by_hash.hasher().hash_one(directory);
        self.by_hash
            .get(&hash)?
            .iter()
            .find(|(started_in, _)| started_in == directory)
            .map(|(_, id)| *id)
    }
}

impl Store {
    pub(crate) fn running_session_dirs(&self) -> Result<Arc<RunningSessionDirs>> {
        self.read_cached(&self.running_dirs_cache, (), || {
            RunningSessionDirs::read(&self.connection)
        })
    }

    pub(super) fn read_cached<T: Clone, Scope: Eq>(
        &self,
        cache: &ReadCache<T, Scope>,
        scope: Scope,
        read: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        // A transaction can see its own writes or an older snapshot. Neither
        // may replace what we keep for reads outside the transaction.
        if !self.connection.is_autocommit() {
            return read();
        }
        // data_version detects commits by other connections and is only
        // comparable on this connection. total_changes includes writes by
        // this connection, including rolled-back writes (a harmless miss).
        let external = self
            .connection
            .prepare_cached("PRAGMA data_version")?
            .query_row([], |row| row.get(0))?;
        let generation = Generation {
            external,
            local: self.connection.total_changes(),
        };
        let key = (generation, scope);
        if let Some((kept, value)) = cache.borrow().as_ref()
            && *kept == key
        {
            return Ok(value.clone());
        }
        // If another connection commits during the read, the next read
        // will miss. Taking the generation afterwards could cache old rows
        // under the new generation.
        let value = read()?;
        cache.replace(Some((key, value.clone())));
        Ok(value)
    }
}
