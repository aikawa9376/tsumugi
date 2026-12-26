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

// A restart loses every in-flight launch. A slow setup keeps its claim
// until the last copy of Recorded goes away.
static STARTS: LazyLock<Mutex<std::collections::HashSet<SessionId>>> =
    LazyLock::new(Default::default);

#[derive(Debug)]
pub(crate) struct LaunchClaim(SessionId);

impl Drop for LaunchClaim {
    fn drop(&mut self) {
        STARTS.lock().unwrap().remove(&self.0);
    }
}

const SCHEMA_VERSION: i64 = 53;

use super::budget::{Budget, Limits};
use reads::ReadCache;
pub(crate) use reads::RunningSessionDirs;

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
mod resources;
mod saved_commands;
mod schedules;
mod stamps;
mod syncs;
mod triggers;
mod turn_snapshots;
mod workers;

/// The tables as the first schema made them; a new database is made by it
/// and then by every step in `MIGRATIONS`, so it ends as one carried forward.
const SCHEMA: &str = "
CREATE TABLE sessions (
    id TEXT PRIMARY KEY,
    token TEXT NOT NULL UNIQUE,
    parent TEXT REFERENCES sessions(id),
    agent TEXT NOT NULL,
    name TEXT NOT NULL,
    cwd TEXT NOT NULL,
    launch TEXT NOT NULL,
    terminal TEXT,
    conversation TEXT,
    readiness TEXT NOT NULL,
    started_ms INTEGER NOT NULL,
    reported INTEGER NOT NULL DEFAULT 0,
    ended INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX sessions_by_parent ON sessions(parent);
CREATE TABLE messages (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    sender TEXT REFERENCES sessions(id),
    recipient TEXT NOT NULL REFERENCES sessions(id),
    kind TEXT NOT NULL,
    body TEXT NOT NULL,
    sent_ms INTEGER NOT NULL,
    delivered INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX undelivered ON messages(recipient, delivered);
";

/// The lookups a message list, the running sessions and a conversation's
/// code make, which would else read the whole table. Each is made only when
/// missing, since a database brought back to an older version replays this
/// step.
const LOOKUP_INDEXES: &str = "
CREATE INDEX IF NOT EXISTS messages_by_sender ON messages(sender, seq);
CREATE INDEX IF NOT EXISTS messages_by_recipient ON messages(recipient, seq);
CREATE INDEX IF NOT EXISTS sessions_by_ended ON sessions(ended);
CREATE INDEX IF NOT EXISTS sessions_by_conversation ON sessions(conversation);
";

const TASK_LAUNCHES: &str = "CREATE TABLE IF NOT EXISTS task_launches (
    issue TEXT PRIMARY KEY REFERENCES task_projects(issue) ON DELETE CASCADE,
    profile TEXT,
    model TEXT
);";

/// What carries a database from each schema to the next, the first from 1 to 2.
// The bots of each project, and the bot a task is led as. A bot's soul and
// memory are files of its home, never kept here.
const BOTS: &str = "CREATE TABLE IF NOT EXISTS bots (
         seq INTEGER PRIMARY KEY AUTOINCREMENT,
         id TEXT NOT NULL UNIQUE,
         project TEXT NOT NULL REFERENCES projects(id),
         name TEXT NOT NULL,
         description TEXT NOT NULL DEFAULT '',
         profile TEXT,
         model TEXT
     );
     CREATE UNIQUE INDEX IF NOT EXISTS bots_by_name ON bots (project, name COLLATE NOCASE);
     CREATE TABLE IF NOT EXISTS task_bots (
         issue TEXT PRIMARY KEY REFERENCES local_issues(id) ON DELETE CASCADE,
         bot TEXT NOT NULL
     );
     CREATE TABLE IF NOT EXISTS bot_connectors (
         bot TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
         connector TEXT NOT NULL,
         PRIMARY KEY (bot, connector)
     );";

/// The MCP servers for selected bots turned on for each bot, by id. A server
/// is kept in a file of its own, so no key reaches it.
const BOT_MCP_SERVERS: &str = "CREATE TABLE IF NOT EXISTS bot_mcp_servers (
         bot TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
         server TEXT NOT NULL,
         PRIMARY KEY (bot, server)
     );";

/// The session that queued a task, and what its requester was told of how the
/// task ended. It is no foreign key of the sessions: a requester that ended
/// is still the one named, and its bot is followed to its current Home Chat.
const REQUESTERS: &str = "CREATE TABLE IF NOT EXISTS task_requesters (
         issue TEXT PRIMARY KEY REFERENCES local_issues(id) ON DELETE CASCADE,
         session TEXT NOT NULL,
         bot TEXT,
         told TEXT NOT NULL DEFAULT '',
         told_unmerged INTEGER NOT NULL DEFAULT 0,
         reported INTEGER NOT NULL DEFAULT 0
     );";

const MIGRATIONS: &[&str] = &[
    // Sessions from before ran in their agent's own environment, which its
    // built-in profile and implicit connection, both named by its key, stand for.
    "ALTER TABLE sessions ADD COLUMN profile TEXT NOT NULL DEFAULT '';
     ALTER TABLE sessions ADD COLUMN connection TEXT NOT NULL DEFAULT '';
     UPDATE sessions SET profile = agent, connection = agent;",
    // A session that ran in a connection of its own keeps the folder the
    // connection named, as the settings it was launched with define it: once
    // profiles own their logins, a connection's id names nothing.
    "ALTER TABLE sessions ADD COLUMN home TEXT;
     UPDATE sessions SET home = (
         SELECT json_extract(c.value, '$.home')
         FROM json_each(sessions.launch, '$.connections') AS c
         WHERE json_extract(c.value, '$.id') = sessions.connection
     ) WHERE connection <> agent AND json_valid(launch);
     ALTER TABLE sessions DROP COLUMN connection;",
    // Sessions no longer report to the one that opened them: a report was a
    // message, and tsumugi's notices of how an opened session stood were
    // meant for a session waiting on it, which none does any more.
    "UPDATE messages SET kind = 'message' WHERE kind = 'report';
     DELETE FROM messages WHERE kind = 'notice';
     ALTER TABLE sessions DROP COLUMN reported;",
    // A session or a terminal the terminal host took with it is told from
    // one that ended by the terminal host it ran in, and keeps what it is
    // brought back with. Those from before ran in none Tsumugi knows.
    "ALTER TABLE sessions ADD COLUMN generation TEXT;
     ALTER TABLE sessions ADD COLUMN interrupted INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE sessions ADD COLUMN brought_back_by TEXT;
     ALTER TABLE sessions ADD COLUMN model TEXT;
     ALTER TABLE sessions ADD COLUMN permissions TEXT;
     CREATE TABLE terminals (
         id TEXT PRIMARY KEY,
         resource_id TEXT NOT NULL,
         generation TEXT,
         name TEXT NOT NULL,
         cwd TEXT NOT NULL,
         program TEXT NOT NULL,
         file TEXT,
         command TEXT NOT NULL,
         started_ms INTEGER NOT NULL,
         ended INTEGER NOT NULL DEFAULT 0,
         interrupted INTEGER NOT NULL DEFAULT 0
     );",
    // A name a person gave a session is kept from its agent's renaming;
    // every name from before was made from the prompt or by a session.
    "ALTER TABLE sessions ADD COLUMN name_given INTEGER NOT NULL DEFAULT 0;",
    // Every session keeps a code; those from before are given theirs once
    // the step has run, by `fill_codes`, since SQL draws no code.
    "ALTER TABLE sessions ADD COLUMN code TEXT;
     CREATE INDEX sessions_by_code ON sessions(code);",
    // What each session's agent recorded of its work, by the code that the
    // session keeps when it is brought back.
    "CREATE TABLE timeline (
         seq INTEGER PRIMARY KEY AUTOINCREMENT,
         code TEXT NOT NULL,
         at_ms INTEGER NOT NULL,
         ops TEXT NOT NULL
     );
     CREATE INDEX timeline_by_code ON timeline(code);",
    "CREATE TABLE local_issues (
         seq INTEGER PRIMARY KEY AUTOINCREMENT,
         id TEXT NOT NULL UNIQUE,
         dir TEXT NOT NULL,
         title TEXT NOT NULL,
         body TEXT NOT NULL,
         state TEXT NOT NULL,
         worked INTEGER NOT NULL DEFAULT 0,
         session TEXT REFERENCES sessions(id),
         error TEXT
     );
     CREATE INDEX local_issues_by_directory ON local_issues(dir, state, seq);",
    // Older hosts cannot read issues saved in the new open state.
    "",
    // Older hosts cannot read issues explicitly closed by the user.
    "",
    // The paths and addresses each project keeps for its agents and itself.
    "CREATE TABLE IF NOT EXISTS resources (
         seq INTEGER PRIMARY KEY AUTOINCREMENT,
         id TEXT NOT NULL UNIQUE,
         project TEXT NOT NULL,
         target TEXT NOT NULL,
         label TEXT,
         note TEXT,
         UNIQUE (project, target)
     );",
    // The shell commands each project keeps to run again.
    "CREATE TABLE IF NOT EXISTS saved_commands (
         seq INTEGER PRIMARY KEY AUTOINCREMENT,
         id TEXT NOT NULL UNIQUE,
         project TEXT NOT NULL,
         label TEXT NOT NULL,
         command TEXT NOT NULL
     );",
    // The sessions opened to be supervised by the session that opened them,
    // and what that session was last told of each.
    "CREATE TABLE IF NOT EXISTS workers (
         session TEXT PRIMARY KEY REFERENCES sessions(id),
         event TEXT NOT NULL DEFAULT ''
     );",
    // The timetables the work host runs on its own, each time one was due and
    // what came of it, and the schedule and profile a queued issue came from.
    "CREATE TABLE IF NOT EXISTS schedules (
         seq INTEGER PRIMARY KEY AUTOINCREMENT,
         id TEXT NOT NULL UNIQUE,
         name TEXT NOT NULL,
         prompt TEXT NOT NULL,
         dir TEXT NOT NULL,
         profile TEXT,
         timezone TEXT NOT NULL,
         cadence TEXT NOT NULL,
         target TEXT NOT NULL,
         enabled INTEGER NOT NULL DEFAULT 0,
         grace_minutes INTEGER NOT NULL,
         cursor_ms INTEGER NOT NULL DEFAULT 0
     );
     CREATE TABLE IF NOT EXISTS schedule_runs (
         seq INTEGER PRIMARY KEY AUTOINCREMENT,
         schedule TEXT NOT NULL REFERENCES schedules(id) ON DELETE CASCADE,
         due_ms INTEGER NOT NULL,
         at_ms INTEGER NOT NULL,
         outcome TEXT NOT NULL,
         issue TEXT,
         note TEXT,
         UNIQUE (schedule, due_ms)
     );
     CREATE TABLE IF NOT EXISTS schedule_issues (
         issue TEXT PRIMARY KEY REFERENCES local_issues(id) ON DELETE CASCADE,
         schedule TEXT NOT NULL,
         profile TEXT
     );
     CREATE INDEX IF NOT EXISTS schedule_issues_by_schedule ON schedule_issues(schedule);",
    // The tick of a schedule that wakes a session, held until the session
    // waits for input: the time it stands for.
    "CREATE TABLE IF NOT EXISTS schedule_ticks (
         schedule TEXT PRIMARY KEY REFERENCES schedules(id) ON DELETE CASCADE,
         held_ms INTEGER NOT NULL
     );",
    // Why a session that ended is still listed: its program exited on its own,
    // which a restart brings back.
    "CREATE TABLE IF NOT EXISTS rests (
         session TEXT PRIMARY KEY REFERENCES sessions(id),
         rest TEXT NOT NULL
     );",
    // The line and the status each worktree shows of how its work stands.
    "CREATE TABLE IF NOT EXISTS checkpoints (
         worktree TEXT PRIMARY KEY,
         comment TEXT NOT NULL,
         status TEXT,
         updated_ms INTEGER NOT NULL
     );",
    // The latest note a session's agent wrote on its timeline, shown as a
    // worktree's line while it has no comment.
    // The table is rebuilt, keeping its rows, because a column cannot be
    // added where it may already be.
    "CREATE TABLE checkpoints_with_notes (
         worktree TEXT PRIMARY KEY,
         comment TEXT NOT NULL,
         status TEXT,
         updated_ms INTEGER NOT NULL,
         noted TEXT NOT NULL DEFAULT ''
     );
     INSERT INTO checkpoints_with_notes (worktree, comment, status, updated_ms)
         SELECT worktree, comment, status, updated_ms FROM checkpoints;
     DROP TABLE checkpoints;
     ALTER TABLE checkpoints_with_notes RENAME TO checkpoints;",
    // How the program of a session that exited on its own left: when, and the
    // last lines on its screen.
    "CREATE TABLE IF NOT EXISTS exits (
         session TEXT PRIMARY KEY REFERENCES sessions(id),
         at_ms INTEGER NOT NULL,
         tail TEXT NOT NULL
     );",
    // The attempts an issue was last started as, each a session in a
    // worktree of its own made from the same commit.
    "CREATE TABLE IF NOT EXISTS issue_attempts (
         issue TEXT NOT NULL REFERENCES local_issues(id) ON DELETE CASCADE,
         number INTEGER NOT NULL,
         profile TEXT,
         model TEXT,
         base TEXT NOT NULL,
         state TEXT NOT NULL,
         worked INTEGER NOT NULL DEFAULT 0,
         session TEXT REFERENCES sessions(id),
         error TEXT,
         PRIMARY KEY (issue, number)
     );",
    // The worktree a session's agent moved to and works in, apart from the
    // directory it started in, which its conversation is resumed from.
    "CREATE TABLE IF NOT EXISTS moves (
         session TEXT PRIMARY KEY REFERENCES sessions(id),
         dir TEXT NOT NULL
     );",
    // The projects the user names, the repositories each is made of by
    // reference, and the project an issue is a task of.
    "CREATE TABLE IF NOT EXISTS projects (
         seq INTEGER PRIMARY KEY AUTOINCREMENT,
         id TEXT NOT NULL UNIQUE,
         name TEXT NOT NULL,
         description TEXT NOT NULL DEFAULT '',
         archived INTEGER NOT NULL DEFAULT 0
     );
     CREATE TABLE IF NOT EXISTS project_repositories (
         seq INTEGER PRIMARY KEY AUTOINCREMENT,
         project TEXT NOT NULL REFERENCES projects(id),
         alias TEXT NOT NULL,
         path TEXT NOT NULL,
         UNIQUE (project, alias),
         UNIQUE (project, path)
     );
     CREATE TABLE IF NOT EXISTS task_projects (
         issue TEXT PRIMARY KEY REFERENCES local_issues(id) ON DELETE CASCADE,
         project TEXT NOT NULL
     );
     CREATE TABLE IF NOT EXISTS task_members (
         seq INTEGER PRIMARY KEY AUTOINCREMENT,
         issue TEXT NOT NULL REFERENCES local_issues(id) ON DELETE CASCADE,
         alias TEXT NOT NULL,
         path TEXT NOT NULL,
         branch TEXT NOT NULL,
         base TEXT NOT NULL DEFAULT '',
         ready INTEGER NOT NULL DEFAULT 0,
         error TEXT,
         UNIQUE (issue, alias)
     );",
    // The main checkouts kept at a task's worktrees, each with where it
    // stood before.
    "CREATE TABLE IF NOT EXISTS syncs (
         seq INTEGER PRIMARY KEY AUTOINCREMENT,
         repository TEXT NOT NULL UNIQUE,
         issue TEXT NOT NULL,
         alias TEXT NOT NULL,
         worktree TEXT NOT NULL,
         branch TEXT,
         head TEXT NOT NULL,
         tree TEXT,
         error TEXT
     );",
    // A project's repository names the environment it is in, '' for the
    // one whose work host keeps the project, so the same path in two
    // environments is two repositories.
    "CREATE TABLE project_repositories_in (
         seq INTEGER PRIMARY KEY AUTOINCREMENT,
         project TEXT NOT NULL REFERENCES projects(id),
         alias TEXT NOT NULL,
         path TEXT NOT NULL,
         environment TEXT NOT NULL DEFAULT '',
         UNIQUE (project, alias),
         UNIQUE (project, environment, path)
     );
     INSERT INTO project_repositories_in (seq, project, alias, path)
         SELECT seq, project, alias, path FROM project_repositories;
     DROP TABLE project_repositories;
     ALTER TABLE project_repositories_in RENAME TO project_repositories;",
    TASK_LAUNCHES,
    "CREATE TABLE IF NOT EXISTS task_worker_launches (
         issue TEXT PRIMARY KEY REFERENCES task_launches(issue) ON DELETE CASCADE,
         profile TEXT,
         model TEXT
     );",
    "CREATE TABLE IF NOT EXISTS issue_launches (
         issue TEXT PRIMARY KEY REFERENCES local_issues(id) ON DELETE CASCADE,
         profile TEXT,
         model TEXT
     );",
];

