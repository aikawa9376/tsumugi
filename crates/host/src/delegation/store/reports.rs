//! What scheduled runs reported, and the runs whose report is still awaited.
//!
//! A run awaits its report from the transaction that starts it, so a host that
//! restarts goes on awaiting it. A report names what it came from in its own
//! words and refers to none of it, so it outlives all of it.

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use tsumugi_model::report::{Answer, KEPT_REPORTS, kept_report};
use tsumugi_model::{
    LocalIssueState, Report, ReportRead, Schedule, ScheduleRun, ScheduleTarget, SessionId,
};

use super::{Code, Error, Result, Store};

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS schedule_reports (
         id INTEGER PRIMARY KEY AUTOINCREMENT,
         schedule TEXT NOT NULL,
         due_ms INTEGER NOT NULL,
         title TEXT NOT NULL,
         at_ms INTEGER NOT NULL,
         scope TEXT NOT NULL,
         project TEXT,
         bot TEXT,
         issue TEXT,
         session TEXT,
         event INTEGER NOT NULL,
         body TEXT NOT NULL,
         UNIQUE (schedule, due_ms)
     );
     CREATE INDEX IF NOT EXISTS schedule_reports_by_scope ON schedule_reports(scope, event);
     CREATE TABLE IF NOT EXISTS schedule_awaited (
         schedule TEXT NOT NULL,
         number INTEGER NOT NULL,
         title TEXT NOT NULL,
         dir TEXT NOT NULL,
         due_ms INTEGER NOT NULL,
         since_ms INTEGER NOT NULL,
         bot TEXT,
         issue TEXT,
         session TEXT,
         tick TEXT,
         before_ms INTEGER,
         PRIMARY KEY (schedule, due_ms)
     );";

pub(super) fn migrate_awaited(db: &Connection) -> Result<()> {
    db.execute_batch(SCHEMA)?;
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('schedule_awaited') WHERE name='tick')",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        return Ok(());
    }
    db.execute_batch("ALTER TABLE schedule_awaited RENAME TO old_awaited;")?;
    db.execute_batch(SCHEMA)?;
    db.execute_batch(
        "INSERT INTO schedule_awaited
         SELECT a.*, (SELECT m.id FROM messages m WHERE m.recipient=a.session
             AND m.delivered=0 AND m.kind IN ('tick','bot_prompt')
             AND instr(m.body, 'schedule_tick' || char(10) || 'schedule: #' || a.number || ' ') = 1 LIMIT 1), NULL
         FROM old_awaited a;
         DROP TABLE old_awaited;",
    )?;
    Ok(())
}

const COLUMNS: &str = "r.id, r.title, r.at_ms, r.project, r.bot, r.issue, r.session, r.event,
     r.event > (SELECT acknowledged FROM catch_up_checkpoint WHERE singleton = 1)";

/// A run whose report is awaited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Awaited {
    pub schedule: String,
    /// The schedule's number, by which its tick names it.
    pub number: u64,
    pub due_ms: u64,
    /// When the run was started.
    pub since_ms: u64,
    /// The next tick handed to the same chat, even if already reported.
    pub before_ms: Option<u64>,
    pub of: Source,
}

/// Where a run writes its report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// In the turn of a Home Chat its tick begins.
    Chat {
        session: SessionId,
        /// Whether the tick has yet to reach the session.
        undelivered: bool,
    },
    /// In the session of the issue it queued: none when the issue is gone.
    Issue(Option<(LocalIssueState, Option<SessionId>)>),
}

/// Await the report of `run`, which `schedule` started, for this due time.
pub(super) fn await_report(
    db: &Connection,
    schedule: &Schedule,
    run: &ScheduleRun,
    chat: Option<(SessionId, String)>,
) -> Result<()> {
    let bot = match &schedule.target {
        ScheduleTarget::Bot { bot, .. } => Some(bot),
        _ => None,
    };
    let (session, tick) = chat.map(|(id, tick)| (id.to_string(), tick)).unzip();
    if let Some(session) = &session {
        db.execute(
            "UPDATE schedule_awaited SET before_ms=?2 WHERE session=?1 AND before_ms IS NULL",
            params![session, run.at_ms as i64],
        )?;
    }
    db.execute(
        "INSERT INTO schedule_awaited
             (schedule, number, title, dir, due_ms, since_ms, bot, issue, session, tick)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            schedule.id,
            schedule.number as i64,
            schedule.name,
            schedule.dir.to_string_lossy(),
            run.due_ms as i64,
            run.at_ms as i64,
            bot,
            run.issue,
            session,
            tick,
        ],
    )?;
    Ok(())
}

