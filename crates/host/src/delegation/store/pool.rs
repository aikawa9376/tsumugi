use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use super::{DatabaseFile, Error, Result, SCHEMA_VERSION, Store, database_file, schema};

const IDLE_PER_DATABASE: usize = 2;
const IDLE_TOTAL: usize = 8;

// Bound the connections retained across all paths, including temporary databases.
static IDLE: LazyLock<Mutex<VecDeque<PooledStore>>> = LazyLock::new(Default::default);

struct PooledStore {
    path: PathBuf,
    store: Store,
    wal: Option<DatabaseFile>,
}

impl PooledStore {
    fn take(path: PathBuf) -> Result<Self> {
        let entry = {
            let mut idle = IDLE.lock().expect("the delegation pool's lock");
            let file = database_file(&path).ok();
            if let Some(stale) = idle
                .iter()
                .find(|entry| entry.path == path && file != Some(entry.store.file))
                && stale.wal.is_some()
                && stale.wal == wal_file(&path)
            {
                // SQLite skips its checkpoint on close after losing the database name.
                // An old WAL left at the same path would be read with the new file.
                let busy: bool = stale.store.connection.query_row(
                    "PRAGMA wal_checkpoint(TRUNCATE)",
                    [],
                    |row| row.get(0),
                )?;
                if busy {
                    return Err(Error::storage(
                        "the replaced database's write-ahead log is busy",
                    ));
                }
            }
            idle.retain(|entry| entry.path != path || file == Some(entry.store.file));
            idle.iter()
                .rposition(|entry| entry.path == path)
                .and_then(|at| idle.remove(at))
        };
        if let Some(entry) =
            entry.filter(|entry| matches!(schema(&entry.store.connection), Ok(SCHEMA_VERSION)))
        {
            return Ok(entry);
        }
        let store = Store::open(&path)?;
        let wal = wal_file(&path);
        Ok(Self { path, store, wal })
    }

    fn keep(self) {
        if !self.store.connection.is_autocommit() {
            return;
        }
        let mut idle = IDLE.lock().expect("the delegation pool's lock");
        if idle.iter().filter(|entry| entry.path == self.path).count() < IDLE_PER_DATABASE {
            if idle.len() == IDLE_TOTAL {
                idle.pop_front();
            }
            idle.push_back(self);
        }
    }
}

fn wal_file(path: &Path) -> Option<DatabaseFile> {
    let mut name = path.as_os_str().to_os_string();
    name.push("-wal");
    database_file(Path::new(&name)).ok()
}

impl Store {
    pub(in crate::delegation) fn with_pooled<T>(
        path: PathBuf,
        operation: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let mut entry = PooledStore::take(path)?;
        let result = operation(&mut entry.store);
        if result.is_ok() {
            entry.keep();
        }
        result
    }
}