/// Launch attributes kept for a restart. Access is resolved again at launch.
#[derive(Default)]
pub(crate) struct LaunchAttributes {
    pub inherits_transcript: bool,
    pub home_chat: Option<String>,
    pub started_as: Option<String>,
    pub effort: Option<String>,
}

/// What the window or the work host knows of a session before its program starts.
#[derive(Debug, Clone)]
pub struct NewSession {
    pub parent: Option<SessionId>,
    pub agent: Agent,
    pub profile: ProfileId,
    pub home: Option<PathBuf>,
    pub name: String,
    pub cwd: PathBuf,
    pub launch: Settings,
    /// The model asked for, none for the profile's own.
    pub model: Option<String>,
    pub permissions: AgentPermissions,
    pub started_ms: u64,
    /// Whether a person gave its name, which its agent then never changes.
    pub name_given: bool,
    /// The code it had before, when it is brought back or resumes a
    /// conversation; none to be given a code no session has had.
    pub code: Option<SessionCode>,
}

/// A terminal as Tsumugi keeps it, with the terminal host that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptTerminal {
    pub terminal: TerminalSession,
    pub generation: Option<String>,
    pub started_ms: u64,
}

pub struct Store {
    connection: Connection,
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
            connection,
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

    /// Records a session and returns the identity and credential it acts with.
    pub fn register(&mut self, new: NewSession) -> Result<(SessionId, String)> {
        self.register_with_limits(new, Limits::default())
    }

    pub fn register_with_limits(
        &mut self,
        new: NewSession,
        limits: Limits,
    ) -> Result<(SessionId, String)> {
        self.register_launch(new, limits, None, None, LaunchAttributes::default())
            .map(|(id, token, _)| (id, token))
    }