fn read_report(row: &Row<'_>) -> rusqlite::Result<Report> {
    let unsigned = |at: usize| row.get::<_, i64>(at).map(i64::unsigned_abs);
    Ok(Report {
        id: unsigned(0)?,
        title: row.get(1)?,
        at_ms: unsigned(2)?,
        project: row.get(3)?,
        bot: row.get(4)?,
        issue: row.get(5)?,
        session: row.get(6)?,
        sequence: unsigned(7)?,
        unread: row.get(8)?,
    })
}

/// The reports written after the checkpoint and through `through`, the newest
/// first.
pub(super) fn unread(db: &Connection, through: i64) -> Result<Vec<Report>> {
    let mut query = db.prepare(&format!(
        "SELECT {COLUMNS} FROM schedule_reports r
          WHERE r.event > (SELECT acknowledged FROM catch_up_checkpoint WHERE singleton = 1)
            AND r.event <= ?1 ORDER BY r.event DESC"
    ))?;
    Ok(query
        .query_map([through], read_report)?
        .collect::<rusqlite::Result<_>>()?)
}

impl Store {
    /// Every report kept, the newest first.
    pub fn reports(&self) -> Result<Vec<Report>> {
        let mut query = self.connection.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM schedule_reports r ORDER BY r.event DESC"
        ))?;
        Ok(query
            .query_map([], read_report)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn report(&self, id: u64) -> Result<ReportRead> {
        self.connection
            .query_row(
                &format!("SELECT {COLUMNS}, r.body FROM schedule_reports r WHERE r.id = ?1"),
                [i64::try_from(id).map_err(Error::storage)?],
                |row| {
                    Ok(ReportRead {
                        report: read_report(row)?,
                        body: row.get(9)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| {
                Error::new(
                    Code::NotFound,
                    "The report is gone; newer ones took its place",
                )
            })
    }

    /// The runs whose report is awaited, with how the issue of each stands.
    pub fn awaited_reports(&self) -> Result<Vec<Awaited>> {
        let mut query = self.connection.prepare_cached(
            "SELECT a.schedule, a.number, a.due_ms, a.since_ms, a.issue, a.session,
                    i.state, i.session,
                    EXISTS (SELECT 1 FROM messages m WHERE m.id = a.tick AND m.delivered = 0), a.before_ms
               FROM schedule_awaited a LEFT JOIN local_issues i ON i.id = a.issue",
        )?;
        let mut rows = query.query([])?;
        let mut awaited = Vec::new();
        let session = |id: Option<String>| {
            id.map(|id| id.parse::<SessionId>().map_err(Error::storage))
                .transpose()
        };
        while let Some(row) = rows.next()? {
            let of = match (row.get::<_, Option<String>>(4)?, session(row.get(5)?)?) {
                (None, Some(session)) => Source::Chat {
                    session,
                    undelivered: row.get(8)?,
                },
                _ => {
                    let state: Option<String> = row.get(6)?;
                    Source::Issue(match state {
                        None => None,
                        Some(word) => Some((
                            LocalIssueState::parse(&word).ok_or_else(|| {
                                Error::storage(format!("Unknown local issue state: {word}"))
                            })?,
                            session(row.get(7)?)?,
                        )),
                    })
                }
            };
            awaited.push(Awaited {
                schedule: row.get(0)?,
                number: row.get::<_, i64>(1)?.unsigned_abs(),
                due_ms: row.get::<_, i64>(2)?.unsigned_abs(),
                since_ms: row.get::<_, i64>(3)?.unsigned_abs(),
                before_ms: row.get::<_, Option<i64>>(9)?.map(i64::unsigned_abs),
                of,
            });
        }
        Ok(awaited)
    }

    /// Await no report of `run` any longer.
    pub fn forget_awaited(&mut self, run: &Awaited) -> Result<()> {
        self.connection.execute(
            "DELETE FROM schedule_awaited WHERE schedule = ?1 AND due_ms = ?2",
            params![run.schedule, run.due_ms as i64],
        )?;
        Ok(())
    }

    /// Keep `answer`, written by the session of record `writer`, as the report
    /// of `run`, unless one as full is kept for it; `finished` when none is to
    /// follow. A report that takes the place of a shorter one is unread again.
    /// Nothing is kept for a run no longer awaited.
    pub fn save_report(
        &mut self,
        run: &Awaited,
        writer: SessionId,
        answer: &Answer,
        finished: bool,
        now_ms: u64,
    ) -> Result<bool> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let key = params![run.schedule, run.due_ms as i64];
        let found = tx
            .query_row(
                "SELECT a.title, a.dir, a.issue, a.bot, tp.project, b.project, b.name
                   FROM schedule_awaited a
                        LEFT JOIN task_projects tp ON tp.issue = a.issue
                        LEFT JOIN bots b ON b.id = a.bot
                  WHERE a.schedule = ?1 AND a.due_ms = ?2",
                key,
                |row| {
                    let task: Option<String> = row.get(4)?;
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        task.or(row.get(5)?),
                        row.get::<_, Option<String>>(6)?,
                    ))
                },
            )
            .optional()?;
        let Some((title, dir, issue, bot, project, bot_name)) = found else {
            return Ok(false);
        };
        let body = kept_report(&answer.text);
        let before: Option<(i64, i64, i64)> = tx
            .query_row(
                "SELECT id, event, length(CAST(body AS BLOB)) FROM schedule_reports
                  WHERE schedule = ?1 AND due_ms = ?2",
                key,
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let fuller = before.is_none_or(|(_, _, kept)| body.len() as i64 > kept);
        if fuller {
            let project = match (project, &bot) {
                (Some(project), _) => Some(project),
                // A bot has no directory of its own to tell a project by.
                (None, Some(_)) => None,
                (None, None) => super::catch_up::project_of(&tx, dir.as_ref())?,
            };
            let at_ms = answer.at_ms.unwrap_or(now_ms) as i64;
            tx.execute(
                "INSERT INTO catch_up_events (kind, at_ms, subject, title, project, project_name)
                 VALUES ('report', ?1, ?2, ?3, ?4, (SELECT name FROM projects WHERE id = ?4))",
                params![at_ms, run.schedule, title, project],
            )?;
            let event = tx.last_insert_rowid();
            let scope = project.as_deref().unwrap_or(&dir);
            if let Some((id, seen, _)) = before {
                tx.execute("DELETE FROM catch_up_events WHERE seq = ?1", [seen])?;
                tx.execute(
                    "UPDATE schedule_reports SET at_ms = ?2, event = ?3, body = ?4 WHERE id = ?1",
                    params![id, at_ms, event, body],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO schedule_reports
                         (schedule, due_ms, title, at_ms, scope, project, bot, issue, session, event, body)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                             (SELECT code FROM sessions WHERE id = ?9), ?10, ?11)",
                    params![
                        run.schedule,
                        run.due_ms as i64,
                        title,
                        at_ms,
                        scope,
                        project,
                        bot_name,
                        issue,
                        writer.to_string(),
                        event,
                        body
                    ],
                )?;
                tx.execute(
                    "DELETE FROM schedule_reports WHERE scope = ?1 AND id NOT IN
                     (SELECT id FROM schedule_reports WHERE scope = ?1 ORDER BY event DESC LIMIT ?2)",
                    params![scope, KEPT_REPORTS as i64],
                )?;
            }
        }
        if finished {
            tx.execute(
                "DELETE FROM schedule_awaited WHERE schedule = ?1 AND due_ms = ?2",
                key,
            )?;
        }
        tx.commit()?;
        Ok(fuller)
    }
}

#[cfg(test)]
mod tests;
