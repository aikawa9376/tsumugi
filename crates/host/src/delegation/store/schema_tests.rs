use super::super::app::with_store;
use super::schema::{MIGRATIONS, SCHEMA};
use super::tests::{bodies, fresh_store as store, new, register};
use super::*;

#[test]
fn a_failed_creation_leaves_no_partial_schema_for_the_next_opener() {
    let mut db = Connection::open_in_memory().unwrap();
    // A view passes the initial check for tables but conflicts with a later step.
    db.execute_batch("CREATE VIEW timeline AS SELECT 1")
        .unwrap();
    assert!(migrate(&mut db).is_err());
    assert_eq!(schema(&db).unwrap(), 0);
    db.execute_batch("DROP VIEW timeline").unwrap();
    migrate(&mut db).unwrap();
    assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);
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
fn a_bot_from_before_the_setting_reads_no_other_project_and_a_replayed_step_keeps_what_was_set() {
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

#[test]
fn slack_migrates_schema_51() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE bots(id TEXT PRIMARY KEY); CREATE TABLE sessions(id TEXT PRIMARY KEY, ended INTEGER); PRAGMA user_version=51")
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
    db.execute_batch("CREATE TABLE bots(id TEXT PRIMARY KEY); CREATE TABLE sessions(id TEXT PRIMARY KEY, ended INTEGER); PRAGMA user_version=52")
        .unwrap();
    migrate(&mut db).unwrap();
    assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);
    db.execute_batch("SELECT bot, server FROM bot_mcp_servers")
        .unwrap();
}

#[test]
fn dismissed_reply_waits_survive_reopening_and_leave_with_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite3");
    let store = Store::open(&path).unwrap();
    store
        .connection
        .execute_batch("DROP TABLE dismissed_reply_waits; PRAGMA user_version=53")
        .unwrap();
    drop(store);
    let mut store = Store::open(&path).unwrap();
    store.dismiss_reply_wait("a", "chat", "first").unwrap();
    store.dismiss_reply_wait("a", "chat", "next").unwrap();
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        store.dismissed_reply_wait("a", "chat").unwrap().as_deref(),
        Some("next")
    );
    assert_eq!(store.dismissed_reply_wait("a", "other").unwrap(), None);
    store.forget_reply_wait("a").unwrap();
    assert_eq!(store.dismissed_reply_wait("a", "chat").unwrap(), None);
}

#[test]
fn schema_55_keeps_existing_timeline_entries_without_an_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite3");
    let store = Store::open(&path).unwrap();
    store
        .connection
        .execute_batch(
            "ALTER TABLE timeline DROP COLUMN step_order;
             INSERT INTO timeline (code, at_ms, ops) VALUES ('abcd', 7, '[]');
             PRAGMA user_version = 55;",
        )
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(schema(&store.connection).unwrap(), SCHEMA_VERSION);
    let entries = store.timeline_of(&"abcd".parse().unwrap()).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].at_ms, 7);
    assert_eq!(entries[0].order, None);
}

#[test]
fn a_database_of_schema_57_gains_the_times_of_its_issues_that_catch_up_remembers() {
    let mut db = Connection::open_in_memory().unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    migrate(&mut db).unwrap();
    db.execute_batch(
        "DROP TRIGGER local_issues_created;
         DROP TRIGGER local_issues_edited;
         DROP TRIGGER local_issues_moved;
         ALTER TABLE local_issues DROP COLUMN created_ms;
         ALTER TABLE local_issues DROP COLUMN edited_ms;
         ALTER TABLE local_issues DROP COLUMN state_ms;
         INSERT INTO local_issues (id, dir, title, body, state) VALUES
             ('old', '/r', 'Old', '', 'done'),
             ('done', '/r', 'Done', '', 'done'),
             ('again', '/r', 'Again', '', 'open');
         DELETE FROM catch_up_events;
         INSERT INTO catch_up_events (kind, at_ms, subject, title, state) VALUES
             ('issue_created', 10, 'done', 'Done', 'open'),
             ('task_failed', 20, 'done', 'Done', 'failed'),
             ('task_completed', 30, 'done', 'Done', 'done'),
             ('issue_created', 11, 'again', 'Again', 'open'),
             ('task_completed', 40, 'again', 'Again', 'done');
         PRAGMA user_version = 57;",
    )
    .unwrap();

    migrate(&mut db).unwrap();

    let times = |id: &str| -> (Option<i64>, Option<i64>, Option<i64>) {
        db.query_row(
            "SELECT created_ms, edited_ms, state_ms FROM local_issues WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
    };
    assert_eq!(times("old"), (None, None, None));
    assert_eq!(times("done"), (Some(10), None, Some(30)));
    // Its last outcome is not the state it is in now.
    assert_eq!(times("again"), (Some(11), None, None));

    db.execute("UPDATE local_issues SET state = 'done'", [])
        .unwrap();
    assert_eq!(times("done").2, Some(30), "it was done already");
    assert!(times("again").2 > Some(40));
    db.execute("UPDATE local_issues SET title = 'Old', body = ''", [])
        .unwrap();
    assert_eq!(times("old").1, None, "nothing of it changed");
    assert!(times("done").1.is_some());
    db.execute(
        "INSERT INTO local_issues (id, dir, title, body, state) VALUES ('new', '/r', 'New', '', 'open')",
        [],
    )
    .unwrap();
    let new = times("new");
    assert!(new.0.is_some() && new.0 == new.2 && new.1.is_none());
    assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);
}