    pub(crate) fn register_launch(
        &mut self,
        new: NewSession,
        limits: Limits,
        issue: Option<&str>,
        attempt: Option<u32>,
        attributes: LaunchAttributes,
    ) -> Result<(SessionId, String, Arc<LaunchClaim>)> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(parent) = new.parent
            && session(&transaction, parent)?
                .ok_or_else(|| Error::new(Code::NotFound, "the opening session is unknown"))?
                .ended
        {
            return Err(Error::new(Code::Refused, "the opening session has ended"));
        }
        let code = match new.code {
            Some(code) => code,
            None => draw_code(&transaction, SessionCode::random)?,
        };
        let id = SessionId::new();
        let token = format!("{}{}", SessionId::new(), SessionId::new());
        transaction.execute(
            "INSERT INTO sessions (id, token, parent, agent, profile, home, name, cwd, launch, readiness, started_ms, model, permissions, name_given, code, home_chat, started_as, effort)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                id.to_string(),
                token,
                new.parent.map(|parent| parent.to_string()),
                new.agent.key(),
                new.profile.as_str(),
                new.home.as_ref().map(|home| home.to_string_lossy().into_owned()),
                new.name,
                new.cwd.to_string_lossy(),
                serde_json::to_string(&new.launch).map_err(Error::storage)?,
                Readiness::Starting.key(),
                new.started_ms as i64,
                new.model,
                serde_json::to_string(&new.permissions).map_err(Error::storage)?,
                new.name_given,
                code.as_str(),
                attributes.home_chat,
                attributes.started_as,
                attributes.effort,
            ],
        )?;
        history::begin(&transaction, id, issue, attributes.inherits_transcript)?;
        match (issue, attempt) {
            (Some(issue), Some(number)) => {
                Self::attach_attempt_in(&transaction, issue, number, id)?
            }
            (Some(issue), None) => Self::attach_local_issue_in(&transaction, issue, id)?,
            (None, _) => {}
        }
        if !limits.is_empty() {
            budget::save(&transaction, id, &Budget::new(limits))?;
        }
        // Publish the claim before another connection can see the row.
        let claim = Arc::new(LaunchClaim(id));
        STARTS.lock().unwrap().insert(id);
        transaction.commit()?;
        Ok((id, token, claim))
    }

    pub fn authenticate(&self, token: &str) -> Result<SessionId> {
        self.connection
            .query_row(
                "SELECT id FROM sessions WHERE token = ?1 AND ended = 0",
                [token],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .and_then(|id| id.parse().ok())
            .ok_or_else(|| Error::new(Code::Refused, super::protocol::UNKNOWN_CREDENTIAL))
    }

    pub fn session(&self, id: SessionId) -> Result<Option<Session>> {
        session(&self.connection, id)
    }

    /// The session recorded as `id`, refusing one that never was.
    pub fn known(&self, id: SessionId) -> Result<Session> {
        known(&self.connection, id)
    }

    /// Reap abandoned launches on the first host read and each watch tick.
    pub(super) fn watched_records(&mut self) -> Result<Arc<[Session]>> {
        let records = self.session_records()?;
        fn unattached(s: &Session) -> bool {
            !s.ended
                && s.terminal.is_none()
                && s.readiness == Readiness::Starting
                && !s.interrupted
                && s.rest.is_none()
        }
        let mut changed = false;
        for record in records.iter().filter(|s| unattached(s)) {
            if !STARTS.lock().unwrap().contains(&record.id) {
                // Attachment can commit and release its claim after the snapshot.
                self.end_if(record.id, unattached)?;
                changed = true;
            }
        }
        if changed {
            self.session_records()
        } else {
            Ok(records)
        }
    }

    /// Every session, ended ones included, in the order they were registered.
    pub fn sessions(&self) -> Result<Vec<Session>> {
        Ok(self.session_records()?.to_vec())
    }

    /// The shared list of records, in registration order, while they stand.
    pub(crate) fn session_records(&self) -> Result<Arc<[Session]>> {
        self.read_cached(&self.sessions_cache, (), || {
            let mut statement = self.connection.prepare_cached(&format!(
                "SELECT {SESSION_COLUMNS} FROM sessions ORDER BY rowid"
            ))?;
            let rows = statement.query_map([], read_session)?;
            rows.map(|row| row.map_err(Error::from).and_then(|row| row))
                .collect::<Result<_>>()
        })
    }

    /// A code `draw` gives that no session has had.
    pub fn draw_code(&self, draw: impl FnMut() -> SessionCode) -> Result<SessionCode> {
        draw_code(&self.connection, draw)
    }

    /// The record standing for the session with `code` now: the newest one
    /// holding it, since one brought back or resumed takes on the code.
    pub fn by_code(&self, code: &SessionCode) -> Result<Option<Session>> {
        self.connection
            .query_row(
                &format!(
                    "SELECT {SESSION_COLUMNS} FROM sessions WHERE code = ?1 ORDER BY rowid DESC LIMIT 1"
                ),
                [code.as_str()],
                read_session,
            )
            .optional()?
            .transpose()
    }

    /// The code of the session that last held `conversation`, for a session
    /// that resumes it.
    pub fn code_of_conversation(&self, conversation: &str) -> Result<Option<SessionCode>> {
        self.connection
            .query_row(
                "SELECT code FROM sessions WHERE conversation = ?1 ORDER BY rowid DESC LIMIT 1",
                [conversation],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten()
            .map(|code| code.parse().map_err(Error::storage))
            .transpose()
    }

    /// The settings `id` was launched with, which its later deliveries follow.
    pub fn launch(&self, id: SessionId) -> Result<Option<Settings>> {
        self.connection
            .query_row(
                "SELECT launch FROM sessions WHERE id = ?1",
                [id.to_string()],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .map(|launch| serde_json::from_str(&launch).map_err(Error::storage))
            .transpose()
    }

    /// Records the terminal `id` runs in, and the terminal host that holds it.
    pub fn attach(
        &mut self,
        id: SessionId,
        terminal: u128,
        generation: Option<String>,
    ) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE sessions SET terminal = ?2, generation = ?3 WHERE id = ?1 AND ended = 0",
            params![id.to_string(), crate::sessions::hex(terminal), generation],
        )?;
        if changed == 0 {
            return Err(Error::new(Code::NotFound, "the session is unknown"));
        }
        Ok(())
    }

    /// Records that the agent of `id` works in `dir` now; `dir` being the
    /// directory it started in puts it back there.
    pub fn move_to(&mut self, id: SessionId, dir: &Path) -> Result<()> {
        let started: Option<String> = self
            .connection
            .query_row(
                "SELECT cwd FROM sessions WHERE id = ?1",
                [id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let started =
            started.ok_or_else(|| Error::new(Code::NotFound, "the session is unknown"))?;
        if Path::new(&started) == dir {
            self.connection
                .execute("DELETE FROM moves WHERE session = ?1", [id.to_string()])?;
        } else {
            self.connection.execute(
                "INSERT OR REPLACE INTO moves (session, dir) VALUES (?1, ?2)",
                params![id.to_string(), dir.to_string_lossy()],
            )?;
        }
        Ok(())
    }

    /// Names `id` anew, as given by a person or not.
    pub fn rename(&mut self, id: SessionId, name: &str, given: bool) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE sessions SET name = ?2, name_given = ?3 WHERE id = ?1",
            params![id.to_string(), name, given],
        )?;
        if changed == 0 {
            return Err(Error::new(Code::NotFound, "the session is unknown"));
        }
        Ok(())
    }

    /// Names anew, as given by a person or not, the session running in
    /// `terminal`, if one is recorded there.
    pub fn rename_terminal(&mut self, terminal: u128, name: &str, given: bool) -> Result<()> {
        self.connection.execute(
            "UPDATE sessions SET name = ?2, name_given = ?3 WHERE terminal = ?1 AND ended = 0",
            params![crate::sessions::hex(terminal), name, given],
        )?;
        Ok(())
    }

    /// Lets the agent of `id` name it again: the name it has is kept, as one
    /// no person gave.
    pub fn hand_back_name(&mut self, id: SessionId) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE sessions SET name_given = 0 WHERE id = ?1",
            params![id.to_string()],
        )?;
        if changed == 0 {
            return Err(Error::new(Code::NotFound, "the session is unknown"));
        }
        Ok(())
    }

    /// [`Store::hand_back_name`] for the session running in `terminal`, if
    /// one is recorded there.
    pub fn hand_back_name_of_terminal(&mut self, terminal: u128) -> Result<()> {
        self.connection.execute(
            "UPDATE sessions SET name_given = 0 WHERE terminal = ?1 AND ended = 0",
            params![crate::sessions::hex(terminal)],
        )?;
        Ok(())
    }

    pub fn learn_conversation(&mut self, id: SessionId, conversation: &str) -> Result<()> {
        self.update(
            id,
            "UPDATE sessions SET conversation = ?2 WHERE id = ?1",
            conversation.to_owned(),
        )
    }

    /// Records how `id` stands while it starts, and returns whether that changed.
    pub fn set_readiness(&mut self, id: SessionId, readiness: Readiness) -> Result<bool> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = known(&transaction, id)?;
        if current.readiness == readiness || current.ended {
            return Ok(false);
        }
        transaction.execute(
            "UPDATE sessions SET readiness = ?2 WHERE id = ?1",
            params![id.to_string(), readiness.key()],
        )?;
        transaction.commit()?;
        Ok(true)
    }

    /// A terminal attached since the opener looked must be stopped normally.
    pub fn close_before_terminal(
        &mut self,
        opener: SessionId,
        id: SessionId,
        note: &str,
    ) -> Result<Option<u128>> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = known(&tx, id)?;
        if current.terminal.is_some() || current.ended {
            return Ok(current.terminal);
        }
        let message = insert_kind(&tx, opener, id, "message", note)?;
        tx.execute(
            "UPDATE messages SET delivered = 1 WHERE id = ?1",
            [message.to_string()],
        )?;
        tx.execute(
            "UPDATE sessions SET ended = 1 WHERE id = ?1",
            [id.to_string()],
        )?;
        tx.commit()?;
        Ok(None)
    }

    pub fn end(&mut self, id: SessionId) -> Result<()> {
        self.end_if(id, |_| true)
    }

    fn end_if(&mut self, id: SessionId, condition: impl FnOnce(&Session) -> bool) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = known(&transaction, id)?;
        if current.ended || !condition(&current) {
            return Ok(());
        }
        transaction.execute(
            "UPDATE sessions SET ended = 1 WHERE id = ?1",
            [id.to_string()],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Records that `id` ended with the terminal host it ran in, to be
    /// brought back; one that had ended already stays as it ended.
    pub fn interrupt(&mut self, id: SessionId) -> Result<()> {
        known(&self.connection, id)?;
        self.connection.execute(
            "UPDATE sessions SET ended = 1, interrupted = 1 WHERE id = ?1 AND ended = 0",
            [id.to_string()],
        )?;
        Ok(())
    }

    /// The sessions interrupted and neither brought back nor let go, in the
    /// order they were registered.
    pub fn interrupted(&self) -> Result<Vec<Session>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {SESSION_COLUMNS} FROM sessions WHERE interrupted = 1 ORDER BY rowid"
        ))?;
        let rows = statement.query_map([], read_session)?;
        rows.map(|row| row.map_err(Error::from).and_then(|row| row))
            .collect()
    }

    /// Records that the program of `id` exited on its own, so the session
    /// is listed still, to be restarted; one that had ended already stays as
    /// it ended.
    pub fn exit(&mut self, id: SessionId, exit: Option<Exit>) -> Result<()> {
        self.rest(id, Rest::Exited, exit)
    }

    /// Records that `id` was stopped to sleep, so the session is listed
    /// still, to be woken; one that had ended already stays as it ended.
    pub fn hibernate(&mut self, id: SessionId) -> Result<()> {
        self.rest(id, Rest::Hibernated, None)
    }

    /// Records that the program of `id`, which was to be stopped to sleep,
    /// was not, so it runs on.
    pub fn stay_awake(&mut self, id: SessionId) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let slept = transaction.execute(
            "DELETE FROM rests WHERE session = ?1 AND rest = ?2",
            params![id.to_string(), Rest::Hibernated.word()],
        )?;
        if slept > 0 {
            transaction.execute(
                "UPDATE sessions SET ended = 0 WHERE id = ?1",
                [id.to_string()],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    fn rest(&mut self, id: SessionId, rest: Rest, exit: Option<Exit>) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if known(&transaction, id)?.ended {
            return Ok(());
        }
        transaction.execute(
            "UPDATE sessions SET ended = 1 WHERE id = ?1",
            [id.to_string()],
        )?;
        transaction.execute(
            "INSERT OR REPLACE INTO rests (session, rest) VALUES (?1, ?2)",
            params![id.to_string(), rest.word()],
        )?;
        if let Some(exit) = exit {
            transaction.execute(
                "INSERT OR REPLACE INTO exits (session, at_ms, tail) VALUES (?1, ?2, ?3)",
                params![id.to_string(), exit.at_ms as i64, exit.tail],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// The sessions listed with no program running, neither brought back nor
    /// let go, in the order they were registered.
    pub fn rested(&self) -> Result<Vec<Session>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {SESSION_COLUMNS} FROM sessions WHERE id IN (SELECT session FROM rests) ORDER BY rowid"
        ))?;
        let rows = statement.query_map([], read_session)?;
        rows.map(|row| row.map_err(Error::from).and_then(|row| row))
            .collect()
    }

    /// Records that the interrupted `id` was brought back as `by`.
    pub fn brought_back(&mut self, id: SessionId, by: SessionId) -> Result<()> {
        let slept = known(&self.connection, id)?.rest == Some(Rest::Hibernated);
        if let Some(budget) = budget::load(&self.connection, id)? {
            budget::save(&self.connection, by, &budget)?;
        }
        if slept {
            // Woken, it goes on being supervised by the session that
            // supervised it, as the same worker.
            self.connection.execute(
                "UPDATE OR IGNORE workers SET session = ?2 WHERE session = ?1",
                params![id.to_string(), by.to_string()],
            )?;
        }
        // Transfer active tasks before the old record can look deliberately ended.
        self.connection.execute(
            "UPDATE local_issues SET session = ?2 WHERE session = ?1
             AND state IN ('starting', 'running', 'waiting')
             AND id IN (SELECT issue FROM task_projects)",
            params![id.to_string(), by.to_string()],
        )?;
        self.update(
            id,
            "UPDATE sessions SET interrupted = 0, brought_back_by = ?2 WHERE id = ?1",
            by.to_string(),
        )?;
        self.connection
            .execute("DELETE FROM rests WHERE session = ?1", [id.to_string()])?;
        self.connection
            .execute("DELETE FROM exits WHERE session = ?1", [id.to_string()])?;
        Ok(())
    }

    /// Records that the interrupted `id`, or the session that exited, is not
    /// to be brought back. How it left is kept for its summary.
    pub fn let_go(&mut self, id: SessionId) -> Result<()> {
        let record = known(&self.connection, id)?;
        if record.rest == Some(Rest::Exited) && record.exit.is_none() {
            self.follow_exit(id)?;
        }
        if record.interrupted {
            self.fail_interrupted(id)?;
        }
        self.connection.execute(
            "UPDATE sessions SET interrupted = 0 WHERE id = ?1",
            [id.to_string()],
        )?;
        self.connection
            .execute("DELETE FROM rests WHERE session = ?1", [id.to_string()])?;
        Ok(())
    }

    /// Records the terminal `terminal` opened in the terminal host
    /// `generation` names.
    pub fn open_terminal(
        &mut self,
        terminal: &TerminalSession,
        generation: Option<String>,
        started_ms: u64,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO terminals (id, generation, name, cwd, program, file, command, started_ms, resource_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                crate::sessions::hex(terminal.id),
                generation,
                terminal.name,
                terminal.cwd.to_string_lossy(),
                serde_json::to_string(&terminal.program).map_err(Error::storage)?,
                terminal
                    .file
                    .as_ref()
                    .map(|file| file.to_string_lossy().into_owned()),
                serde_json::to_string(&terminal.command).map_err(Error::storage)?,
                started_ms as i64,
                terminal.resource_id.to_string(),
            ],
        )?;
        Ok(())
    }

    /// The terminals that have not ended, in the order they were opened.
    pub fn terminals(&self) -> Result<Vec<KeptTerminal>> {
        self.kept_terminals("ended = 0")
    }

    /// The terminals interrupted and neither opened again nor let go.
    pub fn interrupted_terminals(&self) -> Result<Vec<KeptTerminal>> {
        self.kept_terminals("interrupted = 1")
    }

    pub fn end_terminal(&mut self, terminal: u128) -> Result<()> {
        self.terminal_update(terminal, "ended = 1")
    }

    /// Records that `terminal` ended with the terminal host it ran in; one
    /// that had ended already stays as it ended.
    pub fn interrupt_terminal(&mut self, terminal: u128) -> Result<()> {
        self.terminal_update(terminal, "interrupted = 1 - ended, ended = 1")
    }

    /// Records that the interrupted `terminal` was opened again, or is not
    /// to be.
    pub fn reopened_terminal(&mut self, terminal: u128) -> Result<()> {
        self.terminal_update(terminal, "interrupted = 0")
    }

    fn terminal_update(&mut self, terminal: u128, set: &str) -> Result<()> {
        self.connection.execute(
            &format!("UPDATE terminals SET {set} WHERE id = ?1"),
            [crate::sessions::hex(terminal)],
        )?;
        Ok(())
    }

    fn kept_terminals(&self, filter: &str) -> Result<Vec<KeptTerminal>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT id, generation, name, cwd, program, file, command, started_ms, resource_id FROM terminals WHERE {filter} ORDER BY rowid"
        ))?;
        let rows = statement.query_map([], read_terminal)?;
        rows.map(|row| row.map_err(Error::from).and_then(|row| row))
            .collect()
    }

    pub fn send(&mut self, from: SessionId, to: SessionId, body: &str) -> Result<MessageId> {
        self.send_kind(from, to, "message", body)
    }

    fn send_kind(
        &mut self,
        from: SessionId,
        to: SessionId,
        kind: &str,
        body: &str,
    ) -> Result<MessageId> {
        if from == to {
            return Err(Error::new(Code::Invalid, "a session cannot message itself"));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let recipient = session(&transaction, to)?
            .ok_or_else(|| Error::new(Code::NotFound, "no session has that id"))?;
        if recipient.ended {
            return Err(Error::new(
                Code::Refused,
                format!("{} has ended and cannot be sent to", recipient.name),
            ));
        }
        // A consult is itself a turn of the exchange it begins or goes on with.
        let turns = exchanged(&transaction, from, to, super::now_ms())?;
        if turns >= EXCHANGE_LIMIT {
            return Err(Error::new(
                Code::Refused,
                format!(
                    "{} and you have exchanged {turns} messages in the last hour, which is as many as a consult may take; \
                     stop here and tell the user what is still open",
                    recipient.name
                ),
            ));
        }
        let id = insert_kind(&transaction, from, to, kind, body)?;
        if kind == "message" {
            Self::renew_on_send(&transaction, from, &recipient, id)?;
        }
        transaction.commit()?;
        Ok(id)
    }

    /// Send a consult: a message that begins an exchange between two sessions,
    /// which is bounded (see [`EXCHANGE_LIMIT`]).
    pub fn consult(&mut self, from: SessionId, to: SessionId, body: &str) -> Result<MessageId> {
        self.send_kind(from, to, "consult", body)
    }

    /// How many messages the two sessions sent each other since
    /// `now_ms - EXCHANGE_WINDOW_MS`, when the first of them was a consult;
    /// none when no consult began their exchange in that time.
    pub fn exchanged(&self, a: SessionId, b: SessionId, now_ms: u64) -> Result<u64> {
        exchanged(&self.connection, a, b, now_ms)
    }

    /// The oldest message waiting for `recipient` while it runs.
    pub fn next_undelivered(&self, recipient: SessionId) -> Result<Option<Message>> {
        waiting_message(&self.connection, recipient)
    }

    /// Make a message taken but not handed over wait again.
    pub fn requeue(&mut self, id: MessageId) -> Result<()> {
        self.connection.execute(
            "UPDATE messages SET delivered = 0 WHERE id = ?1",
            [id.to_string()],
        )?;
        Ok(())
    }

    pub fn delivered(&mut self, id: MessageId) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let recipient: Option<String> = transaction.query_row(
            "UPDATE messages SET delivered = 1 WHERE id = ?1 AND delivered = 0 RETURNING recipient",
            [id.to_string()],
            |row| row.get(0),
        ).optional()?;
        if let Some(recipient) = recipient {
            budget::note_delivery(&transaction, recipient.parse().map_err(Error::storage)?)?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// What `id` sent and received, the newest first.
    pub fn messages_of(&self, id: SessionId) -> Result<Vec<Message>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages WHERE sender = ?1 OR recipient = ?1 ORDER BY seq DESC"
        ))?;
        let rows = statement.query_map([id.to_string()], read_message)?;
        rows.map(|row| row.map_err(Error::from).and_then(|row| row))
            .collect()
    }

    /// Adds `entry` to the journal of the session with `code`.
    pub fn record_timeline(&mut self, code: &SessionCode, entry: &Entry) -> Result<()> {
        self.connection.execute(
            "INSERT INTO timeline (code, at_ms, ops) VALUES (?1, ?2, ?3)",
            params![
                code.as_str(),
                entry.at_ms as i64,
                serde_json::to_string(&entry.ops).map_err(Error::storage)?,
            ],
        )?;
        Ok(())
    }

    /// The journal of the session with `code`, the oldest call first.
    pub fn timeline_of(&self, code: &SessionCode) -> Result<Vec<Entry>> {
        let mut statement = self
            .connection
            .prepare("SELECT at_ms, ops FROM timeline WHERE code = ?1 ORDER BY seq")?;
        let rows = statement.query_map([code.as_str()], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.map(|row| {
            let (at_ms, ops) = row?;
            Ok(Entry {
                at_ms: at_ms as u64,
                ops: serde_json::from_str(&ops).map_err(Error::storage)?,
            })
        })
        .collect()
    }

    fn update(&mut self, id: SessionId, sql: &str, value: String) -> Result<()> {
        let changed = self
            .connection
            .execute(sql, params![id.to_string(), value])?;
        if changed == 0 {
            return Err(Error::new(Code::NotFound, "the session is unknown"));
        }
        Ok(())
    }
}

const SESSION_COLUMNS: &str = "id, parent, agent, name, cwd, terminal, conversation, readiness, started_ms, ended, profile, home, model, permissions, generation, interrupted, brought_back_by, name_given, code, (SELECT rest FROM rests WHERE session = sessions.id) AS rest, (SELECT at_ms FROM exits WHERE session = sessions.id) AS exit_ms, (SELECT tail FROM exits WHERE session = sessions.id) AS exit_tail, (SELECT dir FROM moves WHERE session = sessions.id) AS moved, home_chat, started_as, effort";

