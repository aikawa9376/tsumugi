//! The lesson candidates the work host drew from the work's end: pending until
//! the user approves or dismisses one, and kept once settled so that the same
//! lesson is not offered again.

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};
use tsumugi_model::lesson::fingerprint;
use tsumugi_model::{Lesson, LessonDestination, LessonOrigin, LocalIssue, SessionId};

use super::{Code, Error, Result, Store};

/// `origin` names what a candidate was drawn from, so that it is looked at
/// once; `print` tells its words from those of the project's others.
pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS lessons (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    origin TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    title TEXT NOT NULL,
    lesson TEXT NOT NULL,
    destination TEXT NOT NULL,
    project TEXT,
    dir TEXT,
    issue TEXT,
    number INTEGER,
    task TEXT,
    bot TEXT,
    bot_name TEXT,
    title_print TEXT NOT NULL,
    lesson_print TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending',
    settled_ms INTEGER
);
CREATE INDEX IF NOT EXISTS lessons_by_project ON lessons(project, state);";

/// A candidate to keep, as it was drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NewLesson {
    /// What it was drawn from, never drawn from again.
    pub origin: String,
    pub kind: LessonOrigin,
    pub at_ms: u64,
    pub title: String,
    pub lesson: String,
    pub destination: LessonDestination,
    pub project: Option<String>,
    /// The directory its task worked in, which its memo belongs to.
    pub dir: Option<std::path::PathBuf>,
    pub issue: Option<String>,
    pub number: Option<u64>,
    pub task: Option<String>,
    pub bot: Option<String>,
    pub bot_name: Option<String>,
}

/// A candidate as the store keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Kept {
    pub lesson: Lesson,
    pub dir: Option<std::path::PathBuf>,
    pub pending: bool,
}

/// How a candidate was settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Settled {
    Applied,
    Dismissed,
}

const COLUMNS: &str = "id, title, lesson, destination, kind, at_ms, project, issue, number, task,
    bot, bot_name, dir, state";

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Kept> {
    let unsigned = |at: usize| -> rusqlite::Result<u64> {
        let value: i64 = row.get(at)?;
        u64::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(at, value))
    };
    let destination: String = row.get(3)?;
    let kind: String = row.get(4)?;
    let number: Option<i64> = row.get(8)?;
    let state: String = row.get(13)?;
    Ok(Kept {
        lesson: Lesson {
            id: unsigned(0)?,
            title: row.get(1)?,
            lesson: row.get(2)?,
            destination: LessonDestination::parse(&destination)
                .unwrap_or(LessonDestination::ProjectResource),
            origin: LessonOrigin::parse(&kind).unwrap_or(LessonOrigin::TaskReport),
            at_ms: unsigned(5)?,
            project: row.get(6)?,
            issue: row.get(7)?,
            number: number.and_then(|n| u64::try_from(n).ok()),
            task: row.get(9)?,
            bot: row.get(10)?,
            bot_name: row.get(11)?,
        },
        dir: row
            .get::<_, Option<String>>(12)?
            .map(std::path::PathBuf::from),
        pending: state == "pending",
    })
}

fn signed(value: u64) -> Result<i64> {
    i64::try_from(value).map_err(Error::storage)
}

/// The pending candidates, the oldest first.
pub(super) fn pending(db: &Connection) -> Result<Vec<Lesson>> {
    let mut query = db.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM lessons WHERE state = 'pending' ORDER BY id"
    ))?;
    let rows = query.query_map([], read)?;
    Ok(rows
        .map(|row| row.map(|kept| kept.lesson))
        .collect::<rusqlite::Result<_>>()?)
}

impl Store {
    /// Whether a candidate was ever drawn from `origin`.
    pub(crate) fn lesson_drawn(&self, origin: &str) -> Result<bool> {
        Ok(self
            .connection
            .query_row("SELECT 1 FROM lessons WHERE origin = ?1", [origin], |_| {
                Ok(())
            })
            .optional()?
            .is_some())
    }

