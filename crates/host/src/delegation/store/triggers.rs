//! What a project starts its bots on by itself, which events were handled, and
//! the runs they started.
//!
//! An event is handled once: its row in `trigger_events` is written in the
//! step that queues the task it asks for, so a host that restarts, or reads
//! the event again, never queues it twice. The sessions of a run are written
//! down as they start, which is what holds them to the work machine.

use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use tsumugi_model::{
    NewLocalIssue, SessionId, Trigger, TriggerMode, TriggerReport, TriggerRun, TriggerSource, TryAs,
};

use super::{Code, Error, Result, Store};
use crate::pull_request_comments::Inbox;

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS event_triggers (
        project TEXT NOT NULL REFERENCES projects(id),
        source TEXT NOT NULL,
        bot TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
        mode TEXT NOT NULL,
        cooldown_minutes INTEGER NOT NULL,
        enabled INTEGER NOT NULL,
        PRIMARY KEY (project, source)
    );
    CREATE TABLE IF NOT EXISTS trigger_events (
        project TEXT NOT NULL,
        source TEXT NOT NULL,
        subject TEXT NOT NULL,
        event TEXT NOT NULL,
        PRIMARY KEY (project, source, subject, event)
    );
    CREATE TABLE IF NOT EXISTS trigger_runs (
        issue TEXT PRIMARY KEY,
        project TEXT NOT NULL,
        source TEXT NOT NULL,
        mode TEXT NOT NULL,
        at_ms INTEGER NOT NULL,
        subject TEXT NOT NULL,
        url TEXT NOT NULL,
        items TEXT NOT NULL,
        repository TEXT,
        base TEXT,
        reported_ms INTEGER,
        succeeded INTEGER,
        summary TEXT
    );
    CREATE TABLE IF NOT EXISTS trigger_sessions (
        session TEXT PRIMARY KEY,
        issue TEXT NOT NULL
    );
";

/// The longest report kept.
const REPORT_BYTES: usize = 16 * 1024;

/// What happened on one subject, as a trigger is asked about it.
#[derive(Debug, Clone)]
pub(crate) struct Happened {
    pub(crate) source: TriggerSource,
    /// `owner/repo#12`, the same however it is read.
    pub(crate) subject: String,
    pub(crate) url: String,
    /// Each event by the key it is known by, with what the user reads for it.
    pub(crate) events: Vec<(String, String)>,
    /// The checkout the subject's branch belongs to and the commit it ends at,
    /// which a draft starts from.
    pub(crate) repository: Option<PathBuf>,
    pub(crate) base: Option<String>,
}

/// The run a session belongs to, which holds it to the work machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Bound {
    pub(crate) issue: String,
    pub(crate) mode: TriggerMode,
}

/// A run whose leader has not ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Active {
    pub(crate) issue: String,
    pub(crate) leader: SessionId,
    /// When its bot reported, if it did.
    pub(crate) reported_ms: Option<u64>,
    /// Whether it goes on without its leader's turn: a worker is still at
    /// work, or its budget waits for the user.
    pub(crate) held: bool,
}

pub(super) const ALL_TRIGGERS: &str = "SELECT source, bot, mode, cooldown_minutes, enabled, project FROM event_triggers ORDER BY source";

fn trigger_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Trigger>> {
    let source: String = row.get(0)?;
    let mode: String = row.get(2)?;
    let bot = row.get(1)?;
    let cooldown_minutes = row.get(3)?;
    let enabled = row.get(4)?;
    let project = row.get(5)?;
    Ok(source_of(&source).and_then(|source| {
        Ok(Trigger {
            project,
            source,
            bot,
            mode: mode_of(&mode)?,
            cooldown_minutes,
            enabled,
        })
    }))
}

impl Store {
    pub(super) fn triggers_all(&self) -> Result<std::collections::HashMap<String, Vec<Trigger>>> {
        let mut query = self.connection.prepare_cached(ALL_TRIGGERS)?;
        let mut all = std::collections::HashMap::<String, Vec<Trigger>>::new();
        for row in query.query_map([], trigger_row)? {
            let trigger = row??;
            all.entry(trigger.project.clone())
                .or_default()
                .push(trigger);
        }
        Ok(all)
    }

    pub(crate) fn triggers(&self, project: &str) -> Result<Vec<Trigger>> {
        let mut query = self.connection.prepare_cached(
            "SELECT source, bot, mode, cooldown_minutes, enabled, project FROM event_triggers
             WHERE project = ?1 ORDER BY source",
        )?;
        query
            .query_map([project], trigger_row)?
            .map(|row| row?)
            .collect()
    }

