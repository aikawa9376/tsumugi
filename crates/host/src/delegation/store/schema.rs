use super::*;

pub(super) const SCHEMA_VERSION: i64 = 62;

/// The tables as the first schema made them; a new database is made by it
/// and then by every step in `MIGRATIONS`, so it ends as one carried forward.
pub(super) const SCHEMA: &str = "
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

pub(super) const MIGRATIONS: &[&str] = &[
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

/// Creates a database in one transaction or upgrades an existing one a step
/// at a time, each step whole or not at all.
pub(super) fn migrate(connection: &mut Connection) -> Result<()> {
    if schema(connection)? == SCHEMA_VERSION {
        return Ok(());
    }
    let mut transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Other openers need only the finished schema. Releasing the writer
    // between steps on first creation makes them contend for every step.
    let mut version = schema(&transaction)?;
    let creating = version == 0;
    loop {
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
        } else if version == 61 {
            transaction.execute_batch(layout_templates::SCHEMA)?;
        } else if version == 60 {
            let needs_name_given = transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('terminals'))
                    AND NOT EXISTS(SELECT 1 FROM pragma_table_info('terminals') WHERE name='name_given')",
                [],
                |row| row.get::<_, bool>(0),
            )?;
            if needs_name_given {
                transaction.execute_batch(
                    "ALTER TABLE terminals ADD COLUMN name_given INTEGER NOT NULL DEFAULT 0;",
                )?;
            }
        } else if version == 59 {
            let needs_floating = transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('terminals'))
                    AND NOT EXISTS(SELECT 1 FROM pragma_table_info('terminals') WHERE name='floating')",
                [],
                |row| row.get::<_, bool>(0),
            )?;
            if needs_floating {
                transaction.execute_batch(
                    "ALTER TABLE terminals ADD COLUMN floating INTEGER NOT NULL DEFAULT 0;",
                )?;
            }
        } else if version == 58 {
            transaction.execute_batch(auto_nudge::SCHEMA)?;
        } else if version == 57 {
            migrate_issue_times(&transaction)?;
        } else if version == 56 {
            let needs_picture = transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('bots'))
                    AND NOT EXISTS(SELECT 1 FROM pragma_table_info('bots') WHERE name='picture')",
                [],
                |row| row.get::<_, bool>(0),
            )?;
            if needs_picture {
                transaction.execute_batch("ALTER TABLE bots ADD COLUMN picture TEXT;")?;
            }
        } else if version == 55 {
            let needs_order = transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('timeline') WHERE name='ops')
                    AND NOT EXISTS(SELECT 1 FROM pragma_table_info('timeline') WHERE name='step_order')",
                [],
                |row| row.get::<_, bool>(0),
            )?;
            if needs_order {
                transaction.execute_batch("ALTER TABLE timeline ADD COLUMN step_order TEXT;")?;
            }
        } else if version == 54 {
            reports::migrate_awaited(&transaction)?;
        } else if version == 53 {
            transaction.execute_batch("CREATE TABLE IF NOT EXISTS dismissed_reply_waits (session TEXT PRIMARY KEY, conversation TEXT NOT NULL, turn_key TEXT NOT NULL);")?;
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
        version += 1;
        if creating && version < SCHEMA_VERSION {
            continue;
        }
        transaction.pragma_update(None, "user_version", version)?;
        transaction.commit()?;
        if version == SCHEMA_VERSION {
            return Ok(());
        }
        transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Another opener may have migrated further while this one waited.
        version = schema(&transaction)?;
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

/// When an issue was saved, last edited and came to its state. Triggers keep
/// the times, so that no write of an issue can leave them behind. What Catch
/// Up still remembers fills in those of the issues there already are.
fn migrate_issue_times(db: &Connection) -> Result<()> {
    // A database that holds only what an old step made has no issues.
    let holds_issues = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('local_issues'))
             AND EXISTS(SELECT 1 FROM pragma_table_info('catch_up_events'))",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !holds_issues {
        return Ok(());
    }
    for column in ["created_ms", "edited_ms", "state_ms"] {
        let present = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('local_issues') WHERE name = ?1)",
            [column],
            |row| row.get::<_, bool>(0),
        )?;
        if !present {
            db.execute_batch(&format!(
                "ALTER TABLE local_issues ADD COLUMN {column} INTEGER;"
            ))?;
        }
    }
    db.execute_batch(
        "UPDATE local_issues SET
             created_ms = COALESCE(created_ms, (SELECT MIN(at_ms) FROM catch_up_events
                 WHERE subject = local_issues.id AND kind = 'issue_created')),
             state_ms = COALESCE(state_ms, (SELECT MAX(at_ms) FROM catch_up_events
                 WHERE subject = local_issues.id
                     AND kind IN ('task_completed', 'task_failed')
                     AND state = local_issues.state));
         CREATE TRIGGER IF NOT EXISTS local_issues_created AFTER INSERT ON local_issues
         BEGIN
             UPDATE local_issues
             SET created_ms = CAST(unixepoch('subsec') * 1000 AS INTEGER),
                 state_ms = CAST(unixepoch('subsec') * 1000 AS INTEGER)
             WHERE id = NEW.id;
         END;
         CREATE TRIGGER IF NOT EXISTS local_issues_edited AFTER UPDATE OF title, body ON local_issues
         WHEN OLD.title <> NEW.title OR OLD.body <> NEW.body
         BEGIN
             UPDATE local_issues
             SET edited_ms = CAST(unixepoch('subsec') * 1000 AS INTEGER)
             WHERE id = NEW.id;
         END;
         CREATE TRIGGER IF NOT EXISTS local_issues_moved AFTER UPDATE OF state ON local_issues
         WHEN OLD.state <> NEW.state
         BEGIN
             UPDATE local_issues
             SET state_ms = CAST(unixepoch('subsec') * 1000 AS INTEGER)
             WHERE id = NEW.id;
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

/// Gives every session recorded before codes were its own, the one brought
/// back taking the code of the one it was brought back for.
pub(super) fn fill_codes(connection: &mut Connection) -> Result<()> {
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

/// The schema version the database is at, refusing one a newer tsumugi wrote.
pub(super) fn schema(connection: &Connection) -> Result<i64> {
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