fn read_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Session>> {
    let id: String = row.get(0)?;
    let parent: Option<String> = row.get(1)?;
    let agent: String = row.get(2)?;
    let name = row.get(3)?;
    let cwd: String = row.get(4)?;
    let terminal: Option<String> = row.get(5)?;
    let conversation = row.get(6)?;
    let readiness: String = row.get(7)?;
    let started_ms: i64 = row.get(8)?;
    let ended = row.get(9)?;
    let profile: String = row.get(10)?;
    let home: Option<String> = row.get(11)?;
    let model = row.get(12)?;
    let permissions: Option<String> = row.get(13)?;
    let generation = row.get(14)?;
    let interrupted = row.get(15)?;
    let brought_back_by: Option<String> = row.get(16)?;
    let name_given = row.get(17)?;
    let code: Option<String> = row.get(18)?;
    let rest: Option<String> = row.get(19)?;
    let exit_ms: Option<i64> = row.get(20)?;
    let exit_tail: Option<String> = row.get(21)?;
    let moved: Option<String> = row.get(22)?;
    let home_chat = row.get(23)?;
    let started_as = row.get(24)?;
    let effort = row.get(25)?;
    Ok((|| {
        Ok(Session {
            id: id.parse().map_err(Error::storage)?,
            parent: parent
                .map(|parent| parent.parse())
                .transpose()
                .map_err(Error::storage)?,
            agent: Agent::ALL
                .into_iter()
                .find(|known| known.key() == agent)
                .ok_or_else(|| Error::storage(format!("unknown agent {agent}")))?,
            profile: profile.parse().map_err(Error::storage)?,
            home: home.map(PathBuf::from),
            home_chat,
            started_as,
            effort,
            name,
            started_in: moved.as_ref().map(|_| PathBuf::from(&cwd)),
            cwd: PathBuf::from(moved.unwrap_or(cwd)),
            terminal: terminal.as_deref().and_then(crate::sessions::id_of),
            conversation,
            readiness: Readiness::from_key(&readiness)
                .ok_or_else(|| Error::storage(format!("unknown readiness {readiness}")))?,
            started_ms: started_ms as u64,
            ended,
            model,
            permissions: permissions
                .map(|permissions| serde_json::from_str(&permissions))
                .transpose()
                .map_err(Error::storage)?
                .unwrap_or_default(),
            generation,
            interrupted,
            brought_back_by: brought_back_by
                .map(|by| by.parse())
                .transpose()
                .map_err(Error::storage)?,
            name_given,
            rest: rest.as_deref().and_then(Rest::parse),
            exit: exit_ms.zip(exit_tail).map(|(at_ms, tail)| Exit {
                at_ms: at_ms as u64,
                tail,
            }),
            code: code
                .ok_or_else(|| Error::storage("a session has no code"))?
                .parse()
                .map_err(Error::storage)?,
        })
    })())
}

fn read_terminal(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<KeptTerminal>> {
    let id: String = row.get("id")?;
    let generation = row.get("generation")?;
    let name = row.get("name")?;
    let cwd: String = row.get("cwd")?;
    let program: String = row.get("program")?;
    let file: Option<String> = row.get("file")?;
    let command: String = row.get("command")?;
    let started_ms: i64 = row.get("started_ms")?;
    let resource_id: String = row.get("resource_id")?;
    Ok((|| {
        Ok(KeptTerminal {
            terminal: TerminalSession {
                id: crate::sessions::id_of(&id)
                    .ok_or_else(|| Error::storage(format!("unknown terminal {id}")))?,
                name,
                cwd: PathBuf::from(cwd),
                program: serde_json::from_str(&program).map_err(Error::storage)?,
                file: file.map(PathBuf::from),
                command: serde_json::from_str(&command).map_err(Error::storage)?,
                resource_id: resource_id.parse().map_err(Error::storage)?,
                ..Default::default()
            },
            generation,
            started_ms: started_ms as u64,
        })
    })())
}

fn session(connection: &Connection, id: SessionId) -> Result<Option<Session>> {
    connection
        .prepare_cached(&format!(
            "SELECT {SESSION_COLUMNS} FROM sessions WHERE id = ?1"
        ))?
        .query_row([id.to_string()], read_session)
        .optional()?
        .transpose()
}

fn known(connection: &Connection, id: SessionId) -> Result<Session> {
    session(connection, id)?.ok_or_else(|| Error::new(Code::NotFound, "the session is unknown"))
}

/// How many messages two sessions may send each other, in either direction,
/// within [`EXCHANGE_WINDOW_MS`] of an exchange that a consult began.
pub(crate) const EXCHANGE_LIMIT: u64 = 12;
/// How long an exchange between two sessions is counted.
pub(crate) const EXCHANGE_WINDOW_MS: u64 = 60 * 60 * 1000;

/// The messages `a` and `b` sent each other within the window ending at
/// `now_ms`, counted only when a consult is among them.
fn exchanged(connection: &Connection, a: SessionId, b: SessionId, now_ms: u64) -> Result<u64> {
    let since = now_ms.saturating_sub(EXCHANGE_WINDOW_MS) as i64;
    let (turns, consults): (i64, i64) = connection.query_row(
        "SELECT COUNT(*), COALESCE(SUM(kind = 'consult'), 0) FROM messages
         WHERE sent_ms >= ?3 AND ((sender = ?1 AND recipient = ?2) OR (sender = ?2 AND recipient = ?1))",
        params![a.to_string(), b.to_string(), since],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(if consults > 0 {
        turns.unsigned_abs()
    } else {
        0
    })
}

const MESSAGE_COLUMNS: &str = "id, sender, recipient, body, sent_ms, delivered";

fn read_message(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Message>> {
    let id: String = row.get("id")?;
    let sender: Option<String> = row.get("sender")?;
    let recipient: String = row.get("recipient")?;
    let sent_ms: i64 = row.get("sent_ms")?;
    let body = row.get("body")?;
    let delivered = row.get("delivered")?;
    Ok((|| {
        Ok(Message {
            id: id.parse().map_err(Error::storage)?,
            sender: sender
                .map(|sender| sender.parse().map_err(Error::storage))
                .transpose()?,
            recipient: recipient.parse().map_err(Error::storage)?,
            body,
            sent_ms: sent_ms as u64,
            delivered,
        })
    })())
}

/// A continuation authorized by the supervisor is handed over before the
/// messages that were already held when the budget stopped.
fn waiting_message(connection: &Connection, recipient: SessionId) -> Result<Option<Message>> {
    if session(connection, recipient)?.is_none_or(|session| session.ended) {
        return Ok(None);
    }
    let budget = budget::load(connection, recipient)?;
    if budget
        .as_ref()
        .is_some_and(|budget| !budget.permits_delivery())
    {
        return Ok(None);
    }
    let first = budget
        .and_then(|budget| budget.continuation)
        .map(|id| id.to_string());
    connection
        .query_row(
            &format!(
                "SELECT {MESSAGE_COLUMNS} FROM messages WHERE recipient = ?1 AND delivered = 0
                 AND kind != 'bot_prompt'
                 ORDER BY (id IS ?2) DESC, seq LIMIT 1"
            ),
            params![recipient.to_string(), first],
            read_message,
        )
        .optional()?
        .transpose()
}

/// A tick of a schedule, sent by no session.
fn insert_tick(
    connection: &Connection,
    recipient: SessionId,
    body: &str,
    terminal_prompt: bool,
) -> Result<MessageId> {
    let id = MessageId::new();
    let kind = if terminal_prompt {
        "bot_prompt"
    } else {
        "tick"
    };
    connection.execute(
        "INSERT INTO messages (id, sender, recipient, kind, body, sent_ms) VALUES (?1, NULL, ?2, ?3, ?4, ?5)",
        params![id.to_string(), recipient.to_string(), kind, body, super::now_ms() as i64],
    )?;
    Ok(id)
}

/// A notice of the work host's own, sent by no session.
fn insert_notice(connection: &Connection, recipient: SessionId, body: &str) -> Result<MessageId> {
    let id = MessageId::new();
    connection.execute(
        "INSERT INTO messages (id, sender, recipient, kind, body, sent_ms) VALUES (?1, NULL, ?2, 'notice', ?3, ?4)",
        params![id.to_string(), recipient.to_string(), body, super::now_ms() as i64],
    )?;
    Ok(id)
}

fn insert_kind(
    connection: &Connection,
    sender: SessionId,
    recipient: SessionId,
    kind: &str,
    body: &str,
) -> Result<MessageId> {
    if body.trim().is_empty() {
        return Err(Error::new(Code::Invalid, "a message needs a body"));
    }
    let id = MessageId::new();
    connection.execute(
        "INSERT INTO messages (id, sender, recipient, kind, body, sent_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            id.to_string(),
            sender.to_string(),
            recipient.to_string(),
            kind,
            body,
            super::now_ms() as i64,
        ],
    )?;
    Ok(id)
}

/// Carries the database from the schema it holds to this tsumugi's, one step
/// at a time, each step whole or not at all.
fn migrate(connection: &mut Connection) -> Result<()> {
    if schema(connection)? == SCHEMA_VERSION {
        return Ok(());
    }
    loop {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Another connection may have migrated the database while this one waited for the lock.
        let version = schema(&transaction)?;
        if version == 0 {
            let tables: i64 = transaction.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
                [],
                |row| row.get(0),
            )?;
            if tables != 0 {
                return Err(Error::new(
                    Code::Storage,
                    "the database holds no recognised delegation schema",
                ));
            }
            transaction.execute_batch(SCHEMA)?;
        } else if version == 28 {
            migrate_orphan_worktrees(&transaction)?;
        } else if version == 29 {
            migrate_priorities(&transaction)?;
        } else if version == 30 {
            transaction.execute_batch(BOTS)?;
        } else if version == 31 {
            migrate_bot_roles(&transaction)?;
        } else if version == 33 {
            migrate_hidden(&transaction)?;
        } else if version == 34 {
            transaction.execute_batch(REQUESTERS)?;
        } else if version == 35 {
            transaction.execute_batch(turn_snapshots::SCHEMA)?;
        } else if version == 36 {
            transaction.execute_batch(budget::SCHEMA)?;
        } else if version == 37 {
            transaction.execute_batch(pulls::SCHEMA)?;
        } else if version == 38 {
            transaction.execute_batch(pull_request_comments::SCHEMA)?;
        } else if version == 39 {
            catch_up::migrate(&transaction)?;
        } else if version == 40 {
            catch_up::migrate_confirmation_time(&transaction)?;
        } else if version == 41 {
            migrate_efforts(&transaction)?;
        } else if version == 42 {
            transaction.execute_batch(LOOKUP_INDEXES)?;
        } else if version == 43 {
            transaction.execute_batch(held_starts::SCHEMA)?;
        } else if version == 44 {
            migrate_cross_project_read(&transaction)?;
        } else if version == 45 {
            transaction.execute_batch(reports::SCHEMA)?;
        } else if version == 46 {
            transaction.execute_batch(triggers::SCHEMA)?;
        } else if version == 47 {
            transaction.execute_batch(lessons::SCHEMA)?;
        } else if version == 52 {
            transaction.execute_batch(BOT_MCP_SERVERS)?;
        } else if version == 51 {
            transaction.execute_batch(slack::SCHEMA)?;
        } else if version == 50 {
            transaction.execute_batch(history::SCHEMA)?;
        } else if version == 48 || version == 49 {
            let columns: &[&str] = if version == 48 {
                &["home_chat", "started_as"]
            } else {
                &["effort"]
            };
            for column in columns {
                let present = transaction.query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_table_info('sessions') WHERE name = ?1)",
                    [column],
                    |row| row.get::<_, bool>(0),
                )?;
                if !present {
                    transaction.execute_batch(&format!(
                        "ALTER TABLE sessions ADD COLUMN {column} TEXT;"
                    ))?;
                }
            }
        } else if version == 32 {
            // Databases made at 31 before bots kept connectors skipped the
            // step that creates their table; make it for them.
            transaction.execute_batch(BOTS)?;
        } else if let Some(step) = usize::try_from(version - 1)
            .ok()
            .and_then(|at| MIGRATIONS.get(at))
        {
            transaction.execute_batch(step)?;
        } else {
            return Ok(());
        }
        let next = version + 1;
        transaction.pragma_update(None, "user_version", next)?;
        transaction.commit()?;
        if next == SCHEMA_VERSION {
            return Ok(());
        }
    }
}

/// The reasoning effort a bot and a task's launches ask for. Each column is
/// added only when missing, since a database brought back to an older version
/// replays this step.
fn migrate_efforts(db: &Connection) -> Result<()> {
    for table in [
        "bots",
        "task_launches",
        "task_worker_launches",
        "issue_launches",
        "issue_attempts",
    ] {
        let has_effort = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = 'effort')",
            [table],
            |row| row.get::<_, bool>(0),
        )?;
        if !has_effort {
            db.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN effort TEXT;"))?;
        }
    }
    Ok(())
}

/// An issue's priority is kept as its place in the order, 0 the first, so
/// that the queue sorts by it, and what it follows is a table of its own,
/// which forgets an issue that is deleted. Both are made only when missing,
/// since a database brought back to an older version replays this step.
fn migrate_priorities(db: &Connection) -> Result<()> {
    let has_priority = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('local_issues') WHERE name = 'priority')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !has_priority {
        db.execute_batch(
            "ALTER TABLE local_issues ADD COLUMN priority INTEGER NOT NULL DEFAULT 1;",
        )?;
    }
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS issue_after (
             issue TEXT NOT NULL REFERENCES local_issues(id) ON DELETE CASCADE,
             after TEXT NOT NULL REFERENCES local_issues(id) ON DELETE CASCADE,
             PRIMARY KEY (issue, after)
         );",
    )?;
    Ok(())
}

/// An issue taken off the lists is kept as a flag on the issue, which any
/// move of it into work, or back to open, clears: what is worked again, or
/// reopened, is the person's once more. The column and the trigger are made
/// only when missing, since a database brought back to an older version
/// replays this step.
fn migrate_hidden(db: &Connection) -> Result<()> {
    let has_hidden = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('local_issues') WHERE name = 'hidden')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !has_hidden {
        db.execute_batch("ALTER TABLE local_issues ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;")?;
    }
    db.execute_batch(
        "CREATE TRIGGER IF NOT EXISTS local_issues_listed_again
         AFTER UPDATE OF state ON local_issues
         WHEN NEW.hidden = 1 AND (
             NEW.state IN ('queued', 'starting', 'running', 'waiting')
             OR (NEW.state = 'open' AND OLD.state != 'open'))
         BEGIN
             UPDATE local_issues SET hidden = 0 WHERE id = NEW.id;
         END;",
    )?;
    Ok(())
}