    /// Keep `trigger` in place of the one its project has for its source.
    /// Turning it on takes what waits in the inbox as handled, so that only
    /// what happens from now on starts its bot.
    pub(crate) fn set_trigger(&mut self, trigger: &Trigger) -> Result<()> {
        if let Some(why) = trigger.refusal() {
            return Err(Error::new(Code::Invalid, why));
        }
        self.project(&trigger.project)?;
        if self.bot(&trigger.bot)?.project != trigger.project {
            return Err(Error::new(
                Code::Refused,
                "The bot is one of another project",
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let source = trigger.source.word();
        let was_on = transaction
            .query_row(
                "SELECT enabled FROM event_triggers WHERE project = ?1 AND source = ?2",
                params![trigger.project, source],
                |row| row.get::<_, bool>(0),
            )
            .optional()?
            .unwrap_or(false);
        transaction.execute(
            "INSERT INTO event_triggers (project, source, bot, mode, cooldown_minutes, enabled)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (project, source) DO UPDATE SET bot = excluded.bot, mode = excluded.mode,
                 cooldown_minutes = excluded.cooldown_minutes, enabled = excluded.enabled",
            params![
                trigger.project,
                source,
                trigger.bot,
                trigger.mode.word(),
                trigger.cooldown_minutes,
                trigger.enabled
            ],
        )?;
        if trigger.enabled && !was_on {
            let mut query = transaction
                .prepare("SELECT repository, number, inbox FROM pull_request_comments")?;
            let waiting = query
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            drop(query);
            for (repository, number, inbox) in waiting {
                let inbox: Inbox = serde_json::from_str(&inbox).map_err(Error::storage)?;
                let subject = subject(&repository, number.unsigned_abs());
                for noticed in inbox.noticed() {
                    if noticed.source == trigger.source {
                        handled(
                            &transaction,
                            &trigger.project,
                            source,
                            &subject,
                            &noticed.key,
                        )?;
                    }
                }
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// The trigger of `project` that `happened` is to start a run of now, and
    /// the events not handled yet. None while it is off, rests, has a run
    /// unfinished, or nothing of it is new.
    pub(crate) fn due_trigger(
        &self,
        project: &str,
        happened: &Happened,
        now_ms: u64,
    ) -> Result<Option<(Trigger, Vec<String>)>> {
        due(&self.connection, project, happened, now_ms)
    }

    /// Queue the task that has the bot look into `events` of `happened`, whose
    /// request is `body`, and take them as handled. None, with nothing
    /// queued, when they are no longer what is due.
    pub(crate) fn queue_trigger_run(
        &mut self,
        project: &str,
        happened: &Happened,
        events: &[String],
        (title, body): (&str, String),
        now_ms: u64,
    ) -> Result<Option<String>> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some((trigger, now_due)) = due(&transaction, project, happened, now_ms)? else {
            return Ok(None);
        };
        if now_due != events {
            return Ok(None);
        }
        let source = happened.source.word();
        for event in events {
            handled(&transaction, project, source, &happened.subject, event)?;
        }
        let items: Vec<&str> = happened
            .events
            .iter()
            .filter(|(key, _)| events.contains(key))
            .map(|(_, label)| label.as_str())
            .fold(Vec::new(), |mut items, label| {
                if !items.contains(&label) {
                    items.push(label);
                }
                items
            });
        let id = SessionId::new().to_string();
        let task = NewLocalIssue {
            dir: crate::projects::task_folder(project, &id),
            id: id.clone(),
            title: title
                .chars()
                .take(tsumugi_model::project::TASK_TITLE_CHARS)
                .collect(),
            body,
            project: Some(project.to_owned()),
            priority: Default::default(),
            after: Vec::new(),
            bot: Some(trigger.bot.clone()),
        };
        super::issues::insert_issue(
            &transaction,
            &task,
            &[],
            Some((TryAs::default(), TryAs::default())),
            None,
        )?;
        transaction.execute(
            "INSERT INTO trigger_runs (issue, project, source, mode, at_ms, subject, url, items, repository, base)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                id,
                project,
                source,
                trigger.mode.word(),
                i64::try_from(now_ms).map_err(Error::storage)?,
                happened.subject,
                happened.url,
                serde_json::to_string(&items).map_err(Error::storage)?,
                happened
                    .repository
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned()),
                happened.base,
            ],
        )?;
        transaction.commit()?;
        Ok(Some(id))
    }

    /// The run the task `issue` is, if an event started it.
    pub(crate) fn trigger_run(&self, issue: &str) -> Result<Option<TriggerRun>> {
        self.connection
            .query_row(
                "SELECT source, mode, subject, url, items, succeeded, summary
                 FROM trigger_runs WHERE issue = ?1",
                [issue],
                |row| Ok(read_run(row, 0)),
            )
            .optional()?
            .transpose()
            .map(Option::flatten)
    }

    /// The primary checkout the pull request of the task `issue` belongs to,
    /// and the commit a draft there starts from.
    pub(crate) fn trigger_base(&self, issue: &str) -> Result<Option<(PathBuf, String)>> {
        Ok(self
            .connection
            .query_row(
                "SELECT repository, base FROM trigger_runs
                 WHERE issue = ?1 AND repository IS NOT NULL AND base IS NOT NULL",
                [issue],
                |row| Ok((PathBuf::from(row.get::<_, String>(0)?), row.get(1)?)),
            )
            .optional()?)
    }

    /// The run a session about to start belongs to: the one whose task it
    /// leads, that of the session opening it, or that of the conversation it
    /// goes on with.
    pub(crate) fn run_joined(
        &self,
        issue: Option<&str>,
        opener: Option<SessionId>,
        conversation: Option<&str>,
    ) -> Result<Option<Bound>> {
        self.connection
            .query_row(
                "SELECT issue, mode FROM trigger_runs WHERE issue = ?1
                    OR issue IN (SELECT issue FROM trigger_sessions WHERE session = ?2)
                    OR issue IN (SELECT t.issue FROM trigger_sessions t
                                 JOIN sessions s ON s.id = t.session WHERE s.conversation = ?3)
                 LIMIT 1",
                params![issue, opener.map(|id| id.to_string()), conversation],
                bound,
            )
            .optional()?
            .transpose()
    }

    /// Hold `session` to the run `bound`. A leader that starts the run's task
    /// again has not reported yet.
    pub(crate) fn join_run(
        &mut self,
        session: SessionId,
        bound: &Bound,
        leads: bool,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO trigger_sessions (session, issue) VALUES (?1, ?2)",
            params![session.to_string(), bound.issue],
        )?;
        if leads {
            self.connection.execute(
                "UPDATE trigger_runs SET reported_ms = NULL, succeeded = NULL, summary = NULL
                 WHERE issue = ?1",
                [&bound.issue],
            )?;
        }
        Ok(())
    }

    /// The run `session` is held to.
    pub(crate) fn run_of(&self, session: SessionId) -> Result<Option<Bound>> {
        self.connection
            .prepare_cached(
                "SELECT r.issue, r.mode FROM trigger_sessions t
                 JOIN trigger_runs r ON r.issue = t.issue WHERE t.session = ?1",
            )?
            .query_row([session.to_string()], bound)
            .optional()?
            .transpose()
    }

    /// Keep what `leader` reports of the run it leads, in place of what it
    /// reported before. False when it leads none.
    pub(crate) fn report_run(
        &mut self,
        leader: SessionId,
        succeeded: bool,
        summary: &str,
        now_ms: u64,
    ) -> Result<bool> {
        let summary = summary.trim();
        let leads: bool = self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM trigger_runs r JOIN local_issues i ON i.id = r.issue
                 WHERE i.session = ?1)",
            [leader.to_string()],
            |row| row.get(0),
        )?;
        if !leads {
            return Ok(false);
        }
        if summary.is_empty() {
            return Err(Error::new(Code::Invalid, "the summary is empty"));
        }
        let kept = &summary[..summary.floor_char_boundary(REPORT_BYTES)];
        self.connection.execute(
            "UPDATE trigger_runs SET reported_ms = ?2, succeeded = ?3, summary = ?4
             WHERE issue IN (SELECT id FROM local_issues WHERE session = ?1)",
            params![
                leader.to_string(),
                i64::try_from(now_ms).map_err(Error::storage)?,
                succeeded,
                kept
            ],
        )?;
        Ok(true)
    }

