//! Which session opened which and what sessions told each other, kept by the session
//! daemon so both outlive the window and the sessions.
use std::fs::{DirBuilder, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tsumugi_sys::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use tsumugi_model::profile::ProfileId;
use tsumugi_model::timeline::Entry;
use tsumugi_model::{Agent, AgentPermissions, Exit, Rest, SessionCode, TerminalSession};

use super::{Code, Error, Message, MessageId, Readiness, Result, Session, SessionId};
use crate::settings::Settings;

use super::budget::{Budget, Limits};
use reads::ReadCache;
pub(crate) use reads::RunningSessionDirs;

mod auto_nudge;
mod schema;
use schema::{SCHEMA_VERSION, fill_codes, migrate, schema};
mod terminals;
pub use terminals::KeptTerminal;
mod messages;
use super::now_ms;
pub(crate) use messages::{EXCHANGE_LIMIT, EXCHANGE_WINDOW_MS, clear_consult, follow_consults};
use messages::{
    MESSAGE_COLUMNS, insert_kind, insert_notice, insert_tick, read_message, waiting_message,
};
mod sessions;
use super::protocol;
pub use sessions::NewSession;
pub(crate) use sessions::{LaunchAttributes, LaunchClaim};
use sessions::{SESSION_COLUMNS, draw_code, known, read_session, session};
#[cfg(test)]
mod schema_tests;

#[cfg(test)]
mod sessions_tests;

mod attempts;
mod bots;
mod budget;
mod catch_up;
mod checkpoints;
mod ended;
mod held_starts;
pub(crate) mod history;
mod issues;
mod lessons;
mod order;
mod pool;
mod projects;
mod pull_request_comments;
mod pulls;
mod questions;
mod reads;
mod reports;
mod requesters;
pub(crate) mod slack;
pub use bots::BotChange;
pub(crate) use ended::Kept;
pub(crate) use lessons::{NewLesson, Settled};
pub use projects::Claim;
pub use reports::{Awaited, Source};
pub(crate) use requesters::Owner;
pub use requesters::{Asker, KeptRequester};
pub use stamps::Stamp;
pub(crate) use triggers::{Active, Bound, Happened, subject};
pub use workers::Hints;
mod layout_templates;
mod resources;
mod saved_commands;
mod schedules;
mod stamps;
mod syncs;
mod triggers;
mod turn_snapshots;
mod workers;

pub struct Store {
    reservations: std::collections::HashMap<MessageId, std::time::Instant>,
    connection: Connection,
    picture_dir: PathBuf,
    file: DatabaseFile,
    sessions_cache: ReadCache<Arc<[Session]>>,
    running_dirs_cache: ReadCache<Arc<RunningSessionDirs>>,
    projects_cache: ReadCache<Arc<[tsumugi_model::project::Project]>>,
    issues_cache: ReadCache<Arc<[tsumugi_model::LocalIssue]>, PathBuf>,
    stamp_cache: ReadCache<Stamp>,
    publication_cache: ReadCache<Arc<()>>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        #[cfg(any(test, debug_assertions))]
        if in_test() {
            refuse_ambient_database(path);
        }
        let file = private_database(path)?;
        let mut connection = Connection::open(path)?;
        if database_file(path)? != file {
            return Err(Error::storage(
                "the database was replaced while it was opened",
            ));
        }
        connection.busy_timeout(BUSY)?;
        // Default to immediate for writes. Starting with a read could not
        // wait for another writer: SQLite refuses it at once as locked.
        connection.set_transaction_behavior(TransactionBehavior::Immediate);
        connection.pragma_update(None, "foreign_keys", true)?;
        keep_write_ahead_log(&connection)?;
        migrate(&mut connection)?;
        fill_codes(&mut connection)?;
        Ok(Self {
            reservations: Default::default(),
            connection,
            picture_dir: path.with_file_name("bot-pictures"),
            file,
            sessions_cache: Default::default(),
            running_dirs_cache: Default::default(),
            projects_cache: Default::default(),
            issues_cache: Default::default(),
            stamp_cache: Default::default(),
            publication_cache: Default::default(),
        })
    }

    // A generation belongs to one connection. A different pool entry must
    // miss even if its two SQLite counters happen to match.
    pub(crate) fn publication_generation(&self) -> Result<Arc<()>> {
        self.read_cached(&self.publication_cache, (), || Ok(Arc::new(())))
    }

    /// Fails once a newer tsumugi has upgraded the database this one opened.
    pub fn ensure_current_schema(&self) -> Result<()> {
        schema(&self.connection).map(drop)
    }
}

#[cfg(unix)]
type DatabaseFile = (u64, u64);
#[cfg(windows)]
type DatabaseFile = u64;