/// A bot may have a role. The column is added only when missing, since a
/// database brought back to an older version replays this step.
fn migrate_bot_roles(db: &Connection) -> Result<()> {
    db.execute_batch(BOTS)?;
    let has_role = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('bots') WHERE name = 'role')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !has_role {
        db.execute_batch("ALTER TABLE bots ADD COLUMN role TEXT;")?;
    }
    Ok(())
}

/// Whether a bot may read how every project stands, which it may not until the
/// user says so. The column is added only when missing, since a database
/// brought back to an older version replays this step.
fn migrate_cross_project_read(db: &Connection) -> Result<()> {
    let has_column = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('bots') WHERE name = 'cross_project_read')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !has_column {
        db.execute_batch(
            "ALTER TABLE bots ADD COLUMN cross_project_read INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

fn migrate_orphan_worktrees(db: &Connection) -> Result<()> {
    // The original orphan branch used version 26 for the kept column, which
    // main used for task launches. Bring both layouts forward without losing
    // the reasons or launch choices already recorded.
    db.execute_batch(TASK_LAUNCHES)?;
    let has_kept = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('task_members') WHERE name = 'kept')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !has_kept {
        db.execute_batch("ALTER TABLE task_members ADD COLUMN kept TEXT;")?;
    }
    Ok(())
}

/// How many codes are drawn before giving up: with few of the codes there
/// are given, a draw that hits one given before is rare.
const DRAWS: usize = 64;

fn draw_code(
    connection: &Connection,
    mut draw: impl FnMut() -> SessionCode,
) -> Result<SessionCode> {
    let mut given = connection.prepare_cached("SELECT 1 FROM sessions WHERE code = ?1")?;
    for _ in 0..DRAWS {
        let code = draw();
        if !given.exists([code.as_str()])? {
            return Ok(code);
        }
    }
    Err(Error::storage("no session code is left to give"))
}

/// Gives every session recorded before codes were its own, the one brought
/// back taking the code of the one it was brought back for.
fn fill_codes(connection: &mut Connection) -> Result<()> {
    // A process can exit after migrating the schema and before filling the codes.
    // Check the index even at the current version before taking the writer lock.
    let missing: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM sessions WHERE code IS NULL)",
        [],
        |row| row.get(0),
    )?;
    if !missing {
        return Ok(());
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let missing: Vec<String> = {
        let mut statement =
            transaction.prepare("SELECT id FROM sessions WHERE code IS NULL ORDER BY rowid")?;
        statement
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?
    };
    for id in missing {
        let inherited: Option<String> = transaction
            .query_row(
                "SELECT code FROM sessions WHERE brought_back_by = ?1 AND code IS NOT NULL",
                [&id],
                |row| row.get(0),
            )
            .optional()?;
        let code = match inherited {
            Some(code) => code,
            None => draw_code(&transaction, SessionCode::random)?.to_string(),
        };
        transaction.execute(
            "UPDATE sessions SET code = ?2 WHERE id = ?1",
            params![id, code],
        )?;
    }
    transaction.commit()?;
    Ok(())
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

/// The schema version the database is at, refusing one a newer tsumugi wrote.
fn schema(connection: &Connection) -> Result<i64> {
    let schema: i64 = connection
        .prepare_cached("PRAGMA user_version")?
        .query_row([], |row| row.get(0))?;
    if schema > SCHEMA_VERSION {
        return Err(newer(schema));
    }
    Ok(schema)
}

fn newer(schema: i64) -> Error {
    Error::new(
        Code::Unsupported,
        format!(
            "a newer tsumugi has written this database (schema {schema}); restart the work host from the installed application"
        ),
    )
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::storage(format!("cannot update delegation state: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::app::with_store;
    use super::*;
    use tsumugi_model::TerminalProgram;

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

    #[test]
    fn a_new_database_is_opened_by_several_at_once() {
        for _ in 0..20 {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("delegation/state.sqlite3");
            let together = std::sync::Barrier::new(8);
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| {
                        together.wait();
                        Store::open(&path).unwrap();
                    });
                }
            });
        }
    }

    #[test]
    fn a_change_that_reads_first_waits_for_the_writer_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let other = Connection::open(&path).unwrap();
        other
            .execute_batch("BEGIN IMMEDIATE; DELETE FROM checkpoints;")
            .unwrap();
        let (began, begun) = std::sync::mpsc::channel();
        let change = std::thread::spawn(move || {
            began.send(()).unwrap();
            store.set_checkpoint(
                Path::new("/w"),
                tsumugi_model::Set::To("noted".into()),
                tsumugi_model::Set::Keep,
                1,
            )
        });
        begun.recv().unwrap();
        // Time for the change to meet the lock; a slower one finds it free.
        std::thread::sleep(Duration::from_millis(100));
        other.execute_batch("COMMIT").unwrap();
        assert_eq!(change.join().unwrap().unwrap().comment, "noted");
    }

    #[tokio::test]
    async fn with_store_reuses_a_successful_connection() {
        let dir = tempfile::tempdir().unwrap();
        with_store(dir.path(), |store| {
            store
                .connection
                .execute_batch("CREATE TEMP TABLE marker (id)")?;
            Ok(())
        })
        .await
        .unwrap();

        with_store(dir.path(), |store| {
            store
                .connection
                .execute("INSERT INTO marker VALUES (1)", [])?;
            Ok(())
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn with_store_discards_failed_or_unfinished_connections() {
        let dir = tempfile::tempdir().unwrap();
        let result: Result<()> = with_store(dir.path(), |store| {
            store
                .connection
                .execute_batch("CREATE TEMP TABLE marker (id)")?;
            Err(Error::storage("the operation failed"))
        })
        .await;
        assert!(result.is_err());

        with_store(dir.path(), |store| {
            store.connection.execute_batch(
                "CREATE TEMP TABLE marker (id); BEGIN IMMEDIATE; CREATE TABLE unfinished (id)",
            )?;
            Ok(())
        })
        .await
        .unwrap();

        with_store(dir.path(), |store| {
            assert!(store.connection.is_autocommit());
            store
                .connection
                .execute_batch("CREATE TEMP TABLE marker (id); CREATE TABLE unfinished (id)")?;
            Ok(())
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn with_store_checks_the_schema_again_between_calls() {
        let dir = tempfile::tempdir().unwrap();
        with_store(dir.path(), |_| Ok(())).await.unwrap();

        let path = super::super::app::database(dir.path());
        let other = Connection::open(&path).unwrap();
        other
            .execute_batch("DROP TABLE turn_snapshot_scopes; PRAGMA user_version = 35;")
            .unwrap();
        assert_eq!(
            with_store(dir.path(), |store| schema(&store.connection))
                .await
                .unwrap(),
            SCHEMA_VERSION
        );

        other
            .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        let error = with_store(dir.path(), |_| Ok(())).await.unwrap_err();
        assert_eq!(error.code, Code::Unsupported);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn with_store_reads_the_replacement_file() {
        let dir = tempfile::tempdir().unwrap();
        let replacement = tempfile::tempdir_in(dir.path()).unwrap();
        with_store(dir.path(), |store| store.register(new(None, "old")))
            .await
            .unwrap();
        let replacement_path = super::super::app::database(replacement.path());
        let mut fresh = Store::open(&replacement_path).unwrap();
        fresh.register(new(None, "replacement")).unwrap();
        drop(fresh);
        let path = super::super::app::database(dir.path());
        std::fs::rename(&replacement_path, &path).unwrap();

        let sessions = with_store(dir.path(), |store| store.sessions())
            .await
            .unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].name, "replacement");
        // A removed database is initialized again at the same path.
        std::fs::remove_file(path).unwrap();
        assert!(
            with_store(dir.path(), |store| store.sessions())
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn schema_49_sessions_have_no_launch_effort() {
        let (dir, mut store) = store();
        let id = register(&mut store, None, "old");
        store
            .connection
            .execute_batch("ALTER TABLE sessions DROP COLUMN effort; PRAGMA user_version = 49;")
            .unwrap();
        drop(store);
        let store = Store::open(&dir.path().join("delegation/state.sqlite3")).unwrap();
        assert_eq!(store.known(id).unwrap().effort, None);
    }

    #[test]
    fn schema_48_sessions_gain_nullable_bot_launches_without_guessing_from_the_directory() {
        let (dir, mut store) = store();
        let id = register(&mut store, None, "planner");
        store
            .connection
            .execute_batch(
                "ALTER TABLE sessions DROP COLUMN home_chat;
                 ALTER TABLE sessions DROP COLUMN started_as;
                 PRAGMA user_version = 48;",
            )
            .unwrap();
        drop(store);
        let store = Store::open(&dir.path().join("delegation/state.sqlite3")).unwrap();
        assert_eq!(schema(&store.connection).unwrap(), SCHEMA_VERSION);
        let old = store.known(id).unwrap();
        assert_eq!((old.home_chat, old.started_as), (None, None));
    }

    #[test]
    fn current_schema_opens_while_another_connection_has_the_writer_lock() {
        let (dir, mut store) = store();
        let tx = store
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        assert!(Store::open(&dir.path().join("delegation/state.sqlite3")).is_ok());
        tx.rollback().unwrap();
    }

    #[test]
    fn opening_repairs_missing_codes_even_after_the_schema_migration_finished() {
        let (dir, mut store) = store();
        let (id, _) = store.register(new(None, "legacy")).unwrap();
        store
            .connection
            .execute("UPDATE sessions SET code = NULL", [])
            .unwrap();
        drop(store);

        let store = Store::open(&dir.path().join("delegation/state.sqlite3")).unwrap();
        assert_eq!(store.known(id).unwrap().name, "legacy");
    }

    #[test]
    fn publication_generation_tracks_both_writers_and_connection_replacement() {
        let (dir, mut first) = store();
        let mut second = Store::open(&dir.path().join("delegation/state.sqlite3")).unwrap();
        let before = first.publication_generation().unwrap();
        assert!(Arc::ptr_eq(
            &before,
            &first.publication_generation().unwrap()
        ));
        assert!(!Arc::ptr_eq(
            &before,
            &second.publication_generation().unwrap()
        ));
        first.create_project("a", "A", "").unwrap();
        let local = first.publication_generation().unwrap();
        assert!(!Arc::ptr_eq(&before, &local));
        second.create_project("b", "B", "").unwrap();
        assert!(!Arc::ptr_eq(
            &local,
            &first.publication_generation().unwrap()
        ));
    }

    pub(super) fn store() -> (tempfile::TempDir, Store) {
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

    fn register(store: &mut Store, parent: Option<SessionId>, name: &str) -> SessionId {
        store.register(new(parent, name)).unwrap().0
    }

    fn bodies(store: &mut Store, id: SessionId) -> Vec<String> {
        let mut bodies = Vec::new();
        while let Some(message) = store.next_undelivered(id).unwrap() {
            store.delivered(message.id).unwrap();
            bodies.push(message.body);
        }
        bodies
    }

    #[test]
    fn a_session_never_registered_is_not_known() {
        let (_dir, store) = store();

        let error = store.known(SessionId::new()).unwrap_err();

        assert_eq!(error, Error::new(Code::NotFound, "the session is unknown"));
    }

    #[test]
    fn watching_ends_only_abandoned_starts_on_reopen_and_after_a_launch_drops() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let parent = register(&mut store, None, "parent");
        store.attach(parent, 42, None).unwrap();
        let ghost = register(&mut store, Some(parent), "ghost");
        assert!(crate::rollup::has_work(
            parent,
            &store.sessions().unwrap(),
            &[]
        ));
        let interrupted = register(&mut store, None, "interrupted");
        store.interrupt(interrupted).unwrap();
        let rested = register(&mut store, None, "rested");
        store.exit(rested, None).unwrap();
        drop(store);

        let mut store = Store::open(&path).unwrap();
        let records = store.watched_records().unwrap();
        assert!(records.iter().any(|s| s.id == ghost && s.ended));
        assert!(!crate::rollup::has_work(parent, &records, &[]));
        assert!(!store.known(parent).unwrap().ended);
        assert!(store.known(interrupted).unwrap().interrupted);
        assert_eq!(store.known(rested).unwrap().rest, Some(Rest::Exited));

        let (id, token, claim) = store
            .register_launch(
                new(Some(parent), "setup"),
                Limits::default(),
                None,
                None,
                LaunchAttributes::default(),
            )
            .unwrap();
        store.watched_records().unwrap();
        assert_eq!(store.authenticate(&token).unwrap(), id);
        drop(claim);
        store.watched_records().unwrap();
        assert!(store.known(id).unwrap().ended);
        assert!(store.authenticate(&token).is_err());
    }

    #[test]
    fn a_registered_session_is_known() {
        let (_dir, mut store) = store();
        let id = register(&mut store, None, "opened");

        assert_eq!(store.known(id).unwrap().id, id);
    }

    #[test]
    fn a_registered_session_acts_with_its_credential_and_no_other() {
        let (_dir, mut store) = store();
        let (id, token) = store.register(new(None, "opener")).unwrap();

        assert_eq!(store.authenticate(&token).unwrap(), id);
        assert_eq!(
            store.authenticate("forged").unwrap_err().code,
            Code::Refused
        );
    }

    #[test]
    fn a_session_that_has_ended_no_longer_acts() {
        let (_dir, mut store) = store();
        let (id, token) = store.register(new(None, "opener")).unwrap();
        store.end(id).unwrap();

        assert_eq!(store.authenticate(&token).unwrap_err().code, Code::Refused);
    }

    #[test]
    fn a_session_opened_by_another_opens_sessions_too() {
        let (_dir, mut store) = store();
        let first = register(&mut store, None, "first");
        let second = register(&mut store, Some(first), "second");

        let third = register(&mut store, Some(second), "third");

        assert_eq!(store.session(third).unwrap().unwrap().parent, Some(second));
    }

    #[test]
    fn messages_reach_their_recipient_in_the_order_sent() {
        let (_dir, mut store) = store();
        let a = register(&mut store, None, "a");
        let b = register(&mut store, None, "b");
        store.send(a, b, "first").unwrap();
        store.send(a, b, "second").unwrap();

        assert_eq!(bodies(&mut store, b), ["first", "second"]);
        assert_eq!(bodies(&mut store, a), Vec::<String>::new());
    }

    #[test]
    fn two_sessions_that_began_with_a_consult_are_stopped_after_a_bounded_exchange() {
        let (_dir, mut store) = store();
        let a = register(&mut store, None, "a");
        let b = register(&mut store, None, "b");
        store.consult(a, b, "what is the release flow?").unwrap();
        for n in 1..EXCHANGE_LIMIT {
            let (from, to) = if n % 2 == 1 { (b, a) } else { (a, b) };
            store.send(from, to, &format!("turn {n}")).unwrap();
        }
        // The last turn of the exchange is the limit; both ways are refused.
        for (from, to) in [(a, b), (b, a)] {
            assert_eq!(
                store.send(from, to, "again").unwrap_err().code,
                Code::Refused
            );
            assert_eq!(
                store.consult(from, to, "again").unwrap_err().code,
                Code::Refused
            );
        }
    }

    #[test]
    fn an_exchange_that_began_with_no_consult_is_not_bounded() {
        let (_dir, mut store) = store();
        let a = register(&mut store, None, "a");
        let b = register(&mut store, None, "b");
        for _ in 0..(EXCHANGE_LIMIT * 2) {
            store.send(a, b, "progress").unwrap();
        }
    }

    #[test]
    fn an_exchange_of_other_sessions_does_not_count_and_old_turns_age_out() {
        let (_dir, mut store) = store();
        let a = register(&mut store, None, "a");
        let b = register(&mut store, None, "b");
        let c = register(&mut store, None, "c");
        for _ in 0..EXCHANGE_LIMIT {
            store.consult(a, b, "q").unwrap();
        }
        assert!(store.consult(a, b, "q").is_err());
        // a and c are not the pair a and b are.
        store.consult(a, c, "q").unwrap();
        let later = crate::delegation::now_ms() + EXCHANGE_WINDOW_MS + 1;
        assert_eq!(store.exchanged(a, b, later).unwrap(), 0);
    }

    #[test]
    fn a_delivered_message_is_not_handed_over_again() {
        let (_dir, mut store) = store();
        let a = register(&mut store, None, "a");
        let b = register(&mut store, None, "b");
        let id = store.send(a, b, "once").unwrap();
        store.delivered(id).unwrap();

        assert_eq!(store.next_undelivered(b).unwrap(), None);
    }

    #[test]
    fn any_session_can_message_an_unrelated_one() {
        let (_dir, mut store) = store();
        let opener = register(&mut store, None, "opener");
        let opened = register(&mut store, Some(opener), "opened");
        let other = register(&mut store, None, "other");

        store
            .send(opened, other, "I am about to rebase main")
            .unwrap();

        assert_eq!(bodies(&mut store, other), ["I am about to rebase main"]);
    }

    #[test]
    fn a_session_that_has_ended_cannot_be_sent_to() {
        let (_dir, mut store) = store();
        let a = register(&mut store, None, "a");
        let b = register(&mut store, None, "b");
        store.end(b).unwrap();

        assert_eq!(store.send(a, b, "hello").unwrap_err().code, Code::Refused);
    }

    #[test]
    fn a_message_to_no_known_session_is_refused() {
        let (_dir, mut store) = store();
        let a = register(&mut store, None, "a");

        assert_eq!(
            store.send(a, SessionId::new(), "hello").unwrap_err().code,
            Code::NotFound
        );
    }

    #[test]
    fn a_message_without_words_is_refused() {
        let (_dir, mut store) = store();
        let a = register(&mut store, None, "a");
        let b = register(&mut store, None, "b");

        assert_eq!(store.send(a, b, "  ").unwrap_err().code, Code::Invalid);
    }

    #[test]
    fn ending_a_session_leaves_the_sessions_it_opened_running() {
        let (_dir, mut store) = store();
        let opener = register(&mut store, None, "opener");
        let opened = register(&mut store, Some(opener), "opened");

        store.end(opener).unwrap();

        assert!(!store.session(opened).unwrap().unwrap().ended);
    }

    #[test]
    fn the_session_that_opened_another_hears_nothing_of_how_it_starts_or_ends() {
        let (_dir, mut store) = store();
        let opener = register(&mut store, None, "opener");
        let opened = register(&mut store, Some(opener), "opened");

        assert!(store.set_readiness(opened, Readiness::Waiting).unwrap());
        assert!(!store.set_readiness(opened, Readiness::Waiting).unwrap());
        assert!(store.set_readiness(opened, Readiness::Ready).unwrap());
        store.end(opened).unwrap();

        assert!(store.messages_of(opener).unwrap().is_empty());
    }

    #[test]
    fn however_many_sessions_opened_by_sessions_run_one_more_is_recorded() {
        let (_dir, mut store) = store();
        let opener = register(&mut store, None, "opener");
        let other = register(&mut store, None, "in another repository");
        for n in 0..8 {
            register(&mut store, Some(other), &format!("other {n}"));
        }

        assert!(store.register(new(Some(opener), "one more")).is_ok());
    }

    #[test]
    fn what_a_session_sent_and_received_is_listed_newest_first() {
        let (_dir, mut store) = store();
        let a = register(&mut store, None, "a");
        let b = register(&mut store, None, "b");
        let c = register(&mut store, None, "c");
        store.send(a, b, "to b").unwrap();
        store.send(c, a, "to a").unwrap();
        store.send(b, c, "not a's").unwrap();

        let listed: Vec<_> = store
            .messages_of(a)
            .unwrap()
            .into_iter()
            .map(|message| message.body)
            .collect();

        assert_eq!(listed, ["to a", "to b"]);
    }

    #[test]
    fn a_session_keeps_the_settings_it_was_launched_with() {
        let (_dir, mut store) = store();
        let mut launch = Settings::default();
        launch
            .profile_of_mut(Agent::Claude)
            .claude_mut()
            .unwrap()
            .model = "opus".into();
        let (id, _) = store
            .register(NewSession {
                launch,
                ..new(None, "opener")
            })
            .unwrap();

        let kept = store.launch(id).unwrap().unwrap();
        assert_eq!(
            kept.profile_of(Agent::Claude).claude().unwrap().model,
            "opus"
        );
    }

    #[test]
    fn a_retired_scope_is_recovered_from_the_store_for_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state.sqlite3");
        let git_dir = dir.path().join("repo/.git");
        let session;
        {
            let mut store = Store::open(&db).unwrap();
            session = register(&mut store, None, "review");
            store
                .connection
                .execute_batch("DROP TABLE turn_snapshot_scopes; PRAGMA user_version = 35;")
                .unwrap();
        }
        {
            let mut store = Store::open(&db).unwrap();
            assert_eq!(schema(&store.connection).unwrap(), SCHEMA_VERSION);
            assert!(
                store
                    .keep_turn_scope(session, &git_dir, dir.path())
                    .unwrap()
            );
            assert!(store.retired_turn_scopes().unwrap().is_empty());
            store.end(session).unwrap();
        }
        let store = Store::open(&db).unwrap();
        assert_eq!(store.retired_turn_scopes().unwrap(), [(session, git_dir)]);
    }

    #[test]
    fn a_task_that_ends_retires_its_turn_snapshots_even_while_its_session_runs() {
        let (_dir, mut store) = store();
        let session = register(&mut store, None, "review");
        let issue_id = SessionId::new().to_string();
        let issue = tsumugi_model::NewLocalIssue {
            id: issue_id.clone(),
            dir: "/repo".into(),
            title: "Task".into(),
            body: "Review the worktree".into(),
            project: None,
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
        };
        store.add_local_issue(issue).unwrap();
        store.begin_local_issue(&issue_id).unwrap();
        store.attach_local_issue(&issue_id, session).unwrap();
        let git_dir = Path::new("/repo/.git");
        assert!(
            store
                .keep_turn_scope(session, git_dir, Path::new("/repo"))
                .unwrap()
        );
        store.fail_local_issue(&issue_id, "Stopped").unwrap();
        assert!(!store.known(session).unwrap().ended);
        assert_eq!(
            store.retired_turn_scopes().unwrap(),
            [(session, git_dir.to_path_buf())]
        );
        store.retired_turn_scope(session, git_dir).unwrap();
        assert!(store.retired_turn_scopes().unwrap().is_empty());
        store.delete_local_issue(&issue_id).unwrap();
        assert!(
            !store
                .keep_turn_scope(session, git_dir, Path::new("/repo"))
                .unwrap()
        );
    }

    #[test]
    fn a_database_of_schema_41_gains_the_effort_columns_and_keeps_its_rows() {
        let mut db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "foreign_keys", true).unwrap();
        migrate(&mut db).unwrap();
        for table in [
            "bots",
            "task_launches",
            "task_worker_launches",
            "issue_launches",
            "issue_attempts",
        ] {
            db.execute_batch(&format!("ALTER TABLE {table} DROP COLUMN effort;"))
                .unwrap();
        }
        db.execute_batch(
            "INSERT INTO projects (id, name) VALUES ('p', 'P');
             INSERT INTO bots (id, project, name, model) VALUES ('b', 'p', 'Bot', 'opus');",
        )
        .unwrap();
        db.pragma_update(None, "user_version", 41).unwrap();

        migrate(&mut db).unwrap();

        let kept: (String, Option<String>) = db
            .query_row("SELECT model, effort FROM bots WHERE id = 'b'", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(kept, ("opus".into(), None));
        assert!(db.prepare("SELECT effort FROM issue_attempts").is_ok());
        assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);
    }

    /// The plan SQLite makes for `sql`, joined into one string.
    fn plan(db: &Connection, sql: &str) -> String {
        let mut statement = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        statement
            .query_map([], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap()
            .join("\n")
    }

    #[test]
    fn a_database_from_before_the_lookup_indexes_gains_them_and_uses_them_when_opened_again() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        drop(Store::open(&path).unwrap());
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "DROP INDEX messages_by_sender; DROP INDEX messages_by_recipient;
             DROP INDEX sessions_by_ended; DROP INDEX sessions_by_conversation;
             PRAGMA user_version = 42;",
        )
        .unwrap();
        drop(db);
        for _ in 0..2 {
            drop(Store::open(&path).unwrap());
        }
        let db = Connection::open(&path).unwrap();
        assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);
        for (sql, index) in [
            (
                "SELECT id FROM messages WHERE sender = 'a' ORDER BY seq DESC",
                "messages_by_sender",
            ),
            (
                "SELECT id FROM messages WHERE recipient = 'a' ORDER BY seq DESC",
                "messages_by_recipient",
            ),
            (
                "SELECT id FROM sessions WHERE ended = 0",
                "sessions_by_ended",
            ),
            (
                "SELECT code FROM sessions WHERE conversation = 'c'",
                "sessions_by_conversation",
            ),
        ] {
            assert!(plan(&db, sql).contains(index), "{sql}");
        }
    }

    #[test]
    fn a_database_from_before_held_starts_gains_them() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        drop(Store::open(&path).unwrap());
        let db = Connection::open(&path).unwrap();
        db.execute_batch("DROP TABLE held_starts; PRAGMA user_version = 43;")
            .unwrap();
        drop(db);
        for _ in 0..2 {
            assert!(
                Store::open(&path)
                    .unwrap()
                    .held_starts()
                    .unwrap()
                    .is_empty()
            );
        }
        let db = Connection::open(&path).unwrap();
        assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn a_database_from_before_triggers_gains_them() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        let mut store = Store::open(&path).unwrap();
        store.create_project("p", "EC", "").unwrap();
        drop(store);
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "DROP TABLE event_triggers; DROP TABLE trigger_events; DROP TABLE trigger_runs;
             DROP TABLE trigger_sessions; PRAGMA user_version = 46;",
        )
        .unwrap();
        drop(db);
        for _ in 0..2 {
            assert!(
                Store::open(&path)
                    .unwrap()
                    .project("p")
                    .unwrap()
                    .triggers
                    .is_empty()
            );
        }
        // A database taken back to an older version replays the step.
        let db = Connection::open(&path).unwrap();
        db.pragma_update(None, "user_version", 46).unwrap();
        drop(db);
        drop(Store::open(&path).unwrap());
        let db = Connection::open(&path).unwrap();
        assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn a_database_keeps_task_members_and_launches_when_orphans_are_added() {
        for orphan_branch in [false, true] {
            let mut db = Connection::open_in_memory().unwrap();
            db.pragma_update(None, "foreign_keys", true).unwrap();
            db.execute_batch(SCHEMA).unwrap();
            let version = if orphan_branch { 25 } else { 28 };
            for step in &MIGRATIONS[..version - 1] {
                db.execute_batch(step).unwrap();
            }
            db.execute_batch(
                "INSERT INTO local_issues (id, dir, title, body, state)
                     VALUES ('task', '/repo', 'Task', '', 'done');
                 INSERT INTO task_projects (issue, project) VALUES ('task', 'project');
                 INSERT INTO task_members (issue, alias, path, branch)
                     VALUES ('task', 'repo', '/task/repo', 'tsumugi/task');",
            )
            .unwrap();
            let expected = if orphan_branch {
                db.execute_batch(
                    "ALTER TABLE task_members ADD COLUMN kept TEXT;
                     UPDATE task_members SET kept = 'unmerged work';",
                )
                .unwrap();
                Some("unmerged work")
            } else {
                db.execute_batch(
                    "INSERT INTO task_launches (issue, profile) VALUES ('task', 'leader');
                     INSERT INTO task_worker_launches (issue, profile) VALUES ('task', 'worker');",
                )
                .unwrap();
                None
            };
            db.pragma_update(None, "user_version", if orphan_branch { 26 } else { 28 })
                .unwrap();

            migrate(&mut db).unwrap();
            let kept: Option<String> = db
                .query_row(
                    "SELECT kept FROM task_members WHERE alias = 'repo'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(kept.as_deref(), expected);
            for (table, profile) in [
                ("task_launches", "leader"),
                ("task_worker_launches", "worker"),
            ] {
                let stored: Option<String> = db
                    .query_row(
                        &format!("SELECT profile FROM {table} WHERE issue = 'task'"),
                        [],
                        |row| row.get(0),
                    )
                    .optional()
                    .unwrap();
                assert_eq!(stored.as_deref(), (!orphan_branch).then_some(profile));
            }
            assert!(db.prepare("SELECT profile FROM issue_launches").is_ok());
            let priority: i64 = db
                .query_row(
                    "SELECT priority FROM local_issues WHERE id = 'task'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(priority, tsumugi_model::Priority::Normal.rank());
            assert!(db.prepare("SELECT issue, after FROM issue_after").is_ok());
            assert!(db.prepare("SELECT id, project, name FROM bots").is_ok());
            assert!(db.prepare("SELECT issue, bot FROM task_bots").is_ok());
            assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);
        }
    }

    #[test]
    fn a_database_past_the_bots_step_gains_the_connectors_it_missed() {
        for version in [31, 32] {
            let mut db = Connection::open_in_memory().unwrap();
            db.pragma_update(None, "foreign_keys", true).unwrap();
            db.execute_batch(SCHEMA).unwrap();
            db.pragma_update(None, "user_version", 1).unwrap();
            migrate(&mut db).unwrap();
            // What a database made before bots kept roles and connectors holds.
            db.execute_batch("DROP TABLE bot_connectors;").unwrap();
            if version == 31 {
                db.execute_batch("ALTER TABLE bots DROP COLUMN role;")
                    .unwrap();
            }
            db.pragma_update(None, "user_version", version).unwrap();

            migrate(&mut db).unwrap();

            assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);
            assert!(db.prepare("SELECT role FROM bots").is_ok());
            assert!(
                db.prepare("SELECT bot, connector FROM bot_connectors")
                    .is_ok()
            );
        }
    }

    #[test]
    fn a_bot_from_before_the_setting_reads_no_other_project_and_a_replayed_step_keeps_what_was_set()
    {
        let mut db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "foreign_keys", true).unwrap();
        migrate(&mut db).unwrap();
        db.execute_batch(
            "ALTER TABLE bots DROP COLUMN cross_project_read;
             INSERT INTO projects (id, name) VALUES ('p', 'P');
             INSERT INTO bots (id, project, name) VALUES ('b', 'p', 'B');
             PRAGMA user_version = 43;",
        )
        .unwrap();
        let read = |db: &Connection| {
            db.query_row("SELECT cross_project_read FROM bots", [], |row| {
                row.get::<_, bool>(0)
            })
            .unwrap()
        };

        migrate(&mut db).unwrap();
        assert!(!read(&db));
        assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);

        db.execute_batch("UPDATE bots SET cross_project_read = 1; PRAGMA user_version = 43;")
            .unwrap();
        migrate(&mut db).unwrap();
        assert!(read(&db));
    }

    #[test]
    fn a_database_written_by_a_newer_tsumugi_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite3");
        let store = Store::open(&path).unwrap();
        store
            .connection
            .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();

        assert_eq!(
            store.ensure_current_schema().unwrap_err().code,
            Code::Unsupported
        );
        drop(store);
        assert_eq!(Store::open(&path).err().unwrap().code, Code::Unsupported);
    }

    #[test]
    fn a_session_keeps_the_profile_and_the_folder_it_started_from() {
        let (_dir, mut store) = store();
        let (id, _) = store
            .register(NewSession {
                agent: Agent::Codex,
                profile: "codex-review".parse().unwrap(),
                home: Some("/w".into()),
                ..new(None, "review")
            })
            .unwrap();

        let kept = store.session(id).unwrap().unwrap();
        assert_eq!(
            (kept.profile.as_str(), kept.home.as_deref()),
            ("codex-review", Some(Path::new("/w")))
        );
        assert_eq!(store.sessions().unwrap()[0], kept);
    }

    /// The tables as tsumugi created them before it recorded profiles.
    const SCHEMA_1: &str = "
