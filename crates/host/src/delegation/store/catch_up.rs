use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Instant;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use tsumugi_model::catch_up::{
    Acknowledged, Boundary, Event, EventKind, Group, Issue, PreviousReply, Project, Pull,
    PullFreshness, Question, QuestionKind, Session, Snapshot,
};
use tsumugi_model::github::{LinkedPull, PullKey, PullStage};
use tsumugi_model::time::now_ms;
use tsumugi_model::{LocalIssueState, State};
use tsumugi_protocol::TreeWork;

use super::{Code, Error, Result, Store};
use crate::catch_up::SessionFailure;

pub(super) const RETAINED: i64 = 512;

// Delayed replies can be compared only within the process that started them.
static OBSERVER: LazyLock<(String, Instant)> =
    LazyLock::new(|| (tsumugi_model::SessionId::new().to_string(), Instant::now()));

fn observation_order(started: Instant) -> i64 {
    let (_, origin) = *OBSERVER;
    let nanos =
        |duration: std::time::Duration| i64::try_from(duration.as_nanos()).unwrap_or(i64::MAX);
    if started >= origin {
        nanos(started.duration_since(origin))
    } else {
        -nanos(origin.duration_since(started))
    }
}

fn integer(value: u64) -> Result<i64> {
    i64::try_from(value).map_err(Error::storage)
}

fn unsigned(value: i64) -> Result<u64> {
    u64::try_from(value).map_err(Error::storage)
}

pub(super) fn migrate_confirmation_time(db: &Connection) -> Result<()> {
    let exists = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('catch_up_checkpoint') WHERE name = 'acknowledged_at_ms')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !exists {
        db.execute_batch("ALTER TABLE catch_up_checkpoint ADD COLUMN acknowledged_at_ms INTEGER;")?;
    }
    Ok(())
}

pub(super) fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch(&format!(
        "
        CREATE TABLE IF NOT EXISTS catch_up_checkpoint (
            singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
            coverage_ms INTEGER NOT NULL,
            acknowledged INTEGER NOT NULL DEFAULT 0,
            through INTEGER NOT NULL DEFAULT 0,
            lost_through INTEGER NOT NULL DEFAULT 0,
            lost_at_ms INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS catch_up_events (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            kind TEXT NOT NULL,
            at_ms INTEGER NOT NULL,
            subject TEXT NOT NULL,
            title TEXT NOT NULL,
            project TEXT,
            project_name TEXT,
            dir TEXT,
            number INTEGER,
            state TEXT,
            url TEXT
        );
        CREATE TABLE IF NOT EXISTS catch_up_pulls (
            repository TEXT NOT NULL,
            number INTEGER NOT NULL,
            stage TEXT NOT NULL,
            observer TEXT,
            observation_order INTEGER,
            observed_ms INTEGER,
            failed_ms INTEGER,
            PRIMARY KEY (repository, number)
        );
        CREATE TRIGGER IF NOT EXISTS catch_up_retain AFTER INSERT ON catch_up_events
        BEGIN
            UPDATE catch_up_checkpoint SET through = NEW.seq WHERE singleton = 1;
            UPDATE catch_up_checkpoint
            SET (lost_through, lost_at_ms) = (
                SELECT seq, at_ms FROM catch_up_events ORDER BY seq DESC LIMIT 1 OFFSET {RETAINED}
            )
            WHERE singleton = 1 AND (SELECT COUNT(*) FROM catch_up_events) > {RETAINED};
            DELETE FROM catch_up_events
            WHERE seq <= (SELECT lost_through FROM catch_up_checkpoint WHERE singleton = 1);
        END;
        CREATE TRIGGER IF NOT EXISTS catch_up_task_outcome AFTER UPDATE OF state ON local_issues
        WHEN OLD.state <> NEW.state AND NEW.state IN ('done', 'failed')
        BEGIN
            INSERT INTO catch_up_events (kind, at_ms, subject, title, project, project_name, dir, number, state)
            SELECT CASE NEW.state WHEN 'done' THEN 'task_completed' ELSE 'task_failed' END,
                   CAST(unixepoch('subsec') * 1000 AS INTEGER),
                   NEW.id, NEW.title, tp.project, p.name, NEW.dir, NEW.seq, NEW.state
              FROM task_projects tp LEFT JOIN projects p ON p.id = tp.project
             WHERE tp.issue = NEW.id;
        END;
        "
    ))?;
    let first = db.execute(
        "INSERT OR IGNORE INTO catch_up_checkpoint (singleton, coverage_ms) VALUES (1, ?1)",
        [integer(now_ms())?],
    )?;
    if first == 1 {
        // A retained stage can establish a baseline, even when its observation time is unknown.
        db.execute(
            "INSERT OR IGNORE INTO catch_up_pulls (repository, number, stage)
             SELECT lower(lp.repository), lp.number, lp.stage
               FROM linked_pulls lp JOIN local_issues i ON i.id = lp.issue
              WHERE lp.stage <> 'null'
              ORDER BY lp.stale, i.seq",
            [],
        )?;
    }
    Ok(())
}