#[test]
fn auto_nudge_on_fresh_and_upgraded_stores_survives_restart_and_stops_once() {
    use tsumugi_model::timeline::{Entry, Op};
    for upgrade in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite3");
        let mut db = Store::open(&path).unwrap();
        if upgrade {
            db.connection
                .execute_batch("DROP TABLE auto_nudge; PRAGMA user_version=58")
                .unwrap();
            drop(db);
            db = Store::open(&path).unwrap();
        }
        let id = register(&mut db, None, "task");
        let code = db.known(id).unwrap().code;
        let s = tsumugi_model::Session {
            delegation: Some(id),
            code: Some(code.clone()),
            id: "live".into(),
            ..Default::default()
        };
        db.record_timeline(
            &code,
            &Entry {
                order: None,
                at_ms: 1,
                ops: vec![Op::Add {
                    id: "a".into(),
                    parent: None,
                    title: "a".into(),
                    weight: None,
                    status: None,
                    progress: None,
                    description: None,
                    note: None,
                }],
            },
        )
        .unwrap();
        let beat = |db: &mut Store, now| db.auto_nudges(std::slice::from_ref(&s), now).unwrap();
        assert!(beat(&mut db, 0).is_empty());
        db.set_auto_nudge(id, true, 1, 1).unwrap();
        beat(&mut db, 1);
        beat(&mut db, 60000);
        assert!(bodies(&mut db, id).is_empty());
        beat(&mut db, 60001);
        beat(&mut db, 130000);
        let sent = bodies(&mut db, id);
        assert_eq!(sent.len(), 1);
        assert!(sent[0].contains("1/1"));
        drop(db);
        let mut db = Store::open(&path).unwrap();
        assert_eq!(beat(&mut db, 140000)[0].1.unwrap().consecutive_nudges, 1);
        assert!(beat(&mut db, 200000)[0].1.is_none());
        assert!(beat(&mut db, 260000).is_empty());
        assert!(bodies(&mut db, id).is_empty());
    }
}

#[test]
fn floating_survives_restart_and_interruption_and_old_shells_start_docked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite3");
    let mut db = Store::open(&path).unwrap();
    let shell = TerminalSession {
        id: 1,
        floating: true,
        ..Default::default()
    };
    db.open_terminal(&shell, None, 1).unwrap();
    db.connection
        .execute_batch("ALTER TABLE terminals DROP COLUMN floating; PRAGMA user_version=59")
        .unwrap();
    drop(db);
    let mut db = Store::open(&path).unwrap();
    assert!(!db.terminals().unwrap()[0].terminal.floating);
    db.set_terminal_floating(1, true).unwrap();
    db.open_terminal(&TerminalSession { id: 2, ..shell }, None, 2)
        .unwrap();
    db.connection
        .execute_batch("PRAGMA user_version=59")
        .unwrap();
    drop(db);
    let mut db = Store::open(&path).unwrap();
    assert!(db.terminals().unwrap().iter().all(|t| t.terminal.floating));
    db.set_terminal_floating(2, false).unwrap();
    db.interrupt_terminal(1).unwrap();
    assert!(db.interrupted_terminals().unwrap()[0].terminal.floating);
    assert!(!db.terminals().unwrap()[0].terminal.floating);
}

#[test]
fn terminal_names_migrate_from_60_and_clearing_keeps_the_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite3");
    let mut db = Store::open(&path).unwrap();
    db.open_terminal(
        &TerminalSession {
            id: 1,
            ..Default::default()
        },
        None,
        1,
    )
    .unwrap();
    db.connection
        .execute_batch("ALTER TABLE terminals DROP COLUMN name_given; PRAGMA user_version=60")
        .unwrap();
    drop(db);
    let mut db = Store::open(&path).unwrap();
    assert!(!db.terminals().unwrap()[0].terminal.name_given);
    db.set_terminal_name(1, Some("build")).unwrap();
    db.connection
        .execute_batch("PRAGMA user_version=60")
        .unwrap();
    drop(db);
    let mut db = Store::open(&path).unwrap();
    assert!(db.terminals().unwrap()[0].terminal.name_given);
    db.set_terminal_name(1, None).unwrap();
    db.interrupt_terminal(1).unwrap();
    let kept = &db.interrupted_terminals().unwrap()[0].terminal;
    assert!(!kept.name_given);
    assert_eq!(kept.name, "build");
}