    /// The titles of the lessons `project` holds, pending or settled, the
    /// newest first, at most `most`.
    pub(crate) fn lesson_titles(&self, project: Option<&str>, most: usize) -> Result<Vec<String>> {
        let mut query = self.connection.prepare_cached(
            "SELECT title FROM lessons WHERE project IS ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = query.query_map(params![project, signed(most as u64)?], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Keep `new` as a pending candidate, unless one was drawn from its origin
    /// or its project holds one of the same title or words; `None` then.
    pub(crate) fn propose_lesson(&mut self, new: &NewLesson) -> Result<Option<Lesson>> {
        let transaction = self.connection.transaction()?;
        let (title_print, lesson_print) = (fingerprint(&new.title), fingerprint(&new.lesson));
        let known = transaction
            .query_row(
                "SELECT 1 FROM lessons WHERE origin = ?1
                     OR (project IS ?2 AND (title_print = ?3 OR lesson_print = ?4))",
                params![new.origin, new.project, title_print, lesson_print],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if known || title_print.is_empty() || lesson_print.is_empty() {
            return Ok(None);
        }
        transaction.execute(
            "INSERT INTO lessons (origin, kind, at_ms, title, lesson, destination, project, dir,
                 issue, number, task, bot, bot_name, title_print, lesson_print)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                new.origin,
                new.kind.key(),
                signed(new.at_ms)?,
                new.title,
                new.lesson,
                new.destination.key(),
                new.project,
                new.dir.as_ref().map(|d| d.to_string_lossy().into_owned()),
                new.issue,
                new.number.map(signed).transpose()?,
                new.task,
                new.bot,
                new.bot_name,
                title_print,
                lesson_print,
            ],
        )?;
        let id = transaction.last_insert_rowid();
        let kept = transaction.query_row(
            &format!("SELECT {COLUMNS} FROM lessons WHERE id = ?1"),
            [id],
            read,
        )?;
        transaction.commit()?;
        Ok(Some(kept.lesson))
    }

    /// The candidate `id`, pending or not.
    pub(crate) fn lesson(&self, id: u64) -> Result<Kept> {
        self.connection
            .query_row(
                &format!("SELECT {COLUMNS} FROM lessons WHERE id = ?1"),
                [signed(id)?],
                read,
            )
            .optional()?
            .ok_or_else(gone)
    }

    /// The pending candidate `id`, or why it cannot be settled.
    pub(crate) fn pending_lesson(&self, id: u64) -> Result<Kept> {
        let kept = self.lesson(id)?;
        if !kept.pending {
            return Err(gone());
        }
        Ok(kept)
    }

    /// Settle the pending candidate `id` as `how`, with the words it was
    /// written in when it was applied.
    pub(crate) fn settle_lesson(
        &mut self,
        id: u64,
        how: Settled,
        written: Option<(&str, &str, LessonDestination)>,
        at_ms: u64,
    ) -> Result<()> {
        let state = match how {
            Settled::Applied => "applied",
            Settled::Dismissed => "dismissed",
        };
        let changed = match written {
            Some((title, lesson, destination)) => self.connection.execute(
                "UPDATE lessons SET state = ?2, settled_ms = ?3, title = ?4, lesson = ?5,
                     destination = ?6, title_print = ?7, lesson_print = ?8
                 WHERE id = ?1 AND state = 'pending'",
                params![
                    signed(id)?,
                    state,
                    signed(at_ms)?,
                    title,
                    lesson,
                    destination.key(),
                    fingerprint(title),
                    fingerprint(lesson),
                ],
            )?,
            None => self.connection.execute(
                "UPDATE lessons SET state = ?2, settled_ms = ?3 WHERE id = ?1 AND state = 'pending'",
                params![signed(id)?, state, signed(at_ms)?],
            )?,
        };
        if changed != 1 {
            return Err(gone());
        }
        Ok(())
    }

    /// The local issue the session `session` works, as its leader or as a
    /// session below it, with its number; none for a session of no issue.
    pub(crate) fn task_of(&self, session: SessionId) -> Result<Option<(u64, LocalIssue)>> {
        let sessions = self.sessions()?;
        let issues = self.numbered_local_issues()?;
        let mut seen = BTreeSet::new();
        let mut at = Some(session);
        while let Some(id) = at.filter(|id| seen.insert(*id)) {
            let worked = issues.iter().find(|(_, issue)| {
                issue.record == Some(id) || issue.attempts.iter().any(|a| a.record == Some(id))
            });
            if let Some(found) = worked {
                return Ok(Some(found.clone()));
            }
            at = sessions.iter().find(|s| s.id == id).and_then(|s| s.parent);
        }
        Ok(None)
    }

    /// The project of the issue `issue`: its own, or the one holding its
    /// directory.
    pub(crate) fn project_of_issue(&self, issue: &LocalIssue) -> Result<Option<String>> {
        match &issue.project {
            Some(project) => Ok(Some(project.clone())),
            None => super::catch_up::project_of(&self.connection, &issue.dir),
        }
    }
}

fn gone() -> Error {
    Error::new(
        Code::NotFound,
        "This lesson is no longer pending; it was approved or dismissed",
    )
}

#[cfg(test)]
mod tests;