fn database_file(path: &Path) -> Result<DatabaseFile> {
    let metadata = std::fs::symlink_metadata(path).map_err(Error::storage)?;
    if !metadata.is_file() || metadata.uid() != tsumugi_sys::euid() {
        return Err(Error::storage(
            "the database must be a regular file of this user",
        ));
    }
    #[cfg(unix)]
    {
        Ok((metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        tsumugi_sys::fs::file_id(&std::fs::File::open(path).map_err(Error::storage)?)
            .map_err(Error::storage)
    }
}

#[cfg(any(test, debug_assertions))]
fn refuse_ambient_database(path: &Path) {
    use tsumugi_model::paths::{DEFAULT_INSTANCE, home, instance_dir, state_dir};

    let default = instance_dir(&home().join(".local/state"), DEFAULT_INSTANCE);
    let configured = instance_dir(&state_dir(), DEFAULT_INSTANCE);
    let session = std::env::var_os(super::launch::ROOT_ENV)
        .filter(|root| !root.is_empty())
        .map(PathBuf::from);
    let resolved = tsumugi_sys::fs::canonicalize(path).ok();
    let ambient = [default, configured]
        .into_iter()
        .chain(session)
        .any(|root| {
            path.starts_with(&root)
                || resolved.as_ref().is_some_and(|path| {
                    path.starts_with(tsumugi_sys::fs::canonicalize(&root).unwrap_or(root))
                })
        });
    assert!(
        !ambient,
        "tests must open delegation stores in temporary directories: {}",
        path.display()
    );
}

/// Whether this process runs tests: Cargo runs those of every crate, and
/// nothing else, from a profile's `deps` folder.
#[cfg(any(test, debug_assertions))]
fn in_test() -> bool {
    static IN_TEST: LazyLock<bool> = LazyLock::new(|| {
        std::env::current_exe()
            .is_ok_and(|exe| exe.parent().is_some_and(|folder| folder.ends_with("deps")))
    });
    cfg!(test) || *IN_TEST
}

/// How long a connection waits for another's lock.
const BUSY: Duration = Duration::from_secs(5);

/// Has the database keep a write-ahead log. Opened by several at once while
/// it is new, all but one are refused as locked without SQLite's own wait,
/// so they are asked again here for as long.
fn keep_write_ahead_log(connection: &Connection) -> Result<()> {
    let until = std::time::Instant::now() + BUSY;
    loop {
        match connection.pragma_update(None, "journal_mode", "wal") {
            Err(error)
                if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)
                    && std::time::Instant::now() < until =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            done => return Ok(done?),
        }
    }
}

/// Creates the database privately and records the identity of the file it will open.
fn private_database(path: &Path) -> Result<DatabaseFile> {
    let parent = path
        .parent()
        .ok_or_else(|| Error::storage("the database path has no directory"))?;
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)
        .map_err(Error::storage)?;
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
    {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(Error::storage(error)),
    }
    database_file(path)
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::storage(format!("cannot update delegation state: {error}"))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_test_cannot_open_the_users_delegation_database() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let xdg = dir.path().join("xdg");
        let session = dir.path().join("session");
        for (state, root) in [
            (None, home.join(".local/state/tsumugi/delegation")),
            (Some(&xdg), xdg.join("tsumugi/instances/work/delegation")),
            (None, session.clone()),
        ] {
            let path = super::super::app::database(&root);
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args([
                    "--exact",
                    "delegation::store::tests::ambient_database_fixture",
                    "--ignored",
                ])
                .env("HOME", &home)
                .env(
                    tsumugi_model::paths::INSTANCE_ENV,
                    if state.is_some() { "work" } else { "default" },
                )
                .env(super::super::launch::ROOT_ENV, &session)
                .env("TSUMUGI_TEST_AMBIENT_DATABASE", &path);
            if let Some(state) = state {
                child.env("XDG_STATE_HOME", state);
            } else {
                child.env_remove("XDG_STATE_HOME");
            }
            let output = child.output().unwrap();
            assert!(output.status.success(), "{path:?}: {output:?}");
            assert!(
                !path.exists(),
                "the guard must run before creating {path:?}"
            );
        }
    }

    #[test]
    #[ignore = "run in a subprocess with a fake home"]
    #[should_panic(expected = "tests must open delegation stores in temporary directories")]
    fn ambient_database_fixture() {
        let path = std::env::var_os("TSUMUGI_TEST_AMBIENT_DATABASE").unwrap();
        let _ = Store::open(Path::new(&path));
    }

    pub(super) fn store() -> (tempfile::TempDir, Store) {
        prepared("delegation/state.sqlite3")
    }

    pub(super) fn prepared(relative: &str) -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = prepared_at(&dir.path().join(relative));
        (dir, store)
    }

    /// A new database at `path`, as [`Store::open`] makes it, without running
    /// every migration again.
    pub(crate) fn prepared_at(path: &Path) -> Store {
        // Share only the closed database image. Each test needs its own inode,
        // WAL, locks and connection, including when it reopens the database.
        static IMAGE: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
            let (dir, store) = fresh_store();
            store
                .connection
                .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
                .unwrap();
            drop(store);
            std::fs::read(dir.path().join("delegation/state.sqlite3")).unwrap()
        });
        private_database(path).unwrap();
        std::fs::write(path, IMAGE.as_slice()).unwrap();
        Store::open(path).unwrap()
    }

    pub(super) fn fresh_store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("delegation/state.sqlite3")).unwrap();
        (dir, store)
    }

    pub(super) fn new(parent: Option<SessionId>, name: &str) -> NewSession {
        NewSession {
            parent,
            agent: Agent::Claude,
            profile: ProfileId::builtin(Agent::Claude),
            home: None,
            name: name.into(),
            cwd: "/repo".into(),
            launch: Settings::default(),
            model: None,
            permissions: AgentPermissions::Default,
            started_ms: 1,
            name_given: false,
            code: None,
        }
    }

    pub(super) fn register(store: &mut Store, parent: Option<SessionId>, name: &str) -> SessionId {
        store.register(new(parent, name)).unwrap().0
    }

    pub(super) fn bodies(store: &mut Store, id: SessionId) -> Vec<String> {
        let mut bodies = Vec::new();
        while let Some(message) = store.next_undelivered(id).unwrap() {
            store.delivered(message.id).unwrap();
            bodies.push(message.body);
        }
        bodies
    }
}

#[cfg(test)]
mod budget_tests;

#[cfg(test)]
mod catch_up_tests;