pub(super) fn issue_created(db: &Connection, id: &str) -> Result<()> {
    db.execute(
        "INSERT INTO catch_up_events (kind, at_ms, subject, title, project, project_name, dir, number, state)
         SELECT 'issue_created', ?2, i.id, i.title, tp.project, p.name, i.dir, i.seq, i.state
           FROM local_issues i LEFT JOIN task_projects tp ON tp.issue = i.id
                LEFT JOIN projects p ON p.id = tp.project
          WHERE i.id = ?1",
        params![id, integer(now_ms())?],
    )?;
    Ok(())
}

pub(super) fn observe_pull(
    db: &Connection,
    key: &PullKey,
    read: Option<&LinkedPull>,
    started: Instant,
    finished_ms: u64,
) -> Result<bool> {
    let number = integer(key.number)?;
    let order = observation_order(started);
    let (observer, _) = &*OBSERVER;
    let finished_ms = integer(finished_ms)?;
    let Some((project, name, dir)) = db
        .query_row(
            "SELECT tp.project, p.name, lp.primary_path
           FROM linked_pulls lp JOIN local_issues i ON i.id = lp.issue
                LEFT JOIN task_projects tp ON tp.issue = i.id
                LEFT JOIN projects p ON p.id = tp.project
          WHERE lp.repository = ?1 COLLATE NOCASE AND lp.number = ?2
          ORDER BY tp.project IS NULL, i.seq LIMIT 1",
            params![key.repository, number],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?
    else {
        return Ok(false);
    };
    let repository = key.repository.to_ascii_lowercase();
    let previous: Option<(String, Option<i64>)> = db
        .query_row(
            "SELECT stage, CASE WHEN observer = ?3 THEN observation_order END
             FROM catch_up_pulls WHERE repository = ?1 AND number = ?2",
            params![repository, number, observer],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if previous
        .as_ref()
        .and_then(|(_, previous_order)| *previous_order)
        .is_some_and(|previous_order| previous_order > order)
    {
        return Ok(false);
    }
    let Some((read, stage)) =
        read.and_then(|read| Some((read, read.stage?)))
            .filter(|(read, _)| {
                !read.stale
                    && tsumugi_vcs::github::pull_key_from_url(&read.url)
                        .ok()
                        .is_some_and(|key| {
                            key.repository == repository && key.number == read.key.number
                        })
                    && read.key.number == key.number
            })
    else {
        let changed = db.execute(
            "UPDATE linked_pulls SET stale = 1
             WHERE repository = ?1 COLLATE NOCASE AND number = ?2 AND stale = 0",
            params![repository, number],
        )?;
        db.execute(
            "INSERT INTO catch_up_pulls (repository, number, stage, observer, observation_order, failed_ms)
             VALUES (?1, ?2, 'null', ?3, ?4, ?5)
             ON CONFLICT (repository, number) DO UPDATE SET observer = excluded.observer,
                 observation_order = excluded.observation_order, failed_ms = excluded.failed_ms",
            params![repository, number, observer, order, finished_ms],
        )?;
        return Ok(changed != 0);
    };
    let stage_json = serde_json::to_string(&stage).map_err(Error::storage)?;
    let changed = db.execute(
        "UPDATE linked_pulls SET title = ?3, url = ?4, stage = ?5, stale = 0
         WHERE repository = ?1 COLLATE NOCASE AND number = ?2
           AND (title IS NOT ?3 OR url IS NOT ?4 OR stage IS NOT ?5 OR stale != 0)",
        params![repository, number, read.title, read.url, stage_json],
    )?;
    db.execute(
        "INSERT INTO catch_up_pulls (repository, number, stage, observer, observation_order, observed_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (repository, number) DO UPDATE SET stage = excluded.stage,
             observer = excluded.observer, observation_order = excluded.observation_order,
             observed_ms = excluded.observed_ms, failed_ms = NULL",
        params![repository, number, stage_json, observer, order, finished_ms],
    )?;
    let ready = |stage| matches!(stage, PullStage::Open | PullStage::ReviewRequested);
    let was_ready = previous
        .as_ref()
        .and_then(|(stage, _)| serde_json::from_str::<PullStage>(stage).ok())
        .is_some_and(ready);
    if ready(stage) && !was_ready {
        db.execute(
            "INSERT INTO catch_up_events (kind, at_ms, subject, title, project, project_name, dir, number, state, url)
             VALUES ('pull_ready', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![finished_ms, repository, read.title, project, name, dir, number, stage_json, read.url],
        )?;
    }
    Ok(changed != 0)
}

impl Store {
    pub(crate) fn ack_catch_up(&mut self, through: u64) -> Result<Acknowledged> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let upper: i64 = tx.query_row(
            "SELECT through FROM catch_up_checkpoint WHERE singleton = 1",
            [],
            |row| row.get(0),
        )?;
        if through > unsigned(upper)? {
            return Err(Error::new(
                Code::Invalid,
                "The Catch Up boundary is ahead of the host's activity",
            ));
        }
        let checkpoint: i64 = tx.query_row(
            "UPDATE catch_up_checkpoint
             SET acknowledged_at_ms = CASE WHEN ?1 > acknowledged THEN ?2 ELSE acknowledged_at_ms END,
                 acknowledged = max(acknowledged, ?1)
             WHERE singleton = 1 RETURNING acknowledged",
            params![integer(through)?, integer(now_ms())?],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(Acknowledged {
            checkpoint: unsigned(checkpoint)?,
            through: unsigned(upper)?,
        })
    }

    pub(crate) fn read_catch_up(&mut self, work: &TreeWork) -> Result<Snapshot> {
        self.read_with_replies(work, Vec::new())
    }

    pub(crate) fn read_with_replies(
        &mut self,
        work: &TreeWork,
        replies: Vec<(String, PreviousReply)>,
    ) -> Result<Snapshot> {
        if let Some(error) = &work.failing {
            return Err(Error::new(
                Code::Storage,
                format!("Cannot read live sessions: {error}"),
            ));
        }
        if work.listed.is_none() {
            return Err(Error::new(
                Code::Storage,
                "The work host has not listed live sessions yet",
            ));
        }
        let tx = self
            .connection
            .transaction_with_behavior(if replies.is_empty() {
                TransactionBehavior::Deferred
            } else {
                TransactionBehavior::Immediate
            })?;
        // The transcript is only consulted on demand. Give a newly seen reply
        // a boundary even when there is nothing else to acknowledge.
        let mut unread = Vec::new();
        for (project, reply) in replies {
            let at = integer(reply.at_ms)?;
            let seen: Option<bool> = tx.query_row(
                "SELECT CASE WHEN acknowledged_at_ms >= ?2 THEN 1 ELSE
                         (SELECT seq <= acknowledged FROM catch_up_events
                          WHERE kind = 'home_reply' AND subject = ?1 AND at_ms = ?2)
                        END
                   FROM catch_up_checkpoint WHERE singleton = 1",
                params![reply.code.as_str(), at],
                |row| row.get(0),
            )?;
            if seen == Some(true) {
                continue;
            }
            if seen.is_none() {
                tx.execute(
                    "INSERT INTO catch_up_events (kind, at_ms, subject, title, project)
                     VALUES ('home_reply', ?1, ?2, '', ?3)",
                    params![at, reply.code.as_str(), project],
                )?;
            }
            unread.push((project, reply));
        }
        let (checkpoint, through, coverage_started_at_ms, lost_sequence, lost_at_ms, acknowledged_at_ms): (
            i64,
            i64,
            i64,
            i64,
            i64,
            Option<i64>,
        ) = tx.query_row(
            "SELECT acknowledged, through, coverage_ms, lost_through, lost_at_ms, acknowledged_at_ms
             FROM catch_up_checkpoint WHERE singleton = 1",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )?;
        let projects = Projects::read(&tx)?;
        let mut groups = BTreeMap::new();
        for ws in &work.tree().workspaces {
            for session in ws.sessions() {
                let Some(kind) = question(session, work) else {
                    continue;
                };
                let id = projects.session(session, &ws.root);
                group(&mut groups, projects.label(id, None))
                    .questions
                    .push(Question {
                        session: session.id.clone(),
                        name: session.name.clone(),
                        kind,
                    });
            }
        }
        for report in super::reports::unread(&tx, through)? {
            group(&mut groups, projects.label(report.project.as_deref(), None))
                .reports
                .push(report);
        }
        for (project, reply) in unread {
            group(&mut groups, projects.label(Some(&project), None))
                .previous_replies
                .push(reply);
        }
        for lesson in super::lessons::pending(&tx)? {
            group(&mut groups, projects.label(lesson.project.as_deref(), None))
                .lessons
                .push(lesson);
        }
        for held in work.held_starts.iter().filter(|held| !held.paused) {
            let project = held.issue.as_deref().map_or_else(
                || {
                    let opener = held.opener.as_deref()?;
                    let (root, session) = work.tree().workspaces.iter().find_map(|ws| {
                        let session = ws.sessions().find(|session| session.id == opener)?;
                        Some((&ws.root, session))
                    })?;
                    Some(projects.session(session, root)?.to_owned())
                },
                |issue| {
                    tx.query_row(
                        "SELECT project FROM task_projects WHERE issue = ?1",
                        [issue],
                        |row| row.get(0),
                    )
                    .ok()
                },
            );
            group(&mut groups, projects.label(project.as_deref(), None))
                .questions
                .push(Question {
                    session: held.id.clone(),
                    name: held.name.clone(),
                    kind: QuestionKind::Dialog {
                        wait: tsumugi_model::Wait::Input,
                    },
                });
        }
        let mut query = tx.prepare(
            "SELECT e.seq, e.at_ms, e.kind, e.subject, e.title, e.project, e.project_name, e.dir,
                    e.number, e.state, e.url, i.state, cp.stage, cp.observed_ms, cp.failed_ms,
                    tr.source, tr.mode, tr.subject, tr.url, tr.items, tr.succeeded, tr.summary,
                    CASE e.kind WHEN 'session_failed' THEN (SELECT code FROM sessions
                        WHERE terminal = e.subject ORDER BY rowid DESC LIMIT 1) END
               FROM catch_up_events e LEFT JOIN local_issues i ON e.subject = i.id AND e.number = i.seq
                    LEFT JOIN catch_up_pulls cp ON e.kind = 'pull_ready'
                        AND e.subject = cp.repository AND e.number = cp.number
                    LEFT JOIN trigger_runs tr ON e.subject = tr.issue
              WHERE e.seq > ?1 AND e.seq <= ?2 AND e.kind NOT IN ('report', 'home_reply') ORDER BY e.seq DESC",
        )?;
        let mut rows = query.query(params![checkpoint, through])?;
        while let Some(row) = rows.next()? {
            let project: Option<String> = row.get(5)?;
            let name = row.get(6)?;
            let dir: Option<String> = row.get(7)?;
            let id = project.as_deref().or_else(|| {
                dir.as_deref()
                    .and_then(|d| projects.repository(Path::new(d)))
            });
            let group = group(&mut groups, projects.label(id, name));
            group.events.push(read_event(row, work)?);
        }
        drop(rows);
        drop(query);
        tx.commit()?;
        Ok(Snapshot {
            checkpoint: unsigned(checkpoint)?,
            through: unsigned(through)?,
            coverage_started_at_ms: unsigned(coverage_started_at_ms)?,
            acknowledged_at_ms: acknowledged_at_ms.map(unsigned).transpose()?,
            snapshot_at_ms: Some(now_ms()),
            lost_through: (lost_sequence > checkpoint).then_some(Boundary {
                sequence: unsigned(lost_sequence)?,
                at_ms: unsigned(lost_at_ms)?,
            }),
            projects: groups.into_values().collect(),
        })
    }

    pub(crate) fn record_catch_up_failures(&mut self, failures: &[SessionFailure]) -> Result<()> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let projects = Projects::read(&tx)?;
        for SessionFailure {
            session,
            workspace,
            at_ms,
        } in failures
        {
            if projects.is_leader(session) {
                continue;
            }
            let project = projects.session(session, workspace);
            let name = project.and_then(|id| projects.names.get(id));
            tx.execute(
                "INSERT INTO catch_up_events (kind, at_ms, subject, title, project, project_name)
                 VALUES ('session_failed', ?1, ?2, ?3, ?4, ?5)",
                params![integer(*at_ms)?, session.id, session.name, project, name],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

fn question(session: &tsumugi_model::Session, work: &TreeWork) -> Option<QuestionKind> {
    if session.rest.is_some() {
        return None;
    }
    match &session.state {
        State::Waiting(wait) => Some(QuestionKind::Dialog { wait: wait.clone() }),
        State::Done
            if !session.is_worker()
                && work
                    .replies
                    .as_ref()
                    .is_some_and(|r| r.contains(&session.id)) =>
        {
            Some(QuestionKind::Reply)
        }
        _ => None,
    }
}

fn group(groups: &mut BTreeMap<Option<String>, Group>, project: Option<Project>) -> &mut Group {
    groups
        .entry(project.as_ref().map(|p| p.id.clone()))
        .or_insert_with(|| Group {
            project,
            questions: Vec::new(),
            reports: Vec::new(),
            previous_replies: Vec::new(),
            lessons: Vec::new(),
            events: Vec::new(),
        })
}

/// The one project whose repository holds `dir`.
pub(super) fn project_of(db: &Connection, dir: &Path) -> Result<Option<String>> {
    Ok(Projects::read(db)?.repository(dir).map(str::to_owned))
}

fn read_event(row: &rusqlite::Row<'_>, work: &TreeWork) -> Result<Event> {
    let kind: String = row.get(2)?;
    let subject: String = row.get(3)?;
    let title = row.get(4)?;
    let mut event = Event {
        sequence: unsigned(row.get(0)?)?,
        at_ms: unsigned(row.get(1)?)?,
        kind: match kind.as_str() {
            "issue_created" => EventKind::IssueCreated,
            "task_completed" => EventKind::TaskCompleted,
            "task_failed" => EventKind::TaskFailed,
            "session_failed" => EventKind::SessionFailed,
            "pull_ready" => EventKind::PullReady,
            _ => {
                return Err(Error::storage(format!(
                    "Unknown Catch Up event kind: {kind}"
                )));
            }
        },
        issue: None,
        session: None,
        pull: None,
        trigger: None,
    };
    match event.kind {
        EventKind::IssueCreated | EventKind::TaskCompleted | EventKind::TaskFailed => {
            let state = |word: String| {
                LocalIssueState::parse(&word)
                    .ok_or_else(|| Error::storage(format!("Unknown local issue state: {word}")))
            };
            event.issue = Some(Issue {
                id: subject,
                title,
                number: unsigned(row.get(8)?)?,
                project_task: row.get::<_, Option<String>>(5)?.is_some(),
                state_at_event: state(row.get(9)?)?,
                current_state: row.get::<_, Option<String>>(11)?.map(state).transpose()?,
            });
            event.trigger = super::triggers::read_run(row, 15)?;
            // The report is of how the task ended, not of its being queued.
            if event.kind == EventKind::IssueCreated
                && let Some(run) = &mut event.trigger
            {
                run.report = None;
            }
        }
        EventKind::SessionFailed => {
            let current_state = work
                .tree()
                .find(&subject)
                .and_then(|(_, _, session)| session.rest.is_none().then(|| session.state.clone()));
            event.session = Some(Session {
                id: subject,
                name: title,
                current_state,
                code: row
                    .get::<_, Option<String>>(22)?
                    .and_then(|code| code.parse().ok()),
            });
        }
        EventKind::PullReady => {
            let observed = row.get::<_, Option<i64>>(13)?.map(unsigned).transpose()?;
            let failed = row.get::<_, Option<i64>>(14)?.map(unsigned).transpose()?;
            let freshness = match (failed, observed) {
                (Some(at_ms), last_success_at_ms) => PullFreshness::Failed {
                    at_ms,
                    last_success_at_ms,
                },
                (_, Some(at_ms)) => PullFreshness::Observed { at_ms },
                _ => PullFreshness::Unobserved,
            };
            let stage_at_event: String = row.get(9)?;
            let current_stage: Option<String> = row.get(12)?;
            event.pull = Some(Pull {
                key: PullKey {
                    repository: subject,
                    number: unsigned(row.get(8)?)?,
                },
                title,
                url: row.get(10)?,
                stage_at_event: serde_json::from_str(&stage_at_event).map_err(Error::storage)?,
                current_stage: current_stage
                    .map(|stage| serde_json::from_str(&stage))
                    .transpose()
                    .map_err(Error::storage)?
                    .flatten(),
                freshness,
            });
        }
    }
    Ok(event)
}

struct Projects {
    names: BTreeMap<String, String>,
    bots: BTreeMap<String, String>,
    repositories: Vec<(PathBuf, String)>,
    tasks: Vec<Task>,
}

struct Task {
    project: String,
    dir: PathBuf,
    leader: Option<tsumugi_model::SessionId>,
}

impl Projects {
    fn read(db: &Connection) -> Result<Self> {
        let mut query = db.prepare("SELECT id, name FROM projects")?;
        let names = query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut query = db.prepare("SELECT id, project FROM bots")?;
        let bots = query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut query =
            db.prepare("SELECT path, project FROM project_repositories WHERE environment = ''")?;
        let repositories = query
            .query_map([], |row| {
                Ok((PathBuf::from(row.get::<_, String>(0)?), row.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut query = db.prepare(
            "SELECT tp.project, i.dir, i.session FROM task_projects tp JOIN local_issues i ON i.id = tp.issue",
        )?;
        let tasks = query
            .query_map([], |row| {
                let leader: Option<String> = row.get(2)?;
                Ok(Task {
                    project: row.get(0)?,
                    dir: PathBuf::from(row.get::<_, String>(1)?),
                    leader: leader.and_then(|id| id.parse().ok()),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Self {
            names,
            bots,
            repositories,
            tasks,
        })
    }

    fn repository(&self, path: &Path) -> Option<&str> {
        let mut projects = self
            .repositories
            .iter()
            .filter(|(root, _)| path.starts_with(root))
            .map(|(_, project)| project.as_str());
        let one = projects.next()?;
        projects.all(|project| project == one).then_some(one)
    }

    fn session(&self, session: &tsumugi_model::Session, root: &Path) -> Option<&str> {
        self.tasks
            .iter()
            .find(|task| {
                task.leader.is_some()
                    && (task.leader == session.delegation || task.leader == session.parent)
            })
            .or_else(|| {
                self.tasks
                    .iter()
                    .filter(|task| session.cwd.starts_with(&task.dir))
                    .max_by_key(|task| task.dir.components().count())
            })
            .map(|task| task.project.as_str())
            .or_else(|| {
                self.bots
                    .get(session.home_chat.as_deref()?)
                    .map(String::as_str)
            })
            .or_else(|| self.repository(root))
    }

    fn is_leader(&self, session: &tsumugi_model::Session) -> bool {
        session.delegation.is_some()
            && self
                .tasks
                .iter()
                .any(|task| task.leader == session.delegation || task.dir == session.started_dir())
    }

    fn label(&self, id: Option<&str>, historical: Option<String>) -> Option<Project> {
        let id = id?;
        Some(Project {
            id: id.to_owned(),
            name: self
                .names
                .get(id)
                .cloned()
                .or(historical)
                .unwrap_or_else(|| id.to_owned()),
        })
    }
}