    /// Whether `session` leads a run it has not reported on, with no worker of
    /// its own still at work.
    pub(crate) fn owes_run_report(&self, session: SessionId) -> Result<bool> {
        let owes: bool = self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM trigger_runs r JOIN local_issues i ON i.id = r.issue
                 WHERE i.session = ?1 AND r.summary IS NULL)",
            [session.to_string()],
            |row| row.get(0),
        )?;
        Ok(owes && !self.has_working_workers(session)?)
    }

    /// The runs at work, by the sessions that lead them.
    pub(crate) fn active_runs(&self) -> Result<Vec<Active>> {
        let mut query = self.connection.prepare_cached(
            "SELECT r.issue, i.session, r.reported_ms FROM trigger_runs r
             JOIN local_issues i ON i.id = r.issue
             WHERE i.session IS NOT NULL AND i.state IN ('starting', 'running', 'waiting')",
        )?;
        let rows = query
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(issue, leader, reported_ms)| {
                let leader: SessionId = leader.parse().map_err(Error::storage)?;
                Ok(Active {
                    issue,
                    leader,
                    reported_ms: reported_ms.map(i64::unsigned_abs),
                    held: self.has_working_workers(leader)? || self.budget_stop(leader)?.is_some(),
                })
            })
            .collect()
    }

    /// The sessions of the run `issue` that have not ended, by their records.
    pub(crate) fn run_sessions(&self, issue: &str) -> Result<Vec<super::Session>> {
        let mut query = self.connection.prepare_cached(
            "SELECT t.session FROM trigger_sessions t JOIN sessions s ON s.id = t.session
             WHERE t.issue = ?1 AND s.ended = 0",
        )?;
        let ids = query
            .query_map([issue], |row| row.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        ids.into_iter()
            .map(|id| self.known(id.parse().map_err(Error::storage)?))
            .collect()
    }
}