CREATE TABLE sessions (
    id TEXT PRIMARY KEY,
    token TEXT NOT NULL UNIQUE,
    parent TEXT REFERENCES sessions(id),
    agent TEXT NOT NULL,
    name TEXT NOT NULL,
    cwd TEXT NOT NULL,
    launch TEXT NOT NULL,
    terminal TEXT,
    conversation TEXT,
    readiness TEXT NOT NULL,
    started_ms INTEGER NOT NULL,
    reported INTEGER NOT NULL DEFAULT 0,
    ended INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX sessions_by_parent ON sessions(parent);
CREATE TABLE messages (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    sender TEXT REFERENCES sessions(id),
    recipient TEXT NOT NULL REFERENCES sessions(id),
    kind TEXT NOT NULL,
    body TEXT NOT NULL,
    sent_ms INTEGER NOT NULL,
    delivered INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX undelivered ON messages(recipient, delivered);
PRAGMA user_version = 1;
";

    #[test]
    fn a_database_from_before_profiles_were_recorded_reads_each_session_in_its_agent_s_own_environment()
     {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite3");
        let (claude, codex) = (SessionId::new(), SessionId::new());
        {
            let old = Connection::open(&path).unwrap();
            old.execute_batch(SCHEMA_1).unwrap();
            // Launches kept then name each agent's tables, not profiles.
            let launch = r#"{"agent":"codex","claude":{"command":[],"via_shell":true,"env":{}},"codex_sessions":{"model":"m","reasoning_effort":"","approval_policy":"","sandbox_mode":""}}"#;
            for (id, agent) in [(claude, "claude"), (codex, "codex")] {
                old.execute(
                    "INSERT INTO sessions (id, token, agent, name, cwd, launch, readiness, started_ms)
                     VALUES (?1, ?2, ?3, 'old', '/repo', ?4, 'ready', 1)",
                    params![id.to_string(), format!("token-{agent}"), agent, launch],
                )
                .unwrap();
            }
            old.execute(
                "INSERT INTO messages (id, sender, recipient, kind, body, sent_ms) VALUES (?1, ?2, ?3, 'message', 'kept', 1)",
                params![MessageId::new().to_string(), claude.to_string(), codex.to_string()],
            )
            .unwrap();
        }

        let mut store = Store::open(&path).unwrap();

        store.ensure_current_schema().unwrap();
        for (id, agent) in [(claude, Agent::Claude), (codex, Agent::Codex)] {
            let session = store.session(id).unwrap().unwrap();
            assert_eq!(session.profile, ProfileId::builtin(agent));
            assert_eq!(session.home, None);
        }
        let launch = store.launch(codex).unwrap().unwrap();
        assert_eq!(launch.default_agent(), Agent::Codex);
        assert_eq!(launch.profile_of(Agent::Codex).codex().unwrap().model, "m");
        assert!(launch.profile_of(Agent::Claude).launch.via_shell);
        assert_eq!(bodies(&mut store, codex), ["kept"]);
        assert_eq!(store.authenticate("token-claude").unwrap(), claude);
        // Opened again, it is as it was left.
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.sessions().unwrap().len(), 2);
    }

    #[test]
    fn a_database_from_before_profiles_owned_their_logins_reads_each_session_in_the_folder_its_connection_named()
     {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite3");
        let (work, own, gone) = (SessionId::new(), SessionId::new(), SessionId::new());
        {
            let old = Connection::open(&path).unwrap();
            old.execute_batch(SCHEMA_1).unwrap();
            old.execute_batch(MIGRATIONS[0]).unwrap();
            old.pragma_update(None, "user_version", 2).unwrap();
            // Launches kept then define the connections their profiles name.
            let launch = r#"{"profile":"work","profiles":[{"id":"claude","agent":"claude"},{"id":"work","agent":"claude","connection":"work"}],"connections":[{"id":"work","name":"Work","agent":"claude","home":"/Users/me/work"}]}"#;
            for (id, profile, connection) in [
                (work, "work", "work"),
                (own, "claude", "claude"),
                (gone, "work", "elsewhere"),
            ] {
                old.execute(
                    "INSERT INTO sessions (id, token, agent, name, cwd, launch, readiness, started_ms, profile, connection)
                     VALUES (?1, ?2, 'claude', 'old', '/repo', ?3, 'ready', 1, ?4, ?5)",
                    params![id.to_string(), format!("token-{id}"), launch, profile, connection],
                )
                .unwrap();
            }
        }

        let store = Store::open(&path).unwrap();

        store.ensure_current_schema().unwrap();
        let home = |id| store.session(id).unwrap().unwrap().home;
        assert_eq!(home(work).as_deref(), Some(Path::new("/Users/me/work")));
        assert_eq!(home(own), None);
        // A connection its launch does not define names no folder.
        assert_eq!(home(gone), None);
        let launch = store.launch(work).unwrap().unwrap();
        assert_eq!(
            launch.profiles[1].home.as_deref(),
            Some(Path::new("/Users/me/work"))
        );
    }
    #[test]
    fn a_database_from_when_sessions_reported_to_their_starters_keeps_reports_as_messages_and_drops_tsumugi_s_notices()
     {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite3");
        let (opener, opened) = (SessionId::new(), SessionId::new());
        {
            let old = Connection::open(&path).unwrap();
            old.execute_batch(SCHEMA_1).unwrap();
            old.execute_batch(MIGRATIONS[0]).unwrap();
            old.execute_batch(MIGRATIONS[1]).unwrap();
            old.pragma_update(None, "user_version", 3).unwrap();
            for (id, parent, reported) in [(opener, None, 0), (opened, Some(opener), 1)] {
                old.execute(
                    "INSERT INTO sessions (id, token, parent, agent, name, cwd, launch, readiness, started_ms, reported, profile)
                     VALUES (?1, ?2, ?3, 'claude', 'old', '/repo', '{}', 'ready', 1, ?4, 'claude')",
                    params![id.to_string(), format!("token-{id}"), parent.map(|p: SessionId| p.to_string()), reported],
                )
                .unwrap();
            }
            for (sender, kind, body) in [
                (Some(opened), "report", "done"),
                (None, "notice", "child is ready."),
            ] {
                old.execute(
                    "INSERT INTO messages (id, sender, recipient, kind, body, sent_ms) VALUES (?1, ?2, ?3, ?4, ?5, 1)",
                    params![MessageId::new().to_string(), sender.map(|s| s.to_string()), opener.to_string(), kind, body],
                )
                .unwrap();
            }
        }

        let store = Store::open(&path).unwrap();

        store.ensure_current_schema().unwrap();
        let kept = store.messages_of(opener).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(
            (kept[0].sender, kept[0].body.as_str()),
            (Some(opened), "done")
        );
        assert_eq!(store.session(opened).unwrap().unwrap().parent, Some(opener));
    }
    #[test]
    fn a_session_keeps_the_model_and_the_permissions_it_started_with() {
        let (_dir, mut store) = store();
        let (id, _) = store
            .register(NewSession {
                model: Some("opus".into()),
                permissions: AgentPermissions::ReadOnly,
                ..new(None, "reader")
            })
            .unwrap();

        let kept = store.known(id).unwrap();
        assert_eq!(kept.model.as_deref(), Some("opus"));
        assert_eq!(kept.permissions, AgentPermissions::ReadOnly);
    }

    #[test]
    fn a_session_keeps_whether_a_person_gave_its_name() {
        let (_dir, mut store) = store();
        let (given, _) = store
            .register(NewSession {
                name_given: true,
                ..new(None, "fixer")
            })
            .unwrap();
        let made = register(&mut store, None, "fix-tests");

        assert!(store.known(given).unwrap().name_given);
        assert!(!store.known(made).unwrap().name_given);
    }

    #[test]
    fn a_session_moved_works_in_its_new_worktree_and_keeps_where_it_started() {
        let (_dir, mut store) = store();
        let id = register(&mut store, None, "fix");
        store.move_to(id, Path::new("/repo-wt/fix")).unwrap();
        let moved = store.known(id).unwrap();
        assert_eq!(
            (moved.cwd.as_path(), moved.started_in.as_deref()),
            (Path::new("/repo-wt/fix"), Some(Path::new("/repo")))
        );
        assert_eq!(moved.started_dir(), Path::new("/repo"));
        store.move_to(id, Path::new("/repo")).unwrap();
        let back = store.known(id).unwrap();
        assert_eq!(
            (back.cwd.as_path(), back.started_in),
            (Path::new("/repo"), None)
        );
        let unknown = SessionId::new();
        assert!(store.move_to(unknown, Path::new("/x")).is_err());
    }

    #[test]
    fn a_session_renamed_keeps_its_new_name_and_who_gave_it() {
        let (_dir, mut store) = store();
        let id = register(&mut store, None, "fix-tests");
        store.attach(id, 7, None).unwrap();

        store.rename(id, "テストの修正", false).unwrap();
        let kept = store.known(id).unwrap();
        assert_eq!(
            (kept.name.as_str(), kept.name_given),
            ("テストの修正", false)
        );

        store.rename_terminal(7, "fixer", true).unwrap();
        let kept = store.known(id).unwrap();
        assert_eq!((kept.name.as_str(), kept.name_given), ("fixer", true));
        // A terminal no session is recorded in renames nothing.
        store.rename_terminal(8, "other", true).unwrap();
    }

    #[test]
    fn a_name_handed_back_is_kept_as_one_its_agent_may_change() {
        let (_dir, mut store) = store();
        let id = register(&mut store, None, "fix-tests");
        store.attach(id, 7, None).unwrap();
        store.rename_terminal(7, "fixer", true).unwrap();

        store.hand_back_name(id).unwrap();

        let kept = store.known(id).unwrap();
        assert_eq!((kept.name.as_str(), kept.name_given), ("fixer", false));
    }

    #[test]
    fn a_database_from_before_names_were_told_apart_reads_every_name_as_made() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("delegation/state.sqlite3");
        let id = {
            let mut store = Store::open(&path).unwrap();
            let id = register(&mut store, None, "fixer");
            store
                .connection
                .execute_batch(
                    "DROP TABLE local_issues; DROP INDEX sessions_by_code; ALTER TABLE sessions DROP COLUMN code;
                     ALTER TABLE sessions DROP COLUMN name_given; DROP TABLE timeline; PRAGMA user_version = 5;",
                )
                .unwrap();
            id
        };

        let store = Store::open(&path).unwrap();

        assert!(!store.known(id).unwrap().name_given);
    }

    #[test]
    fn a_session_keeps_the_terminal_host_its_terminal_ran_in() {
        let (_dir, mut store) = store();
        let id = register(&mut store, None, "a");
        store.attach(id, 7, Some("gen-1".into())).unwrap();

        let kept = store.known(id).unwrap();
        assert_eq!(kept.terminal, Some(7));
        assert_eq!(kept.generation.as_deref(), Some("gen-1"));
    }

    #[test]
    fn an_interrupted_session_has_ended_and_waits_to_be_brought_back() {
        let (_dir, mut store) = store();
        let (id, token) = store.register(new(None, "a")).unwrap();
        let other = register(&mut store, None, "b");
        store.interrupt(id).unwrap();
        store.end(other).unwrap();

        let kept = store.known(id).unwrap();
        assert!(kept.ended && kept.interrupted);
        assert_eq!(store.authenticate(&token).unwrap_err().code, Code::Refused);
        let waiting: Vec<_> = store
            .interrupted()
            .unwrap()
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(waiting, [id]);
    }

    #[test]
    fn a_session_that_already_ended_is_not_interrupted_after() {
        let (_dir, mut store) = store();
        let id = register(&mut store, None, "a");
        store.end(id).unwrap();
        store.interrupt(id).unwrap();

        assert!(!store.known(id).unwrap().interrupted);
    }

    #[test]
    fn an_interrupted_session_brought_back_or_let_go_waits_no_more() {
        let (_dir, mut store) = store();
        let back = register(&mut store, None, "back");
        let gone = register(&mut store, None, "gone");
        store.interrupt(back).unwrap();
        store.interrupt(gone).unwrap();
        let by = register(&mut store, None, "back");

        store.brought_back(back, by).unwrap();
        store.let_go(gone).unwrap();

        assert!(store.interrupted().unwrap().is_empty());
        assert_eq!(store.known(back).unwrap().brought_back_by, Some(by));
        assert!(store.known(gone).unwrap().ended);
    }

    #[test]
    fn a_session_whose_program_exited_has_ended_and_stays_to_be_restarted() {
        let (_dir, mut store) = store();
        let (id, token) = store.register(new(None, "a")).unwrap();
        let ended = register(&mut store, None, "b");
        store.end(ended).unwrap();
        store.exit(id, None).unwrap();
        store.exit(ended, None).unwrap();

        let kept = store.known(id).unwrap();
        assert!(kept.ended && !kept.interrupted);
        assert_eq!(kept.rest, Some(Rest::Exited));
        assert_eq!(store.authenticate(&token).unwrap_err().code, Code::Refused);
        assert_eq!(
            store
                .rested()
                .unwrap()
                .into_iter()
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            [id],
            "one ended by Tsumugi stays ended"
        );
    }

    #[test]
    fn how_a_program_left_is_kept_with_the_session_until_it_is_restarted() {
        let (_dir, mut store) = store();
        let (back, closed, plain) = (
            register(&mut store, None, "back"),
            register(&mut store, None, "closed"),
            register(&mut store, None, "plain"),
        );
        let exit = tsumugi_model::Exit {
            at_ms: 9,
            tail: "gemini: boom".into(),
        };
        store.exit(back, Some(exit.clone())).unwrap();
        store.exit(closed, Some(exit.clone())).unwrap();
        store.exit(plain, None).unwrap();

        assert_eq!(store.known(back).unwrap().exit, Some(exit.clone()));
        assert_eq!(store.known(plain).unwrap().exit, None);
        let by = register(&mut store, None, "back");
        store.brought_back(back, by).unwrap();
        store.let_go(closed).unwrap();
        assert_eq!(store.known(back).unwrap().exit, None);
        let closed = store.known(closed).unwrap();
        assert_eq!((closed.rest, closed.exit), (None, Some(exit)));
    }

    #[test]
    fn a_session_stopped_to_sleep_has_ended_and_stays_listed_as_hibernated() {
        let (_dir, mut store) = store();
        let id = register(&mut store, None, "a");

        store.hibernate(id).unwrap();

        let kept = store.known(id).unwrap();
        assert!(kept.ended && !kept.interrupted);
        assert_eq!(kept.rest, Some(Rest::Hibernated));
        assert_eq!(store.rested().unwrap().len(), 1);
        let sender = register(&mut store, None, "b");
        assert_eq!(
            store.send(sender, id, "hello").unwrap_err().code,
            Code::Refused,
            "a message is sent to what woke it, not to the record that slept"
        );
    }

    #[test]
    fn a_session_whose_program_could_not_be_stopped_to_sleep_runs_on() {
        let (_dir, mut store) = store();
        let id = register(&mut store, None, "a");
        store.hibernate(id).unwrap();

        store.stay_awake(id).unwrap();

        let kept = store.known(id).unwrap();
        assert!(!kept.ended);
        assert_eq!(kept.rest, None);
        let gone = register(&mut store, None, "b");
        store.exit(gone, None).unwrap();
        store.stay_awake(gone).unwrap();
        assert!(store.known(gone).unwrap().ended, "one that exited stays so");
    }

    #[test]
    fn a_session_that_exited_and_was_restarted_or_closed_rests_no_more() {
        let (_dir, mut store) = store();
        let back = register(&mut store, None, "back");
        let closed = register(&mut store, None, "closed");
        store.exit(back, None).unwrap();
        store.exit(closed, None).unwrap();
        let by = register(&mut store, None, "back");

        store.brought_back(back, by).unwrap();
        store.let_go(closed).unwrap();

        assert!(store.rested().unwrap().is_empty());
        assert_eq!(store.known(back).unwrap().brought_back_by, Some(by));
        assert_eq!(store.known(back).unwrap().rest, None);
    }

    #[test]
    fn a_terminal_is_kept_until_it_ends_and_one_interrupted_waits() {
        let (_dir, mut store) = store();
        let shell = TerminalSession {
            id: 1,
            name: "shell".into(),
            cwd: "/repo".into(),
            ..Default::default()
        };
        let nvim = TerminalSession {
            id: 2,
            name: "nvim".into(),
            cwd: "/repo".into(),
            program: TerminalProgram::Neovim,
            file: Some("/repo/a.rs".into()),
            ..Default::default()
        };
        let gone = TerminalSession {
            id: 3,
            ..shell.clone()
        };
        for terminal in [&shell, &nvim, &gone] {
            store
                .open_terminal(terminal, Some("gen-1".into()), 1)
                .unwrap();
        }

        store.interrupt_terminal(2).unwrap();
        store.end_terminal(3).unwrap();

        let running: Vec<_> = store
            .terminals()
            .unwrap()
            .into_iter()
            .map(|t| t.terminal.id)
            .collect();
        assert_eq!(running, [1]);
        let waiting = store.interrupted_terminals().unwrap();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].terminal, nvim);
        assert_eq!(waiting[0].generation.as_deref(), Some("gen-1"));
        store.reopened_terminal(2).unwrap();
        assert!(store.interrupted_terminals().unwrap().is_empty());
    }

    #[test]
    fn a_database_from_before_sessions_were_interrupted_reads_each_session_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite3");
        let id = SessionId::new();
        {
            let old = Connection::open(&path).unwrap();
            old.execute_batch(SCHEMA_1).unwrap();
            for step in &MIGRATIONS[..3] {
                old.execute_batch(step).unwrap();
            }
            old.pragma_update(None, "user_version", 4).unwrap();
            old.execute(
                "INSERT INTO sessions (id, token, agent, name, cwd, launch, terminal, readiness, started_ms, profile)
                 VALUES (?1, 'token', 'claude', 'old', '/repo', '{}', ?2, 'ready', 1, 'claude')",
                [id.to_string(), crate::sessions::hex(7)],
            )
            .unwrap();
        }

        let store = Store::open(&path).unwrap();

        store.ensure_current_schema().unwrap();
        let kept = store.known(id).unwrap();
        assert_eq!(
            (kept.terminal, kept.generation, kept.interrupted),
            (Some(7), None, false)
        );
        assert_eq!(
            (kept.model, kept.permissions),
            (None, AgentPermissions::Default)
        );
        assert!(store.terminals().unwrap().is_empty());
    }

    #[test]
    fn every_session_is_given_a_code_no_other_session_has() {
        let (_dir, mut store) = store();
        let ids: Vec<_> = (0..200)
            .map(|n| register(&mut store, None, &n.to_string()))
            .collect();

        let codes: std::collections::HashSet<_> = ids
            .iter()
            .map(|id| store.known(*id).unwrap().code)
            .collect();
        assert_eq!(codes.len(), ids.len());
    }

    #[test]
    fn a_session_keeps_its_code_through_renaming_and_ending() {
        let (_dir, mut store) = store();
        let id = register(&mut store, None, "first");
        let code = store.known(id).unwrap().code;

        store.rename(id, "second", true).unwrap();
        store.end(id).unwrap();

        assert_eq!(store.known(id).unwrap().code, code);
    }

    #[test]
    fn a_session_recorded_with_a_code_it_had_keeps_that_code() {
        let (_dir, mut store) = store();
        let old = register(&mut store, None, "old");
        let code = store.known(old).unwrap().code;
        store.interrupt(old).unwrap();

        let (by, _) = store
            .register(NewSession {
                code: Some(code.clone()),
                ..new(None, "old")
            })
            .unwrap();

        assert_eq!(store.known(by).unwrap().code, code);
    }

    #[test]
    fn a_code_is_never_drawn_again_once_given() {
        let (_dir, mut store) = store();
        let taken: SessionCode = "k7f3".parse().unwrap();
        let first = store
            .register(NewSession {
                code: Some(taken.clone()),
                ..new(None, "first")
            })
            .unwrap()
            .0;
        store.end(first).unwrap();

        let drawn = store.draw_code(|| taken.clone()).unwrap_err();

        assert_eq!(drawn.code, Code::Storage);
    }

    #[test]
    fn the_code_of_a_conversation_is_that_of_the_session_that_last_held_it() {
        let (_dir, mut store) = store();
        let older = register(&mut store, None, "older");
        store.learn_conversation(older, "conv").unwrap();
        let newer = register(&mut store, None, "newer");
        store.learn_conversation(newer, "conv").unwrap();

        assert_eq!(
            store.code_of_conversation("conv").unwrap(),
            Some(store.known(newer).unwrap().code)
        );
        assert_eq!(store.code_of_conversation("other").unwrap(), None);
    }

    #[test]
    fn a_session_is_found_by_its_code_as_the_record_that_stands_for_it_now() {
        let (_dir, mut store) = store();
        let old = register(&mut store, None, "old");
        let code = store.known(old).unwrap().code;
        store.interrupt(old).unwrap();
        let (by, _) = store
            .register(NewSession {
                code: Some(code.clone()),
                ..new(None, "old")
            })
            .unwrap();
        store.brought_back(old, by).unwrap();

        assert_eq!(store.by_code(&code).unwrap().map(|s| s.id), Some(by));
        assert_eq!(store.by_code(&"zzzz".parse().unwrap()).unwrap(), None);
    }

    #[test]
    fn a_database_from_before_codes_gives_every_session_one_and_a_brought_back_one_its_old_code() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("delegation/state.sqlite3");
        let (old, by, other) = {
            let mut store = Store::open(&path).unwrap();
            let old = register(&mut store, None, "old");
            store.interrupt(old).unwrap();
            let by = register(&mut store, None, "old");
            store.brought_back(old, by).unwrap();
            let other = register(&mut store, None, "other");
            store
                .connection
                .execute_batch(
                    "DROP TABLE local_issues; DROP TABLE timeline; DROP INDEX sessions_by_code; ALTER TABLE sessions DROP COLUMN code; PRAGMA user_version = 6;",
                )
                .unwrap();
            (old, by, other)
        };

        let store = Store::open(&path).unwrap();

        let code = |id| store.known(id).unwrap().code;
        assert_eq!(code(old), code(by));
        assert_ne!(code(old), code(other));
    }

    fn entry(at_ms: u64, id: &str) -> Entry {
        Entry {
            at_ms,
            ops: vec![tsumugi_model::timeline::Op::Remove { id: id.into() }],
        }
    }

    #[test]
    fn a_session_s_timeline_keeps_every_call_in_the_order_made() {
        let (_dir, mut store) = store();
        let one = register(&mut store, None, "one");
        let one = store.known(one).unwrap().code;
        let two = register(&mut store, None, "two");
        let two = store.known(two).unwrap().code;

        store.record_timeline(&one, &entry(2, "b")).unwrap();
        store.record_timeline(&two, &entry(1, "x")).unwrap();
        store.record_timeline(&one, &entry(1, "a")).unwrap();

        assert_eq!(
            store.timeline_of(&one).unwrap(),
            [entry(2, "b"), entry(1, "a")]
        );
        assert_eq!(store.timeline_of(&two).unwrap(), [entry(1, "x")]);
    }

    #[test]
    fn a_session_brought_back_goes_on_with_the_timeline_of_the_one_it_stands_for() {
        let (_dir, mut store) = store();
        let old = register(&mut store, None, "old");
        let code = store.known(old).unwrap().code;
        store.record_timeline(&code, &entry(1, "a")).unwrap();
        store.interrupt(old).unwrap();

        let (by, _) = store
            .register(NewSession {
                code: Some(code.clone()),
                ..new(None, "old")
            })
            .unwrap();
        store.brought_back(old, by).unwrap();

        let code = store.known(by).unwrap().code;
        assert_eq!(store.timeline_of(&code).unwrap(), [entry(1, "a")]);
    }
}

#[cfg(test)]
mod budget_tests;

#[cfg(test)]
mod catch_up_tests;

#[test]
fn slack_migrates_schema_51() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE bots(id TEXT PRIMARY KEY); PRAGMA user_version=51")
        .unwrap();
    migrate(&mut db).unwrap();
    assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);
    db.execute_batch(
        "SELECT * FROM slack_events; SELECT * FROM slack_members; SELECT * FROM slack_apps",
    )
    .unwrap();
}

#[test]
fn schema_52_gains_the_table_of_the_mcp_servers_of_bots() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE bots(id TEXT PRIMARY KEY); PRAGMA user_version=52")
        .unwrap();
    migrate(&mut db).unwrap();
    assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);
    db.execute_batch("SELECT bot, server FROM bot_mcp_servers")
        .unwrap();
}