/// The subject a pull request is known by.
pub(crate) fn subject(repository: &str, number: u64) -> String {
    format!("{}#{number}", repository.to_ascii_lowercase())
}

/// The run read from `row`, its columns from `at` on: source, mode, subject,
/// url, items, whether it succeeded and its summary. None when there is none.
pub(super) fn read_run(row: &rusqlite::Row<'_>, at: usize) -> Result<Option<TriggerRun>> {
    let Some(source) = row.get::<_, Option<String>>(at)? else {
        return Ok(None);
    };
    let succeeded: Option<bool> = row.get(at + 5)?;
    let summary: Option<String> = row.get(at + 6)?;
    Ok(Some(TriggerRun {
        source: source_of(&source)?,
        mode: mode_of(&row.get::<_, String>(at + 1)?)?,
        subject: row.get(at + 2)?,
        url: row.get(at + 3)?,
        items: serde_json::from_str(&row.get::<_, String>(at + 4)?).map_err(Error::storage)?,
        report: succeeded
            .zip(summary)
            .map(|(succeeded, summary)| TriggerReport { succeeded, summary }),
    }))
}

fn source_of(word: &str) -> Result<TriggerSource> {
    TriggerSource::parse(word)
        .ok_or_else(|| Error::storage(format!("no trigger source is called {word}")))
}

fn mode_of(word: &str) -> Result<TriggerMode> {
    TriggerMode::parse(word)
        .ok_or_else(|| Error::storage(format!("no trigger mode is called {word}")))
}

fn bound(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Bound>> {
    let (issue, mode): (String, String) = (row.get(0)?, row.get(1)?);
    Ok(mode_of(&mode).map(|mode| Bound { issue, mode }))
}

fn handled(
    connection: &Connection,
    project: &str,
    source: &str,
    subject: &str,
    event: &str,
) -> Result<()> {
    connection.execute(
        "INSERT OR IGNORE INTO trigger_events (project, source, subject, event)
         VALUES (?1, ?2, ?3, ?4)",
        params![project, source, subject, event],
    )?;
    Ok(())
}

fn due(
    connection: &Connection,
    project: &str,
    happened: &Happened,
    now_ms: u64,
) -> Result<Option<(Trigger, Vec<String>)>> {
    let source = happened.source.word();
    let found = connection
        .query_row(
            "SELECT t.bot, t.mode, t.cooldown_minutes FROM event_triggers t
             JOIN projects p ON p.id = t.project JOIN bots b ON b.id = t.bot
             WHERE t.project = ?1 AND t.source = ?2 AND t.enabled = 1 AND p.archived = 0",
            params![project, source],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, u32>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((bot, mode, cooldown_minutes)) = found else {
        return Ok(None);
    };
    let mut fresh = Vec::new();
    for (event, _) in &happened.events {
        let known: bool = connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM trigger_events
                 WHERE project = ?1 AND source = ?2 AND subject = ?3 AND event = ?4)",
            params![project, source, happened.subject, event],
            |row| row.get(0),
        )?;
        if !known && !fresh.contains(event) {
            fresh.push(event.clone());
        }
    }
    if fresh.is_empty() {
        return Ok(None);
    }
    let last: Option<i64> = connection.query_row(
        "SELECT MAX(at_ms) FROM trigger_runs WHERE project = ?1 AND source = ?2",
        params![project, source],
        |row| row.get(0),
    )?;
    let rests = last.is_some_and(|at| {
        now_ms.saturating_sub(at.unsigned_abs()) < u64::from(cooldown_minutes) * 60_000
    });
    let busy: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM trigger_runs r JOIN local_issues i ON i.id = r.issue
             WHERE r.project = ?1 AND r.source = ?2
               AND i.state IN ('queued', 'starting', 'running', 'waiting'))",
        params![project, source],
        |row| row.get(0),
    )?;
    if rests || busy {
        return Ok(None);
    }
    Ok(Some((
        Trigger {
            project: project.to_owned(),
            source: happened.source,
            bot,
            mode: mode_of(&mode)?,
            cooldown_minutes,
            enabled: true,
        },
        fresh,
    )))
}

#[cfg(test)]
#[path = "triggers_tests.rs"]
mod tests;
