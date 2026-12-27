//! The environment's durable queue, beside the sessions it starts.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use tsumugi_model::{
    LocalIssue, LocalIssueAction, LocalIssueState, NewLocalIssue, Session, SessionId, Set, State,
    TryAs,
};

use super::{Asker, Code, Error, Result, Store};

pub(super) const ALL_ISSUES: &str = "SELECT i.id, i.dir, i.title, i.body, i.state, i.session, s.terminal, i.error, i.seq, o.schedule, t.project, i.priority, b.bot, i.hidden
             FROM local_issues i LEFT JOIN sessions s ON s.id = i.session
             LEFT JOIN task_projects t ON t.issue = i.id
             LEFT JOIN task_bots b ON b.issue = i.id
             LEFT JOIN schedule_issues o ON o.issue = i.id ORDER BY i.seq";

// Only the live host knows that an unattached start is still underway.
// After a restart, reconciliation must again fail any abandoned claim.
static STARTS: std::sync::Mutex<BTreeSet<String>> = std::sync::Mutex::new(BTreeSet::new());

pub(crate) struct IssueStart(String);

impl Drop for IssueStart {
    fn drop(&mut self) {
        STARTS.lock().unwrap().remove(&self.0);
    }
}

/// Insert the issue and its launch in the transaction that queues it.
pub(super) fn insert_issue(
    connection: &rusqlite::Connection,
    new: &NewLocalIssue,
    after: &[String],
    launches: Option<(TryAs, TryAs)>,
    asker: Option<&Asker>,
) -> Result<()> {
    let state = if launches.is_some() { "queued" } else { "open" };
    connection.execute(
        "INSERT INTO local_issues (id, dir, title, body, state, priority) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            new.id,
            new.dir.to_string_lossy(),
            new.title.trim(),
            new.body,
            state,
            new.priority.rank()
        ],
    )?;
    for followed in after {
        connection.execute(
            "INSERT INTO issue_after (issue, after) VALUES (?1, ?2)",
            params![new.id, followed],
        )?;
    }
    if let Some(project) = &new.project {
        connection.execute(
            "INSERT INTO task_projects (issue, project) VALUES (?1, ?2)",
            params![new.id, project],
        )?;
    }
    if let (Some(project), Some(bot)) = (&new.project, &new.bot) {
        super::bots::set_task_bot(connection, &new.id, project, Set::To(bot))?;
    }
    if let Some((leader, worker)) = launches {
        connection.execute(
            "INSERT INTO task_launches (issue, profile, model, effort) VALUES (?1, ?2, ?3, ?4)",
            params![new.id, leader.profile, leader.model, leader.effort],
        )?;
        connection.execute(
            "INSERT INTO task_worker_launches (issue, profile, model, effort) VALUES (?1, ?2, ?3, ?4)",
            params![new.id, worker.profile, worker.model, worker.effort],
        )?;
        // The task is queued by this commit, and the queue reads its
        // requester when it starts the leader, so both are made together.
        if let Some(asker) = asker {
            Store::keep_requester(connection, &new.id, asker)?;
        }
    }
    super::catch_up::issue_created(connection, &new.id)
}

impl Store {
    pub fn edit_local_issue(
        &mut self,
        selector: &str,
        title: Option<String>,
        body: Option<String>,
    ) -> Result<(u64, LocalIssue)> {
        let (number, issue) = self.local_issue_named(selector)?;
        if title.is_none() && body.is_none() {
            return Err(Error::new(
                Code::Invalid,
                "Choose a title or description to edit",
            ));
        }
        let title = title.map(|title| title.trim().to_owned());
        if title.as_ref().is_some_and(|title| {
            title.is_empty()
                || title.len() > 256
                || (issue.project.is_some() && tsumugi_model::project::task_title(title).is_none())
        }) || body.as_ref().is_some_and(|body| body.len() > 65536)
        {
            return Err(Error::new(
                Code::Invalid,
                "The title or description is invalid",
            ));
        }
        let changed = self.connection.execute(
            "UPDATE local_issues SET title = COALESCE(?2, title), body = COALESCE(?3, body) WHERE id = ?1 AND state = 'open'",
            params![issue.id, title, body],
        )?;
        if changed != 1 {
            return Err(Error::new(
                Code::Refused,
                "Only an open issue can be edited",
            ));
        }
        Ok((number, self.local_issue_named(&issue.id)?.1))
    }

    pub fn add_local_issue(&mut self, new: NewLocalIssue) -> Result<()> {
        self.add_issue(new, None, None)
    }

    pub fn add_project_task(
        &mut self,
        new: NewLocalIssue,
        leader: TryAs,
        worker: TryAs,
        asker: Option<&Asker>,
    ) -> Result<()> {
        if new.project.is_none() {
            return Err(Error::new(Code::Invalid, "Choose a project for the task"));
        }
        self.add_issue(new, Some((leader, worker)), asker)
    }

    fn add_issue(
        &mut self,
        new: NewLocalIssue,
        launches: Option<(TryAs, TryAs)>,
        asker: Option<&Asker>,
    ) -> Result<()> {
        if new.id.parse::<SessionId>().is_err()
            || new.title.trim().is_empty()
            || new.title.len() > 256
            || new.body.len() > 65536
            || !new.dir.is_absolute()
        {
            return Err(Error::new(
                Code::Invalid,
                "An issue needs an absolute directory, a title of 1–256 bytes and a description of at most 65536 bytes",
            ));
        }
        if new.project.is_some() && tsumugi_model::project::task_title(&new.title).is_none() {
            return Err(Error::new(
                Code::Invalid,
                format!(
                    "A task's title is 1–{} characters; say the rest in its request",
                    tsumugi_model::project::TASK_TITLE_CHARS
                ),
            ));
        }
        if let Some(project) = &new.project
            && self.project(project)?.archived
        {
            return Err(Error::new(
                Code::Refused,
                "This project is archived and takes no new task",
            ));
        }
        let after = self.followed_ids(None, &new.after)?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let existing = transaction
            .query_row(
                "SELECT i.dir, i.title, i.body, t.project FROM local_issues i
                 LEFT JOIN task_projects t ON t.issue = i.id WHERE i.id = ?1",
                [&new.id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()?;
        let dir = new.dir.to_string_lossy();
        if let Some((kept_dir, title, body, project)) = existing {
            if kept_dir != dir
                || title != new.title.trim()
                || body != new.body
                || project != new.project
            {
                return Err(Error::new(
                    Code::Invalid,
                    "This issue identity already holds a different request",
                ));
            }
            if let Some(launches) = &launches {
                let kept = transaction
                    .query_row(
                        "SELECT t.profile, t.model, t.effort, w.profile, w.model, w.effort FROM task_launches t
                         LEFT JOIN task_worker_launches w ON w.issue = t.issue WHERE t.issue = ?1",
                        [&new.id],
                        |row| {
                            Ok((
                                TryAs {
                                    profile: row.get(0)?,
                                    model: row.get(1)?,
                                    effort: row.get(2)?,
                                },
                                TryAs {
                                    profile: row.get(3)?,
                                    model: row.get(4)?,
                                    effort: row.get(5)?,
                                },
                            ))
                        },
                    )
                    .optional()?;
                if kept.as_ref() != Some(launches) {
                    return Err(Error::new(
                        Code::Invalid,
                        "This task identity already holds a different launch request",
                    ));
                }
            }
            return Ok(());
        }
        insert_issue(&transaction, &new, &after, launches, asker)?;
        transaction.commit()?;
        Ok(())
    }

    /// How the queue starts the issue, with the scheduled profile when it
    /// came from a schedule and the host default when neither chose one.
    pub fn local_issue_launch(&self, id: &str) -> Result<TryAs> {
        Ok(self
            .connection
            .query_row(
                "SELECT CASE WHEN g.issue IS NOT NULL THEN g.profile ELSE COALESCE(t.profile, s.profile) END,
                        CASE WHEN g.issue IS NOT NULL THEN g.model ELSE t.model END,
                        CASE WHEN g.issue IS NOT NULL THEN g.effort ELSE t.effort END FROM local_issues i
                 LEFT JOIN issue_launches g ON g.issue = i.id
                 LEFT JOIN task_launches t ON t.issue = i.id
                 LEFT JOIN schedule_issues s ON s.issue = i.id WHERE i.id = ?1",
                [id],
                |row| {
                    Ok(TryAs {
                        profile: row.get(0)?,
                        model: row.get(1)?,
                        effort: row.get(2)?,
                    })
                },
            )
            .optional()?
            .unwrap_or_default())
    }

    /// The task and worker choice of the session recorded as its leader.
    pub fn task_worker_launch(&self, leader: SessionId) -> Result<Option<(PathBuf, TryAs)>> {
        Ok(self
            .connection
            .query_row(
                "SELECT i.dir, w.profile, w.model, w.effort FROM task_worker_launches w
                 JOIN local_issues i ON i.id = w.issue
                 WHERE i.session = ?1 AND w.profile IS NOT NULL",
                [leader.to_string()],
                |row| {
                    Ok((
                        PathBuf::from(row.get::<_, String>(0)?),
                        TryAs {
                            profile: row.get(1)?,
                            model: row.get(2)?,
                            effort: row.get(3)?,
                        },
                    ))
                },
            )
            .optional()?)
    }

    pub fn local_issues(&self) -> Result<Vec<LocalIssue>> {
        Ok(self.local_issue_records()?.to_vec())
    }

    /// Only project tasks own their folders. Other issues share ordinary directories.
    pub(crate) fn check_start_dir(&self, dir: &Path, named: Option<&str>) -> Result<()> {
        if let Some(issue) = self.local_issue_records()?.iter().find(|issue| {
            issue.project.is_some()
                && matches!(issue.state, LocalIssueState::Open | LocalIssueState::Queued)
                && named != Some(issue.id.as_str())
                && dir.starts_with(&issue.dir)
        }) {
            let number = issue.number;
            return Err(Error::new(
                Code::Refused,
                format!(
                    r#"{} belongs to local issue #{number}, which has not been started. Start it with `issue: "{number}"`."#,
                    dir.display()
                ),
            ));
        }
        Ok(())
    }

    /// Every issue with its number: the short, stable one a person types,
    /// which a deletion never hands on to another issue.
    pub fn numbered_local_issues(&self) -> Result<Vec<(u64, LocalIssue)>> {
        Ok(self
            .local_issue_records()?
            .iter()
            .cloned()
            .map(|issue| (issue.number, issue))
            .collect())
    }

    pub(crate) fn local_issue_records(&self) -> Result<std::sync::Arc<[LocalIssue]>> {
        let projects = crate::projects::projects_root();
        self.read_cached(&self.issues_cache, projects.clone(), || {
            self.read_local_issues(&projects)
        })
    }

    fn read_local_issues(&self, projects: &Path) -> Result<std::sync::Arc<[LocalIssue]>> {
        let mut query = self.connection.prepare_cached(ALL_ISSUES)?;
        let rows = query.query_map([], |row| {
            let state: String = row.get(4)?;
            let record: Option<String> = row.get(5)?;
            let parse_error = |error: Box<dyn std::error::Error + Send + Sync>| {
                rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, error)
            };
            let issue = LocalIssue {
                members: Vec::new(),
                id: row.get(0)?,
                number: row.get::<_, i64>(8)?.unsigned_abs(),
                dir: std::path::PathBuf::from(row.get::<_, String>(1)?),
                title: row.get(2)?,
                body: row.get(3)?,
                state: serde_json::from_value(serde_json::Value::String(state))
                    .map_err(|e| parse_error(Box::new(e)))?,
                record: record
                    .map(|s| s.parse())
                    .transpose()
                    .map_err(|e| parse_error(Box::new(e)))?,
                session: row.get(6)?,
                error: row.get(7)?,
                schedule: row.get(9)?,
                attempts: Vec::new(),
                project: row.get(10)?,
                priority: tsumugi_model::Priority::from_rank(row.get(11)?).ok_or_else(|| {
                    rusqlite::Error::FromSqlConversionFailure(
                        11,
                        rusqlite::types::Type::Integer,
                        "an unknown priority".into(),
                    )
                })?,
                after: Vec::new(),
                bot: row.get(12)?,
                hidden: row.get(13)?,
                requester: None,
            };
            Ok(issue)
        })?;
        let mut issues = rows.collect::<std::result::Result<Vec<_>, _>>()?;
        let mut requesters = self.described_requesters(projects)?;
        let mut followed = self.followed_by_all()?;
        let mut attempts = self.attempts_all()?;
        let mut members = self.task_members_all()?;
        for issue in &mut issues {
            issue.after = followed.remove(&issue.id).unwrap_or_default();
            issue.attempts = attempts.remove(&issue.id).unwrap_or_default();
            issue.members = members.remove(&issue.id).unwrap_or_default();
            issue.requester = requesters.remove(&issue.id);
        }
        Ok(issues.into())
    }

    /// The issue `selector` names: its number, or the start of its id when
    /// no issue has that number. One that names none, or several, is
    /// refused.
    pub fn local_issue_named(&self, selector: &str) -> Result<(u64, LocalIssue)> {
        let selector = selector.trim().trim_start_matches('#');
        if selector.is_empty() {
            return Err(Error::new(Code::Invalid, "Name an issue by its number"));
        }
        let all = self.numbered_local_issues()?;
        if let Ok(number) = selector.parse::<u64>()
            && let Some(found) = all.iter().find(|(n, _)| *n == number)
        {
            return Ok(found.clone());
        }
        let prefix = selector.to_ascii_lowercase();
        let mut matching: Vec<_> = all
            .into_iter()
            .filter(|(_, issue)| issue.id.starts_with(&prefix))
            .collect();
        match matching.len() {
            0 => Err(Error::new(
                Code::NotFound,
                format!("No local issue is named {selector}"),
            )),
            1 => Ok(matching.remove(0)),
            _ => {
                let numbers: Vec<String> = matching.iter().map(|(n, _)| format!("#{n}")).collect();
                Err(Error::new(
                    Code::Invalid,
                    format!(
                        "{selector} names several issues ({}); use more of the id or a number",
                        numbers.join(", ")
                    ),
                ))
            }
        }
    }

    /// Do `action` to the issue `selector` names and hand it back as it is
    /// then, or as it was when it is deleted.
    pub fn act_on_local_issue(
        &mut self,
        selector: &str,
        action: LocalIssueAction,
    ) -> Result<(u64, LocalIssue)> {
        let (number, issue) = self.local_issue_named(selector)?;
        match action {
            LocalIssueAction::Start => self.start_local_issue(&issue.id)?,
            LocalIssueAction::Cancel => self.cancel_local_issue(&issue.id)?,
            LocalIssueAction::Retry => self.retry_local_issue(&issue.id)?,
            LocalIssueAction::Close => self.close_local_issue(&issue.id)?,
            LocalIssueAction::Done => self.done_local_issue(&issue.id)?,
            LocalIssueAction::Reopen => self.reopen_local_issue(&issue.id)?,
            LocalIssueAction::Hide => self.hide_local_issue(&issue.id, true)?,
            LocalIssueAction::Unhide => self.hide_local_issue(&issue.id, false)?,
            LocalIssueAction::Delete => {
                self.delete_local_issue(&issue.id)?;
                return Ok((number, issue));
            }
        }
        self.local_issue_named(&issue.id)
    }

    /// Reserve one request per directory before any program is started. An
    /// issue tried as attempts works in worktrees of its own and holds no
    /// directory.
    pub fn claim_local_issues(&mut self) -> Result<Vec<LocalIssue>> {
        self.claim_issues(|_| true)
    }

    /// As [`Store::claim_local_issues`], of the issues in `cleared` alone. One
    /// that came due since they were judged waits for the next look.
    pub(crate) fn claim_cleared_issues(
        &mut self,
        cleared: &std::collections::BTreeSet<String>,
    ) -> Result<Vec<LocalIssue>> {
        self.claim_issues(|id| cleared.contains(id))
    }

    fn claim_issues(&mut self, takes: impl Fn(&str) -> bool) -> Result<Vec<LocalIssue>> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut ids = due(&transaction)?;
        ids.retain(|id| takes(id));
        for id in &ids {
            transaction.execute(
                "UPDATE local_issues SET state = 'starting' WHERE id = ?1",
                [id],
            )?;
            transaction.execute("DELETE FROM held_starts WHERE issue = ?1", [id])?;
        }
        transaction.commit()?;
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(self
            .local_issue_records()?
            .iter()
            .filter(|i| ids.contains(&i.id))
            .cloned()
            .collect())
    }

    /// Take up the issue `selector` names for a session another session
    /// starts for it, as a claim does for the queue's: it is `starting` and
    /// holds its directory against the queue, whatever else works there. Only
    /// an issue that waits can be taken up.
    pub fn begin_local_issue(&mut self, selector: &str) -> Result<(u64, LocalIssue)> {
        let (number, issue) = self.local_issue_named(selector)?;
        let changed = self.connection.execute(
            "UPDATE local_issues SET state = 'starting', session = NULL, error = NULL, worked = 0
             WHERE id = ?1 AND state IN ('open', 'queued', 'failed', 'cancelled')",
            [&issue.id],
        )?;
        if changed != 1 {
            return Err(Error::new(
                Code::Refused,
                format!(
                    "Issue #{number} is {}: only an open, queued, failed or cancelled issue can be worked on",
                    issue.state.word()
                ),
            ));
        }
        self.forget_attempts(&issue.id)?;
        self.local_issue_named(&issue.id)
    }

    pub(crate) fn begin_issue_launch(
        &mut self,
        id: String,
    ) -> Result<((u64, LocalIssue), IssueStart)> {
        if !STARTS.lock().unwrap().insert(id.clone()) {
            return Err(Error::new(Code::Refused, "The issue is already starting"));
        }
        let guard = IssueStart(id);
        Ok((self.begin_local_issue(&guard.0)?, guard))
    }

    /// Link the durable record before its program can run.
    pub fn attach_local_issue(&mut self, issue: &str, session: SessionId) -> Result<()> {
        Self::attach_local_issue_in(&self.connection, issue, session)
    }

    pub(super) fn attach_local_issue_in(
        db: &rusqlite::Connection,
        issue: &str,
        session: SessionId,
    ) -> Result<()> {
        let changed = db.execute(
            "UPDATE local_issues SET session = ?2 WHERE id = ?1 AND state = 'starting' AND session IS NULL",
            params![issue, session.to_string()],
        )?;
        if changed != 1 {
            return Err(Error::new(
                Code::Refused,
                "The issue is no longer waiting for its session",
            ));
        }
        Ok(())
    }

    pub fn fail_local_issue(&mut self, id: &str, error: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE local_issues SET state = 'failed', error = ?2 WHERE id = ?1",
            params![id, error],
        )?;
        Ok(())
    }

    pub fn cancel_local_issue(&mut self, id: &str) -> Result<()> {
        self.change_local_issue(id, "cancelled", "state IN ('open', 'queued')")
    }

    pub fn start_local_issue(&mut self, id: &str) -> Result<()> {
        self.change_local_issue(id, "queued", "state = 'open'")?;
        self.forget_attempts(id)
    }

    pub fn retry_local_issue(&mut self, id: &str) -> Result<()> {
        self.change_local_issue(id, "queued", "state IN ('failed', 'cancelled')")?;
        self.forget_attempts(id)
    }

    pub fn start_local_issue_as(
        &mut self,
        id: &str,
        retry: bool,
        launch: TryAs,
        worker: TryAs,
        bot: Set<&str>,
        asker: Option<&Asker>,
    ) -> Result<()> {
        let tx = self.connection.transaction()?;
        let allowed = if retry {
            "state IN ('failed', 'cancelled')"
        } else {
            "state = 'open'"
        };
        let changed = tx.execute(
            &format!("UPDATE local_issues SET state = 'queued', session = NULL, error = NULL, worked = 0 WHERE id = ?1 AND {allowed}"),
            [id],
        )?;
        if changed != 1 {
            return Err(Error::new(
                Code::Refused,
                "The issue cannot be changed in its current state",
            ));
        }
        tx.execute("DELETE FROM issue_attempts WHERE issue = ?1", [id])?;
        let project: Option<String> = tx
            .query_row(
                "SELECT project FROM task_projects WHERE issue = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(project) = project {
            super::bots::set_task_bot(&tx, id, &project, bot)?;
            tx.execute("INSERT INTO task_launches (issue, profile, model, effort) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(issue) DO UPDATE SET profile = excluded.profile, model = excluded.model, effort = excluded.effort", params![id, launch.profile, launch.model, launch.effort])?;
            tx.execute("INSERT INTO task_worker_launches (issue, profile, model, effort) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(issue) DO UPDATE SET profile = excluded.profile, model = excluded.model, effort = excluded.effort", params![id, worker.profile, worker.model, worker.effort])?;
            // Whoever starts it now is its requester; the user, or a start
            // by a command, is none, and a task started again loses the
            // one it had.
            match asker {
                Some(asker) => Self::keep_requester(&tx, id, asker)?,
                None => Self::drop_requester(&tx, id)?,
            }
        } else {
            tx.execute("INSERT INTO issue_launches (issue, profile, model, effort) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(issue) DO UPDATE SET profile = excluded.profile, model = excluded.model, effort = excluded.effort", params![id, launch.profile, launch.model, launch.effort])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Let go of the attempts of an issue now worked where it is; their
    /// sessions and worktrees stay.
    fn forget_attempts(&mut self, id: &str) -> Result<()> {
        self.connection
            .execute("DELETE FROM issue_attempts WHERE issue = ?1", [id])?;
        Ok(())
    }

    pub fn close_local_issue(&mut self, id: &str) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE local_issues SET state = 'closed' WHERE id = ?1 AND state IN ('open', 'queued', 'failed', 'cancelled')",
            [id],
        )?;
        if changed != 1 {
            return Err(Error::new(
                Code::Refused,
                "The issue cannot be closed in its current state",
            ));
        }
        Ok(())
    }

    /// Mark done, by hand, an issue whose work was finished, in the states
    /// closing is allowed in.
    pub fn done_local_issue(&mut self, id: &str) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE local_issues SET state = 'done' WHERE id = ?1 AND state IN ('open', 'queued', 'failed', 'cancelled')",
            [id],
        )?;
        if changed != 1 {
            return Err(Error::new(
                Code::Refused,
                "The issue cannot be marked done in its current state",
            ));
        }
        Ok(())
    }

    /// Mark done the issue whose work was merged into the main checkout, from
    /// whatever state it is in: its session is done with once its branch is
    /// in, even if it still waits or has not yet been seen to end. An issue
    /// given up by closing it stays closed.
    pub fn finish_merged_local_issue(&mut self, id: &str) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE local_issues SET state = 'done', error = NULL WHERE id = ?1 AND state != 'closed'",
            [id],
        )?;
        if changed != 1 {
            return Err(Error::new(Code::Refused, "The issue is closed already"));
        }
        Ok(())
    }

    /// The issue, not closed yet, that a session working in `dir` or below
    /// it was started for.
    pub fn local_issue_worked_in(&self, dir: &Path) -> Result<Option<(u64, LocalIssue)>> {
        let sessions = self.sessions()?;
        Ok(self
            .numbered_local_issues()?
            .into_iter()
            .find(|(_, issue)| {
                let works_here = |record: &SessionId| {
                    sessions
                        .iter()
                        .any(|s| s.id == *record && s.cwd.starts_with(dir))
                };
                issue.state != LocalIssueState::Closed
                    && (issue.record.as_ref().is_some_and(works_here)
                        || issue
                            .attempts
                            .iter()
                            .any(|a| a.record.as_ref().is_some_and(works_here)))
            }))
    }

    pub fn reopen_local_issue(&mut self, id: &str) -> Result<()> {
        self.change_local_issue(
            id,
            "open",
            "state IN ('done', 'closed', 'failed', 'cancelled')",
        )
    }

    /// Take the issue off the lists, or put it back. Only the flag changes; an
    /// issue at work cannot be taken off, as it cannot be deleted.
    pub fn hide_local_issue(&mut self, id: &str, hidden: bool) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE local_issues SET hidden = ?2 WHERE id = ?1
             AND (?2 = 0 OR state NOT IN ('starting', 'running', 'waiting'))",
            params![id, hidden],
        )?;
        if changed != 1 {
            return Err(Error::new(
                Code::Refused,
                "The issue cannot be taken off the lists while it is active or absent",
            ));
        }
        Ok(())
    }

    pub fn delete_local_issue(&mut self, id: &str) -> Result<()> {
        let changed = self.connection.execute(
            "DELETE FROM local_issues WHERE id = ?1 AND state NOT IN ('starting', 'running', 'waiting')",
            [id],
        )?;
        if changed != 1 {
            return Err(Error::new(
                Code::Refused,
                "The issue cannot be deleted while it is active or absent",
            ));
        }
        Ok(())
    }

    fn change_local_issue(&mut self, id: &str, state: &str, allowed: &str) -> Result<()> {
        let changed = self.connection.execute(
            &format!("UPDATE local_issues SET state = ?2, session = NULL, error = NULL, worked = 0 WHERE id = ?1 AND {allowed}"),
            params![id, state],
        )?;
        if changed != 1 {
            return Err(Error::new(
                Code::Refused,
                "The issue cannot be changed in its current state",
            ));
        }
        if state == "queued" {
            // Started again by the user, who is no session's tool.
            Self::drop_requester(&self.connection, id)?;
        }
        Ok(())
    }

    /// Tasks with a leader which Tsumugi ended and which the terminal host
    /// no longer lists. Check their repositories before settling their state.
    pub(crate) fn ending_tasks(&self, sessions: &[Session]) -> Result<Vec<LocalIssue>> {
        let mut ending = Vec::new();
        for issue in self.local_issue_records()?.iter().filter(|issue| {
            issue.project.is_some()
                && matches!(
                    issue.state,
                    LocalIssueState::Starting | LocalIssueState::Running | LocalIssueState::Waiting
                )
                && live_session(issue.record, sessions).is_none()
        }) {
            if self.left(issue.record)? == Left::Ended {
                ending.push(issue.clone());
            }
        }
        Ok(ending)
    }

    /// Follow only a successful terminal listing; an unavailable host proves nothing.
    #[cfg(test)]
    pub fn follow_local_issues(&mut self, sessions: &[Session]) -> Result<()> {
        self.follow_local_issues_judging(sessions, None)
    }

    /// [`Self::follow_local_issues`], with `replies` the sessions whose turn
    /// that ended waits for the user's reply, as the host judged them; none
    /// when it did not, which leaves every turn that ended waiting.
    #[cfg(test)]
    pub fn follow_local_issues_judging(
        &mut self,
        sessions: &[Session],
        replies: Option<&BTreeSet<String>>,
    ) -> Result<()> {
        self.follow_local_issues_finishing(sessions, replies, None)
    }

    pub(crate) fn follow_local_issues_finishing(
        &mut self,
        sessions: &[Session],
        replies: Option<&BTreeSet<String>>,
        handoffs: Option<&crate::local_issues::pulls::Completions>,
    ) -> Result<()> {
        self.follow_issues(
            self.local_issue_records()?.iter(),
            sessions,
            replies,
            handoffs,
        )
    }

    /// Once let_go removes the rest, an exit without a screen record
    /// looks like a deliberate close. Settle just this session first.
    pub(super) fn follow_exit(&mut self, id: SessionId) -> Result<()> {
        let issues = self.local_issue_records()?;
        self.follow_issues(
            issues.iter().filter(|issue| issue.record == Some(id)),
            &[],
            None,
            None,
        )
    }

    /// Fails what the interrupted `id` was at work on, as it is not to be
    /// brought back: let go, it would look like a deliberate close too.
    pub(super) fn fail_interrupted(&mut self, id: SessionId) -> Result<()> {
        self.connection.execute(
            "UPDATE local_issues SET state = 'failed', error = ?2 WHERE session = ?1
             AND state IN ('starting', 'running', 'waiting')",
            params![id.to_string(), INTERRUPTED],
        )?;
        Ok(())
    }

    fn follow_issues<'a>(
        &mut self,
        issues: impl Iterator<Item = &'a LocalIssue>,
        sessions: &[Session],
        replies: Option<&BTreeSet<String>>,
        handoffs: Option<&crate::local_issues::pulls::Completions>,
    ) -> Result<()> {
        use crate::local_issues::pulls::Completion;

        for issue in issues {
            if issue.record.is_none() && STARTS.lock().unwrap().contains(&issue.id) {
                continue;
            }
            let (mut current, mut record) = (issue.state, issue.record);
            let again = match restarted_leader(issue, sessions) {
                None => self.resumed_as(issue, sessions)?,
                leader => leader,
            };
            if let Some(leader) = again
                && self.connection.execute(
                    "UPDATE local_issues SET state = 'running', session = ?2, error = NULL, worked = 0
                     WHERE id = ?1 AND EXISTS (SELECT 1 FROM sessions WHERE id = ?2)",
                    params![issue.id, leader.to_string()],
                )? == 1
            {
                current = LocalIssueState::Running;
                record = Some(leader);
            }
            if !matches!(
                current,
                LocalIssueState::Starting | LocalIssueState::Running | LocalIssueState::Waiting
            ) {
                continue;
            }
            if !issue.attempts.is_empty() {
                self.follow_attempts(&issue.id, sessions)?;
                continue;
            }
            let worked: bool = self.connection.query_row(
                "SELECT worked FROM local_issues WHERE id = ?1",
                [&issue.id],
                |row| row.get(0),
            )?;
            let left = self.left(record)?;
            let (state, error, worked) = followed(
                record,
                sessions,
                worked,
                current,
                left,
                issue.project.is_some(),
                replies,
            );
            let mut state = if let Some(id) = record
                && live_session(record, sessions).is_some()
                && self.budget_stop(id)?.is_some()
            {
                LocalIssueState::Waiting
            } else {
                state
            };
            let mut error = match (error, left) {
                (Some(error), Left::Lost) => Some(match self.exit_tail(record)? {
                    Some(tail) => format!("{error}. Its screen last showed: {tail}"),
                    None => error.to_owned(),
                }),
                (error, _) => error.map(str::to_owned),
            };
            let run = match (left, state) {
                (Left::Ended, LocalIssueState::Done | LocalIssueState::Failed) => {
                    self.trigger_run(&issue.id)?
                }
                _ => None,
            };
            if let Some(run) = run {
                // A run hands nothing off: its bot's report says how it ended.
                match run.report {
                    Some(report) if report.succeeded => {
                        state = LocalIssueState::Done;
                        error = None;
                    }
                    Some(_) => {
                        state = LocalIssueState::Failed;
                        error = Some("The bot reported that it could not finish".into());
                    }
                    None => {}
                }
            } else if left == Left::Ended
                && issue.project.is_some()
                && matches!(state, LocalIssueState::Done | LocalIssueState::Failed)
                && let Some(handoffs) = handoffs
            {
                match handoffs.get(&issue.id) {
                    Some(Completion::Merge) => {}
                    Some(Completion::HandedOff) => {
                        state = LocalIssueState::Done;
                        error = None;
                    }
                    Some(Completion::Missing(why)) => {
                        state = LocalIssueState::Failed;
                        error = Some(why.clone());
                    }
                    // A session ending after this pass's checks is read next time.
                    None => continue,
                }
            }
            self.connection.execute(
                "UPDATE local_issues SET state = ?2, error = ?3, worked = ?4
                 WHERE id = ?1 AND session IS ?5 AND (state IS NOT ?2 OR error IS NOT ?3 OR worked IS NOT ?4
                     OR (hidden = 1 AND ?2 IN ('starting', 'running', 'waiting')))",
                params![issue.id, state.word(), error, worked, record.map(|id| id.to_string())],
            )?;
        }
        Ok(())
    }

    /// The session at work again in the conversation the failed `issue` was
    /// worked in. A resume makes a record of its own and hands on the code.
    fn resumed_as(&self, issue: &LocalIssue, sessions: &[Session]) -> Result<Option<SessionId>> {
        let Some(record) = issue
            .record
            .filter(|_| issue.state == LocalIssueState::Failed && issue.attempts.is_empty())
        else {
            return Ok(None);
        };
        let mut query = self.connection.prepare_cached(
            "SELECT 1 FROM sessions old JOIN sessions new ON new.code = old.code
             WHERE old.id = ?1 AND new.id = ?2 AND new.rowid > old.rowid",
        )?;
        for id in sessions
            .iter()
            .filter(|s| at_work_again(s))
            .filter_map(|s| s.delegation)
        {
            if query.exists(params![record.to_string(), id.to_string()])? {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// The last lines the program of the session `record` showed as it
    /// exited on its own, joined into one.
    fn exit_tail(&self, record: Option<SessionId>) -> Result<Option<String>> {
        let Some(id) = record else {
            return Ok(None);
        };
        let tail: Option<String> = self
            .connection
            .query_row(
                "SELECT tail FROM exits WHERE session = ?1",
                [id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(tail
            .map(|tail| {
                tail.lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .collect::<Vec<_>>()
                    .join(" / ")
            })
            .filter(|tail| !tail.is_empty()))
    }

    /// How the durable record of the session `record` says it left, should
    /// the listing no longer show it.
    pub(super) fn left(&self, record: Option<SessionId>) -> Result<Left> {
        let Some(id) = record else {
            return Ok(Left::Unrecorded);
        };
        Ok(match super::session(&self.connection, id)? {
            None => Left::Unrecorded,
            Some(session) if session.interrupted => Left::Interrupted,
            Some(session) => match session.rest {
                Some(tsumugi_model::Rest::Hibernated) => Left::Not,
                Some(tsumugi_model::Rest::Exited) => Left::Lost,
                None if session.exit.is_some() => Left::Lost,
                None if session.ended => Left::Ended,
                None => Left::Not,
            },
        })
    }
}

fn at_work_again(session: &Session) -> bool {
    session.rest.is_none()
        && matches!(
            session.state,
            State::Working | State::Background | State::Awaiting | State::Waiting(_)
        )
}

/// The session at work again on an issue that failed: its own, wherever it
/// runs, or one started again in the folder of a task that failed or was
/// cancelled, which leads the task from then on. The user brings a task's
/// work back by starting its leader again there rather than by retrying it,
/// which would start yet another leader. Only a task's own folder counts for
/// that: another session in one of its worktrees does not lead it.
fn restarted_leader(issue: &LocalIssue, sessions: &[Session]) -> Option<SessionId> {
    if !issue.attempts.is_empty()
        || !matches!(
            issue.state,
            LocalIssueState::Failed | LocalIssueState::Cancelled
        )
    {
        return None;
    }
    let active = || {
        sessions
            .iter()
            .filter(|s| {
                s.cwd == issue.dir
                    && s.rest.is_none()
                    && !matches!(s.state, State::Done | State::Failed)
            })
            .filter_map(|s| s.delegation)
    };
    active()
        .find(|id| issue.project.is_some() && issue.record != Some(*id))
        .or_else(|| {
            let own = sessions
                .iter()
                .filter(|s| at_work_again(s))
                .filter_map(|s| s.delegation)
                .find(|id| issue.record == Some(*id));
            own.filter(|_| issue.state == LocalIssueState::Failed)
        })
}

/// How a session's record says it left, for one the listing does not show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Left {
    /// No session was recorded: its start was cut short.
    Unrecorded,
    /// It has not left by its record: its end is not recorded yet, or it
    /// sleeps.
    Not,
    /// It was ended from Tsumugi, by the user or by itself.
    Ended,
    /// Its terminal host stopped. A task can resume with the restored leader.
    Interrupted,
    /// Its program exited on its own.
    Lost,
}

/// How the work of the session `record` stands among `sessions`, with
/// whether it was ever seen at work: an idle screen ends the work only once
/// it was, but not a task's leader's, which waits for the user between its
/// turns and ends its task only by ending itself (`leads_a_task`), and stands
/// it as waiting only while it waits on the user: for a dialog, or for a reply
/// as `replies` judge it. A session the listing no longer shows is judged by how it `left`;
/// one whose end is not recorded yet leaves the work standing as `current`.
/// The ids of the queued issues that may be started now, the first to start
/// first: the first of each directory where none is at work.
pub(super) fn due(connection: &Connection) -> Result<Vec<String>> {
    // An issue is held back while one it follows is not finished, and one held
    // back does not hold up those behind it.
    let held = |issue: &str| {
        format!(
            "EXISTS (SELECT 1 FROM issue_after a JOIN local_issues followed ON followed.id = a.after
                 WHERE a.issue = {issue}.id AND followed.state NOT IN ('done', 'closed'))"
        )
    };
    let mut query = connection.prepare(&format!(
        "SELECT i.id FROM local_issues i WHERE i.state = 'queued'
         AND NOT EXISTS (SELECT 1 FROM local_issues active WHERE active.dir = i.dir
             AND active.state IN ('starting', 'running', 'waiting')
             AND NOT EXISTS (SELECT 1 FROM issue_attempts a WHERE a.issue = active.id))
         AND NOT EXISTS (SELECT 1 FROM local_issues earlier WHERE earlier.dir = i.dir
             AND earlier.state = 'queued'
             AND (earlier.priority, earlier.seq) < (i.priority, i.seq)
             AND NOT {earlier_held})
         AND NOT {held}
         ORDER BY i.priority, i.seq",
        held = held("i"),
        earlier_held = held("earlier"),
    ))?;
    Ok(query
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

const INTERRUPTED: &str =
    "The session start or execution was interrupted; inspect the work before retrying";

fn live_session(record: Option<SessionId>, sessions: &[Session]) -> Option<&Session> {
    let id = record?;
    sessions
        .iter()
        .find(|s| s.delegation == Some(id) && s.rest.is_none())
}

pub(super) fn followed(
    record: Option<SessionId>,
    sessions: &[Session],
    worked: bool,
    current: LocalIssueState,
    left: Left,
    leads_a_task: bool,
    replies: Option<&BTreeSet<String>>,
) -> (LocalIssueState, Option<&'static str>, bool) {
    let found = live_session(record, sessions);
    let working = found.is_some_and(|session| {
        matches!(
            session.state,
            State::Working | State::Background | State::Awaiting
        )
    });
    let state = match found.map(|s| &s.state) {
        // A task's leader ends turns while it waits for its workers and for
        // the user, so only its session's end ends the task. It waits on the
        // user only for a reply it asked; a turn ended with a report leaves
        // the task at work.
        Some(State::Done) if leads_a_task => match found {
            Some(leader) if replies.is_none_or(|r| r.contains(&leader.id)) => {
                LocalIssueState::Waiting
            }
            _ => LocalIssueState::Running,
        },
        Some(State::Idle) if leads_a_task && worked => LocalIssueState::Running,
        Some(State::Done) => LocalIssueState::Done,
        Some(State::Idle) if worked => LocalIssueState::Done,
        Some(State::Idle | State::Starting) => LocalIssueState::Starting,
        Some(State::Waiting(_)) => LocalIssueState::Waiting,
        Some(State::Failed) => LocalIssueState::Failed,
        Some(_) => LocalIssueState::Running,
        // Ending a session after its work is how its work is finished: the
        // agent asks whether to close, waiting on the user, and then closes.
        None => match left {
            Left::Not => current,
            Left::Ended if worked => LocalIssueState::Done,
            Left::Interrupted if leads_a_task => current,
            Left::Interrupted | Left::Ended | Left::Lost | Left::Unrecorded => {
                LocalIssueState::Failed
            }
        },
    };
    let error = match found {
        None if left == Left::Lost => Some(
            "The session's program exited. Check the work before restarting the session or retrying",
        ),
        None if state == LocalIssueState::Failed => Some(INTERRUPTED),
        Some(_) if state == LocalIssueState::Failed => Some("The agent reported a failure"),
        _ => None,
    };
    (state, error, worked || working)
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use tsumugi_model::{LocalIssueAction, LocalIssueState as State, NewLocalIssue, Set, TryAs};

    fn issue(dir: &str, title: &str) -> NewLocalIssue {
        NewLocalIssue {
            id: SessionId::new().to_string(),
            dir: std::env::temp_dir().join(dir.trim_start_matches('/')),
            title: title.into(),
            body: "Please implement this request.".into(),
            project: None,
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
        }
    }

    #[test]
    fn only_an_unstarted_project_task_requires_its_own_id_for_a_start() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        store.create_project("p1", "Shop", "").unwrap();
        let plain = issue("/repo", "Shared");
        store.add_local_issue(plain.clone()).unwrap();
        store.check_start_dir(&plain.dir, None).unwrap();
        let mut task = issue("/repo/task", "Task");
        task.project = Some("p1".into());
        store.add_local_issue(task.clone()).unwrap();
        let dir = &task.dir;
        assert!(store.check_start_dir(dir, Some(&plain.id)).is_err());
        store.check_start_dir(dir, Some(&task.id)).unwrap();
        store
            .check_start_dir(&plain.dir.join("task2"), None)
            .unwrap();
        store.close_local_issue(&task.id).unwrap();
        store.check_start_dir(dir, None).unwrap();
        store.reopen_local_issue(&task.id).unwrap();
        store.done_local_issue(&task.id).unwrap();
        store.check_start_dir(dir, None).unwrap();
        store.reopen_local_issue(&task.id).unwrap();
        store.begin_local_issue(&task.id).unwrap();
        store.check_start_dir(dir, None).unwrap();
    }

    #[test]
    fn following_an_unchanged_issue_keeps_the_cached_listing() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let issue = issue("/active", "Active");
        store.add_local_issue(issue.clone()).unwrap();
        store.start_local_issue(&issue.id).unwrap();
        assert_eq!(store.claim_local_issues().unwrap().len(), 1);
        let (record, _) = store
            .register(super::super::tests::new(None, "active"))
            .unwrap();
        store.attach_local_issue(&issue.id, record).unwrap();
        let shown = [tsumugi_model::testing::session("active")
            .delegation(record)
            .state(tsumugi_model::State::Working)
            .build()];
        store.follow_local_issues(&shown).unwrap();
        let before = store.local_issue_records().unwrap();
        assert_eq!(before[0].state, State::Running);
        store.follow_local_issues(&shown).unwrap();
        assert!(std::sync::Arc::ptr_eq(
            &before,
            &store.local_issue_records().unwrap()
        ));
    }

    fn failed_project_task() -> tsumugi_model::LocalIssue {
        tsumugi_model::LocalIssue {
            hidden: false,
            id: "task".into(),
            number: 0,
            dir: std::env::temp_dir().join("task-leader"),
            title: "Task".into(),
            body: String::new(),
            state: State::Failed,
            record: Some(SessionId::new()),
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            project: Some("project".into()),
            members: Vec::new(),
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
            requester: None,
        }
    }

    #[test]
    fn a_failed_issue_follows_its_session_working_again_in_a_worktree_or_resumed_there() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        for project in [None, Some("p1".to_owned())] {
            if project.is_some() {
                store.create_project("p1", "Shop", "").unwrap();
            }
            let failed = NewLocalIssue {
                project: project.clone(),
                ..issue("/tasks/worked", "Audit")
            };
            store.add_local_issue(failed.clone()).unwrap();
            store.begin_local_issue(&failed.id).unwrap();
            let (worker, _) = store
                .register(super::super::tests::new(None, "worker"))
                .unwrap();
            store.attach_local_issue(&failed.id, worker).unwrap();
            let at = |record: SessionId, state: tsumugi_model::State| {
                [tsumugi_model::testing::session("w")
                    .delegation(record)
                    .cwd("/elsewhere/worktree")
                    .state(state)
                    .build()]
            };
            let stood = |store: &Store| {
                let issue = store.local_issue_named(&failed.id).unwrap().1;
                (issue.state, issue.record)
            };
            let working = tsumugi_model::State::Working;
            store
                .follow_local_issues(&at(worker, tsumugi_model::State::Failed))
                .unwrap();
            assert_eq!(stood(&store), (State::Failed, Some(worker)));
            store
                .follow_local_issues(&at(worker, working.clone()))
                .unwrap();
            assert_eq!(stood(&store), (State::Running, Some(worker)));
            store
                .follow_local_issues(&at(worker, tsumugi_model::State::Failed))
                .unwrap();

            let code = store
                .sessions()
                .unwrap()
                .into_iter()
                .find(|s| s.id == worker)
                .unwrap()
                .code;
            let (stranger, _) = store
                .register(super::super::tests::new(None, "stranger"))
                .unwrap();
            store
                .follow_local_issues(&at(stranger, working.clone()))
                .unwrap();
            assert_eq!(stood(&store), (State::Failed, Some(worker)));
            let (resumed, _) = store
                .register(NewSession {
                    code: Some(code),
                    ..super::super::tests::new(None, "worker")
                })
                .unwrap();
            store
                .follow_local_issues(&at(resumed, tsumugi_model::State::Idle))
                .unwrap();
            assert_eq!(stood(&store), (State::Failed, Some(worker)));
            store.follow_local_issues(&at(resumed, working)).unwrap();
            assert_eq!(stood(&store), (State::Running, Some(resumed)));
        }
    }

    #[test]
    fn restarting_a_failed_leader_requires_the_same_live_record_to_work_again() {
        let issue = failed_project_task();
        for state in [
            tsumugi_model::State::Working,
            tsumugi_model::State::Background,
            tsumugi_model::State::Awaiting,
            tsumugi_model::State::Waiting(tsumugi_model::Wait::Permission),
        ] {
            let session = tsumugi_model::testing::session("leader")
                .delegation(issue.record.unwrap())
                .cwd(issue.dir.clone())
                .state(state)
                .build();
            assert_eq!(super::restarted_leader(&issue, &[session]), issue.record);
        }
        for session in [
            tsumugi_model::testing::session("exited")
                .delegation(issue.record.unwrap())
                .cwd(issue.dir.clone())
                .working()
                .rest(tsumugi_model::Rest::Exited)
                .build(),
            tsumugi_model::testing::session("hibernated")
                .delegation(issue.record.unwrap())
                .cwd(issue.dir.clone())
                .state(tsumugi_model::State::Idle)
                .rest(tsumugi_model::Rest::Hibernated)
                .build(),
            tsumugi_model::testing::session("idle")
                .delegation(issue.record.unwrap())
                .cwd(issue.dir.clone())
                .state(tsumugi_model::State::Idle)
                .build(),
        ] {
            assert_eq!(super::restarted_leader(&issue, &[session]), None);
        }
    }

    #[test]
    fn restarting_a_cancelled_record_does_not_revive_it_but_a_new_leader_still_can() {
        let mut issue = failed_project_task();
        issue.state = State::Cancelled;
        let old = issue.record.unwrap();
        let cancelled = tsumugi_model::testing::session("old")
            .delegation(old)
            .cwd(issue.dir.clone())
            .working()
            .build();
        assert_eq!(super::restarted_leader(&issue, &[cancelled]), None);

        let new = SessionId::new();
        let restarted = tsumugi_model::testing::session("new")
            .delegation(new)
            .cwd(issue.dir.clone())
            .state(tsumugi_model::State::Starting)
            .build();
        assert_eq!(super::restarted_leader(&issue, &[restarted]), Some(new));
    }

    fn queue(store: &mut Store, new: NewLocalIssue) {
        let id = new.id.clone();
        store.add_local_issue(new).unwrap();
        store.start_local_issue(&id).unwrap();
    }

    #[test]
    fn editing_an_open_issue_preserves_other_fields_and_rejects_started_work() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let new = issue("/tasks/a", "Before");
        store.add_local_issue(new.clone()).unwrap();
        let before = store.local_issue_named(&new.id).unwrap().1;
        store
            .edit_local_issue(&new.id, Some("After".into()), Some("New body".into()))
            .unwrap();
        let after = store.local_issue_named(&new.id).unwrap().1;
        let mut expected = before;
        expected.title = "After".into();
        expected.body = "New body".into();
        assert_eq!(after, expected);
        store.start_local_issue(&new.id).unwrap();
        assert!(
            store
                .edit_local_issue(&new.id, Some("Too late".into()), None)
                .is_err()
        );
        assert_eq!(store.local_issue_named(&new.id).unwrap().1.title, "After");
    }

    #[test]
    fn selecting_launches_when_starting_and_retrying_a_saved_issue_is_atomic() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let saved = issue("/work", "Review");
        store.add_local_issue(saved.clone()).unwrap();
        let launch = TryAs::parse("review:opus").unwrap();
        let worker = TryAs::parse("codex:gpt-5").unwrap();
        store
            .start_local_issue_as(
                &saved.id,
                false,
                launch.clone(),
                worker.clone(),
                Set::Keep,
                None,
            )
            .unwrap();
        assert_eq!(store.local_issue_launch(&saved.id).unwrap(), launch);
        assert!(
            store
                .start_local_issue_as(
                    &saved.id,
                    false,
                    TryAs::default(),
                    TryAs::default(),
                    Set::Keep,
                    None
                )
                .is_err()
        );
        assert_eq!(store.local_issue_launch(&saved.id).unwrap(), launch);
        store.fail_local_issue(&saved.id, "failed").unwrap();
        store
            .start_local_issue_as(&saved.id, true, TryAs::default(), worker, Set::Keep, None)
            .unwrap();
        assert_eq!(
            store.local_issue_launch(&saved.id).unwrap(),
            TryAs::default()
        );
        store.create_project("p1", "EC", "").unwrap();
        let task = NewLocalIssue {
            project: Some("p1".into()),
            ..issue("/task", "Task")
        };
        store.add_local_issue(task.clone()).unwrap();
        let leader = TryAs::parse("review:opus").unwrap();
        let worker = TryAs::parse("codex:gpt-5").unwrap();
        store
            .start_local_issue_as(
                &task.id,
                false,
                leader.clone(),
                worker.clone(),
                Set::Keep,
                None,
            )
            .unwrap();
        assert_eq!(store.local_issue_launch(&task.id).unwrap(), leader);
        let kept: (Option<String>, Option<String>) = store
            .connection
            .query_row(
                "SELECT profile, model FROM task_worker_launches WHERE issue = ?1",
                [&task.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(kept, (worker.profile, worker.model));
    }

    #[test]
    fn a_task_keeps_the_efforts_its_leader_and_worker_start_at() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        let mut store = Store::open(&path).unwrap();
        store.create_project("p1", "EC", "").unwrap();
        let task = NewLocalIssue {
            project: Some("p1".into()),
            ..issue("/tasks/a", "Review")
        };
        let with = |word: &str, effort: &str| TryAs {
            effort: Some(effort.into()),
            ..TryAs::parse(word).unwrap()
        };
        let (leader, worker) = (with("review:opus", "max"), with("codex:gpt-5", "low"));
        store
            .add_project_task(task.clone(), leader.clone(), worker.clone(), None)
            .unwrap();
        drop(store);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.local_issue_launch(&task.id).unwrap(), leader);
        let worker_effort: Option<String> = store
            .connection
            .query_row(
                "SELECT effort FROM task_worker_launches WHERE issue = ?1",
                [&task.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(worker_effort, worker.effort);
    }

    #[test]
    fn editing_a_project_issue_keeps_its_scope_and_launch_settings() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        store.create_project("p1", "EC", "").unwrap();
        let task = NewLocalIssue {
            project: Some("p1".into()),
            ..issue("/tasks/a", "Before")
        };
        let leader = TryAs::parse("review:opus").unwrap();
        let worker = TryAs::parse("codex:gpt-5").unwrap();
        store
            .add_project_task(task.clone(), leader.clone(), worker.clone(), None)
            .unwrap();
        store
            .connection
            .execute(
                "UPDATE local_issues SET state = 'open' WHERE id = ?1",
                [&task.id],
            )
            .unwrap();
        assert!(
            store
                .edit_local_issue(
                    &task.id,
                    Some("A title that is far too long to fit".into()),
                    None
                )
                .is_err()
        );
        store
            .edit_local_issue(&task.id, None, Some("Changed".into()))
            .unwrap();
        let saved = store.local_issue_named(&task.id).unwrap().1;
        assert_eq!(saved.project.as_deref(), Some("p1"));
        assert_eq!(saved.title, "Before");
        assert_eq!(saved.body, "Changed");
        assert_eq!(store.local_issue_launch(&task.id).unwrap(), leader);
        let kept: (Option<String>, Option<String>) = store
            .connection
            .query_row(
                "SELECT profile, model FROM task_worker_launches WHERE issue = ?1",
                [&task.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(kept, (worker.profile, worker.model));
    }

    #[test]
    fn the_queue_keeps_a_tasks_launches_across_replaying_a_migration_and_retrying() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        let mut store = Store::open(&path).unwrap();
        store.create_project("p1", "EC", "").unwrap();
        let task = NewLocalIssue {
            project: Some("p1".into()),
            ..issue("/tasks/a", "Review")
        };
        let launch = TryAs::parse("review:opus").unwrap();
        let worker = TryAs::parse("codex:gpt-5").unwrap();
        store
            .add_project_task(task.clone(), launch.clone(), worker.clone(), None)
            .unwrap();
        store
            .connection
            .pragma_update(None, "user_version", SCHEMA_VERSION - 1)
            .unwrap();
        drop(store);

        let mut store = Store::open(&path).unwrap();
        let claimed = store.claim_local_issues().unwrap();
        assert_eq!(claimed[0].id, task.id);
        assert_eq!(store.local_issue_launch(&task.id).unwrap(), launch);
        store
            .add_project_task(task.clone(), launch.clone(), worker.clone(), None)
            .unwrap();
        assert!(store.claim_local_issues().unwrap().is_empty());
        let other = TryAs::parse("review:sonnet").unwrap();
        assert!(
            store
                .add_project_task(task.clone(), other, worker.clone(), None)
                .is_err()
        );
        assert!(
            store
                .add_project_task(task.clone(), launch.clone(), TryAs::default(), None)
                .is_err()
        );
        store.fail_local_issue(&task.id, "Try again").unwrap();
        store.retry_local_issue(&task.id).unwrap();
        assert_eq!(store.claim_local_issues().unwrap()[0].id, task.id);
        assert_eq!(store.local_issue_launch(&task.id).unwrap(), launch);
    }

    #[test]
    fn a_task_keeps_its_project_and_an_archived_or_missing_project_takes_none() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        store.create_project("p1", "EC", "").unwrap();
        let task = NewLocalIssue {
            project: Some("p1".into()),
            ..issue("/tasks/a", "会員編集")
        };
        store.add_local_issue(task.clone()).unwrap();
        let (_, kept) = store.local_issue_named(&task.id).unwrap();
        assert_eq!(kept.project.as_deref(), Some("p1"));
        assert_eq!(
            store.local_issue_launch(&task.id).unwrap(),
            TryAs::default()
        );
        let missing = NewLocalIssue {
            project: Some("nope".into()),
            ..issue("/tasks/b", "Lost")
        };
        assert_eq!(
            store.add_local_issue(missing).unwrap_err().code,
            Code::NotFound
        );
        store.archive_project("p1", true).unwrap();
        let archived = NewLocalIssue {
            project: Some("p1".into()),
            ..issue("/tasks/c", "Late")
        };
        assert_eq!(
            store.add_local_issue(archived).unwrap_err().code,
            Code::Refused
        );
        let long = NewLocalIssue {
            project: Some("p1".into()),
            ..issue("/tasks/d", &"会".repeat(26))
        };
        let refused = store.add_local_issue(long).unwrap_err();
        assert_eq!(refused.code, Code::Invalid);
        assert!(
            refused.message.contains("25 characters"),
            "{}",
            refused.message
        );
        let plain = issue("/project", "No project");
        store.add_local_issue(plain.clone()).unwrap();
        assert_eq!(store.local_issue_named(&plain.id).unwrap().1.project, None);
    }

    #[test]
    fn taking_an_issue_off_changes_nothing_of_it_but_the_flag_and_refuses_work_at_hand() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        for state in State::ALL {
            let new = issue("/project", "kept request");
            store.add_local_issue(new.clone()).unwrap();
            store
                .connection
                .execute(
                    "UPDATE local_issues SET state = ?2, error = 'old error', worked = 1 WHERE id = ?1",
                    params![new.id, state.word()],
                )
                .unwrap();
            let before = store.local_issue_named(&new.id).unwrap().1;
            assert!(!before.hidden, "{state:?} is listed to begin with");
            let hidden = store.hide_local_issue(&new.id, true);
            assert_eq!(hidden.is_ok(), state.can_hide(), "hiding from {state:?}");
            let after = store.local_issue_named(&new.id).unwrap().1;
            let mut expected = before.clone();
            expected.hidden = state.can_hide();
            assert_eq!(after, expected, "only the flag changes from {state:?}");
            store.hide_local_issue(&new.id, false).unwrap();
            assert_eq!(store.local_issue_named(&new.id).unwrap().1, before);
            store
                .connection
                .execute("DELETE FROM local_issues WHERE id = ?1", [&new.id])
                .unwrap();
        }
        assert!(store.hide_local_issue("missing", true).is_err());
    }

    #[test]
    fn an_issue_taken_off_is_listed_again_when_it_is_reopened_or_worked_again_and_not_otherwise() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let hidden = |store: &Store, id: &str| store.local_issue_named(id).unwrap().1.hidden;
        let make_in = |store: &mut Store, dir: &str, state: &str| {
            let new = issue(dir, "hidden request");
            store.add_local_issue(new.clone()).unwrap();
            store
                .connection
                .execute(
                    "UPDATE local_issues SET state = ?2 WHERE id = ?1",
                    params![new.id, state],
                )
                .unwrap();
            store.hide_local_issue(&new.id, true).unwrap();
            new.id
        };
        let make = |store: &mut Store, state: &str| make_in(store, "/project", state);
        // Nothing but working it again or reopening it lists it.
        let id = make(&mut store, "open");
        store.close_local_issue(&id).unwrap();
        assert!(hidden(&store, &id), "closing leaves it off");
        let id = make(&mut store, "queued");
        store.cancel_local_issue(&id).unwrap();
        assert!(hidden(&store, &id), "cancelling leaves it off");
        store.retry_local_issue(&id).unwrap();
        assert!(!hidden(&store, &id), "retrying lists it");
        let id = make(&mut store, "done");
        store.reopen_local_issue(&id).unwrap();
        assert!(!hidden(&store, &id), "reopening lists it");
        let id = make(&mut store, "open");
        store.start_local_issue(&id).unwrap();
        assert!(!hidden(&store, &id), "starting lists it");
        let id = make_in(&mut store, "/elsewhere", "queued");
        let claimed = store.claim_local_issues().unwrap();
        assert!(claimed.iter().any(|claimed| claimed.id == id));
        assert!(!hidden(&store, &id), "the queue taking it up lists it");
        let id = make(&mut store, "failed");
        store.begin_local_issue(&id).unwrap();
        assert!(!hidden(&store, &id), "a session taking it up lists it");
        let id = make(&mut store, "open");
        store
            .start_local_issue_as(
                &id,
                false,
                TryAs::default(),
                TryAs::default(),
                Set::Keep,
                None,
            )
            .unwrap();
        assert!(!hidden(&store, &id), "starting it as chosen lists it");
    }

    #[test]
    fn an_issue_taken_off_still_holds_back_the_issues_that_follow_it() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let first = issue("/project", "first");
        let mut second = issue("/project", "second");
        store.add_local_issue(first.clone()).unwrap();
        second.after = vec![first.id.clone()];
        store.add_local_issue(second.clone()).unwrap();
        store.hide_local_issue(&first.id, true).unwrap();
        store.start_local_issue(&second.id).unwrap();
        assert!(store.claim_local_issues().unwrap().is_empty());
    }

    #[test]
    fn a_database_from_before_taking_off_lists_every_issue() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        {
            let mut store = Store::open(&path).unwrap();
            store.add_local_issue(issue("/project", "old")).unwrap();
            store
                .connection
                .execute_batch(
                    "DROP TRIGGER local_issues_listed_again;
                     ALTER TABLE local_issues DROP COLUMN hidden;
                     PRAGMA user_version = 33;",
                )
                .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let issues = store.local_issues().unwrap();
        assert_eq!(issues.len(), 1);
        assert!(!issues[0].hidden);
    }

    #[test]
    fn close_reopen_and_delete_respect_issue_states_and_never_start_work() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        for state in [
            "open",
            "queued",
            "starting",
            "running",
            "waiting",
            "done",
            "failed",
            "cancelled",
            "closed",
        ] {
            for action in ["close", "done", "reopen", "delete"] {
                let new = issue("/project", "kept request");
                store.add_local_issue(new.clone()).unwrap();
                store.connection.execute(
                    "UPDATE local_issues SET state = ?2, error = 'old error', worked = 1 WHERE id = ?1",
                    params![new.id, state],
                ).unwrap();
                let allowed = match action {
                    "close" | "done" => {
                        matches!(state, "open" | "queued" | "failed" | "cancelled")
                    }
                    "reopen" => matches!(state, "done" | "failed" | "cancelled" | "closed"),
                    _ => !matches!(state, "starting" | "running" | "waiting"),
                };
                let value: State = serde_json::from_value(serde_json::json!(state)).unwrap();
                let offered = match action {
                    "close" | "done" => value.can_close(),
                    "reopen" => value.can_reopen(),
                    _ => value.can_delete(),
                };
                assert_eq!(offered, allowed, "{action} offered from {state}");
                let result = match action {
                    "close" => store.close_local_issue(&new.id),
                    "done" => store.done_local_issue(&new.id),
                    "reopen" => store.reopen_local_issue(&new.id),
                    _ => store.delete_local_issue(&new.id),
                };
                assert_eq!(result.is_ok(), allowed, "{action} from {state}");
                let found = store
                    .local_issues()
                    .unwrap()
                    .into_iter()
                    .find(|i| i.id == new.id);
                if allowed && action == "delete" {
                    assert!(found.is_none());
                } else {
                    let found = found.unwrap();
                    assert_eq!(found.title, new.title);
                    assert_eq!(found.body, new.body);
                    assert_eq!(found.dir, new.dir);
                    let expected = if !allowed {
                        state
                    } else if action == "close" {
                        "closed"
                    } else if action == "done" {
                        "done"
                    } else {
                        "open"
                    };
                    assert_eq!(found.state.word(), expected);
                    if allowed && action == "reopen" {
                        assert!(found.error.is_none());
                        assert!(found.record.is_none());
                    }
                }
                store
                    .connection
                    .execute("DELETE FROM local_issues WHERE id = ?1", [&new.id])
                    .unwrap();
            }
        }
        assert!(store.claim_local_issues().unwrap().is_empty());
        assert!(store.close_local_issue("missing").is_err());
        assert!(store.done_local_issue("missing").is_err());
        assert!(store.reopen_local_issue("missing").is_err());
        assert!(store.delete_local_issue("missing").is_err());
    }

    #[test]
    fn saved_issues_wait_for_start_even_after_reopening_and_do_not_block_selected_work() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let first = issue("/project", "research notes");
        let second = issue("/project", "selected work");
        store.add_local_issue(first.clone()).unwrap();
        store.add_local_issue(second.clone()).unwrap();
        assert!(store.claim_local_issues().unwrap().is_empty());
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.local_issues().unwrap()[0].state, State::Open);
        store.start_local_issue(&second.id).unwrap();
        assert!(store.start_local_issue(&second.id).is_err());
        assert_eq!(store.claim_local_issues().unwrap()[0].id, second.id);
        assert_eq!(store.local_issues().unwrap()[0].state, State::Open);
        assert!(store.start_local_issue(&second.id).is_err());
        store.cancel_local_issue(&first.id).unwrap();
        store.retry_local_issue(&first.id).unwrap();
    }

    #[test]
    fn upgrading_keeps_previously_authorized_queued_issues_and_new_issues_wait_for_start() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let old = issue("/project", "already queued");
        queue(&mut store, old.clone());
        store
            .connection
            .pragma_update(None, "user_version", 9)
            .unwrap();
        drop(store);
        let mut store = Store::open(&path).unwrap();
        store
            .add_local_issue(issue("/project", "new request"))
            .unwrap();
        let all = store.local_issues().unwrap();
        assert_eq!(all[0].state, State::Queued);
        assert_eq!(all[1].state, State::Open);
        assert_eq!(store.claim_local_issues().unwrap()[0].id, old.id);
    }

    #[test]
    fn an_issue_survives_reopening_and_duplicate_submission_is_idempotent() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let new = issue("/project", "日本語の依頼");
        store.add_local_issue(new.clone()).unwrap();
        store.add_local_issue(new.clone()).unwrap();
        let mut changed = new;
        changed.body = "a different request".into();
        assert!(store.add_local_issue(changed).is_err());
        drop(store);
        let all = Store::open(&path).unwrap().local_issues().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].title, "日本語の依頼");
        assert_eq!(all[0].state, State::Open);
    }

    #[test]
    fn claiming_is_fifo_per_directory_and_other_directories_can_start() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let first = issue("/project", "first");
        let second = issue("/project", "second");
        let other = issue("/other", "other");
        for new in [first.clone(), second.clone(), other.clone()] {
            queue(&mut store, new);
        }
        let claimed = store.claim_local_issues().unwrap();
        assert_eq!(
            claimed.iter().map(|i| &i.id).collect::<Vec<_>>(),
            [&first.id, &other.id]
        );
        assert!(store.claim_local_issues().unwrap().is_empty());
        store
            .fail_local_issue(&first.id, "agent unavailable")
            .unwrap();
        assert_eq!(store.claim_local_issues().unwrap()[0].id, second.id);
    }

    #[test]
    fn empty_requests_are_refused_and_only_queued_issues_can_be_cancelled() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        assert!(store.add_local_issue(issue("/project", " \n ")).is_err());
        let queued = issue("/project", "queued");
        queue(&mut store, queued.clone());
        store.cancel_local_issue(&queued.id).unwrap();
        assert!(store.claim_local_issues().unwrap().is_empty());
        store.retry_local_issue(&queued.id).unwrap();
        assert_eq!(store.claim_local_issues().unwrap().len(), 1);
        assert!(store.cancel_local_issue(&queued.id).is_err());
        assert!(store.retry_local_issue(&queued.id).is_err());
    }

    #[test]
    fn a_start_interrupted_by_host_replacement_is_not_replayed() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let new = issue("/project", "interrupted");
        queue(&mut store, new.clone());
        store.claim_local_issues().unwrap();
        drop(store);
        let mut store = Store::open(&path).unwrap();
        store.follow_local_issues(&[]).unwrap();
        let all = store.local_issues().unwrap();
        assert_eq!(all[0].state, State::Failed);
        assert!(all[0].error.is_some());
        assert!(store.claim_local_issues().unwrap().is_empty());
    }

    #[test]
    fn a_work_whose_program_exited_says_what_its_screen_last_showed() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let new = issue("/project", "exits");
        queue(&mut store, new.clone());
        store.claim_local_issues().unwrap();
        let record = store
            .register(NewSession {
                parent: None,
                agent: Agent::Claude,
                profile: ProfileId::builtin(Agent::Claude),
                home: None,
                name: "lead".into(),
                cwd: "/project".into(),
                launch: Settings::default(),
                model: None,
                permissions: tsumugi_model::AgentPermissions::Default,
                started_ms: 1,
                name_given: true,
                code: None,
            })
            .unwrap()
            .0;
        store.attach_local_issue(&new.id, record).unwrap();
        store.attach(record, 42, None).unwrap();
        store
            .follow_local_issues(&[tsumugi_model::testing::session("work")
                .delegation(record)
                .state(tsumugi_model::State::Working)
                .build()])
            .unwrap();
        store
            .exit(
                record,
                Some(tsumugi_model::Exit {
                    at_ms: 2,
                    tail: "Error: sandbox required but unavailable\n  Refusing to start".into(),
                }),
            )
            .unwrap();
        store
            .follow_local_issues(&crate::restore::resting(&store.rested().unwrap()))
            .unwrap();
        let (_, failed) = store.local_issue_named(&new.id).unwrap();
        assert_eq!(failed.state, State::Failed);
        let error = failed.error.unwrap();
        assert!(
            error.ends_with("Error: sandbox required but unavailable / Refusing to start"),
            "{error}"
        );
    }

    fn worked_task(store: &mut Store) -> (NewLocalIssue, SessionId) {
        store.create_project("p1", "EC", "").unwrap();
        let task = NewLocalIssue {
            project: Some("p1".into()),
            ..issue("/tasks/a", "Improve search")
        };
        queue(store, task.clone());
        store.claim_local_issues().unwrap();
        let id = store
            .register(super::super::tests::new(None, "lead"))
            .unwrap()
            .0;
        store.attach(id, 42, None).unwrap();
        store.attach_local_issue(&task.id, id).unwrap();
        store
            .follow_local_issues(&[tsumugi_model::testing::session("lead")
                .delegation(id)
                .state(tsumugi_model::State::Working)
                .build()])
            .unwrap();
        (task, id)
    }

    #[test]
    fn a_listed_exit_fails_a_worked_task_until_its_leader_restarts() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let (task, id) = worked_task(&mut store);
        store
            .exit(
                id,
                Some(tsumugi_model::Exit {
                    at_ms: 2,
                    tail: "out of memory".into(),
                }),
            )
            .unwrap();
        store
            .follow_local_issues(&crate::restore::resting(&store.rested().unwrap()))
            .unwrap();
        let failed = store.local_issue_named(&task.id).unwrap().1;
        assert_eq!(failed.state, State::Failed);
        let error = failed.error.unwrap();
        assert!(
            error.contains("exited") && error.contains("out of memory"),
            "{error}"
        );
        let by = store
            .register(super::super::tests::new(None, "back"))
            .unwrap()
            .0;
        store.brought_back(id, by).unwrap();
        let mut back = tsumugi_model::testing::session("back")
            .delegation(by)
            .state(tsumugi_model::State::Working)
            .build();
        back.cwd = task.dir;
        store.follow_local_issues(&[back]).unwrap();
        let resumed = store.local_issue_named(&task.id).unwrap().1;
        assert_eq!(resumed.state, State::Running);
        assert_eq!(resumed.record, Some(by));
        assert!(resumed.error.is_none());
    }

    #[test]
    fn a_sleeping_or_interrupted_leader_keeps_its_task_until_restored() {
        for sleep in [true, false] {
            let directory = tempfile::tempdir().unwrap();
            let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
            let (task, id) = worked_task(&mut store);
            if sleep {
                store.hibernate(id).unwrap();
            } else {
                store.interrupt(id).unwrap();
            }
            store
                .follow_local_issues(&crate::restore::resting(&store.rested().unwrap()))
                .unwrap();
            assert_eq!(
                store.local_issue_named(&task.id).unwrap().1.state,
                State::Running
            );
            let by = store
                .register(super::super::tests::new(None, "back"))
                .unwrap()
                .0;
            store.brought_back(id, by).unwrap();
            store.follow_local_issues(&[]).unwrap();
            let resumed = store.local_issue_named(&task.id).unwrap().1;
            assert_eq!(resumed.state, State::Running);
            assert_eq!(resumed.record, Some(by));
        }
    }

    #[test]
    fn an_interrupted_leader_let_go_fails_its_task() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let (task, id) = worked_task(&mut store);
        store.interrupt(id).unwrap();
        store.follow_local_issues(&[]).unwrap();
        store.let_go(id).unwrap();
        store.follow_local_issues(&[]).unwrap();
        let failed = store.local_issue_named(&task.id).unwrap().1;
        assert_eq!(failed.state, State::Failed);
        assert!(failed.error.unwrap().contains("interrupted"));
    }

    #[test]
    fn a_failed_task_follows_a_leader_started_again_in_its_folder() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        store.create_project("p1", "EC", "").unwrap();
        let task = NewLocalIssue {
            project: Some("p1".into()),
            ..issue("/tasks/a", "会員編集")
        };
        let plain = issue("/tasks/b", "not a task");
        queue(&mut store, task.clone());
        queue(&mut store, plain.clone());
        store.claim_local_issues().unwrap();
        store.follow_local_issues(&[]).unwrap();
        assert!(
            store
                .local_issues()
                .unwrap()
                .iter()
                .all(|i| i.state == State::Failed)
        );
        let leader = |store: &mut Store, dir: std::path::PathBuf, state: tsumugi_model::State| {
            let record = store
                .register(NewSession {
                    parent: None,
                    agent: Agent::Claude,
                    profile: ProfileId::builtin(Agent::Claude),
                    home: None,
                    name: "lead".into(),
                    cwd: dir.clone(),
                    launch: Settings::default(),
                    model: None,
                    permissions: tsumugi_model::AgentPermissions::Default,
                    started_ms: 1,
                    name_given: true,
                    code: None,
                })
                .unwrap()
                .0;
            let mut session = tsumugi_model::testing::session("a").build();
            session.state = state;
            session.cwd = dir;
            session.delegation = Some(record);
            session
        };
        let below = leader(
            &mut store,
            task.dir.join("api"),
            tsumugi_model::State::Working,
        );
        store.follow_local_issues(&[below]).unwrap();
        assert_eq!(
            store.local_issue_named(&task.id).unwrap().1.state,
            State::Failed
        );
        let again = leader(&mut store, task.dir.clone(), tsumugi_model::State::Working);
        store
            .follow_local_issues(std::slice::from_ref(&again))
            .unwrap();
        let (_, followed) = store.local_issue_named(&task.id).unwrap();
        assert_eq!(followed.state, State::Running);
        assert_eq!(followed.record, again.delegation);
        assert!(followed.error.is_none());
        let mut same_leader = again;
        same_leader.state = tsumugi_model::State::Failed;
        store
            .follow_local_issues(std::slice::from_ref(&same_leader))
            .unwrap();
        assert_eq!(
            store.local_issue_named(&task.id).unwrap().1.state,
            State::Failed
        );
        same_leader.state = tsumugi_model::State::Working;
        store.follow_local_issues(&[same_leader]).unwrap();
        let (_, resumed) = store.local_issue_named(&task.id).unwrap();
        assert_eq!(resumed.state, State::Running);
        assert!(resumed.error.is_none());
        let stray = leader(&mut store, plain.dir.clone(), tsumugi_model::State::Working);
        store.follow_local_issues(&[stray]).unwrap();
        assert_eq!(
            store.local_issue_named(&plain.id).unwrap().1.state,
            State::Failed
        );
    }

    #[test]
    fn a_waiting_session_holds_its_directory_until_its_turn_finishes() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let first = issue("/project", "first");
        let second = issue("/project", "second");
        queue(&mut store, first.clone());
        queue(&mut store, second.clone());
        store.claim_local_issues().unwrap();
        let record = store
            .register(NewSession {
                parent: None,
                agent: Agent::Claude,
                profile: ProfileId::builtin(Agent::Claude),
                home: None,
                name: "first".into(),
                cwd: "/project".into(),
                launch: Settings::default(),
                model: None,
                permissions: tsumugi_model::AgentPermissions::Default,
                started_ms: 1,
                name_given: true,
                code: None,
            })
            .unwrap()
            .0;
        store.attach_local_issue(&first.id, record).unwrap();
        store.attach(record, 15, None).unwrap();
        let mut session = tsumugi_model::testing::session("f")
            .waiting(tsumugi_model::Wait::Permission)
            .build();
        session.delegation = Some(record);
        store.follow_local_issues(&[session.clone()]).unwrap();
        let all = store.local_issues().unwrap();
        assert_eq!(all[0].state, State::Waiting);
        assert_eq!(
            all[0].session.as_deref(),
            Some("0000000000000000000000000000000f")
        );
        assert!(store.claim_local_issues().unwrap().is_empty());
        assert!(store.retry_local_issue(&first.id).is_err());
        session.state = tsumugi_model::State::Done;
        store.follow_local_issues(&[session.clone()]).unwrap();
        assert_eq!(store.local_issues().unwrap()[0].state, State::Done);
        assert_eq!(store.claim_local_issues().unwrap()[0].id, second.id);
        store.reopen_local_issue(&first.id).unwrap();
        store.follow_local_issues(&[session]).unwrap();
        let reopened = &store.local_issues().unwrap()[0];
        assert_eq!(reopened.state, State::Open);
        assert!(reopened.record.is_none());
        assert!(reopened.session.is_none());
        assert!(store.known(record).is_ok());
        assert!(store.claim_local_issues().unwrap().is_empty());
        store.close_local_issue(&first.id).unwrap();
        store.delete_local_issue(&first.id).unwrap();
        assert!(store.known(record).is_ok());
        store.fail_local_issue(&second.id, "finished").unwrap();
        store.delete_local_issue(&second.id).unwrap();
        assert!(store.local_issues().unwrap().is_empty());
    }

    #[test]
    fn a_second_store_cannot_claim_the_same_issue_and_environments_keep_separate_queues() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("one.sqlite3");
        let mut one = Store::open(&path).unwrap();
        let mut also_one = Store::open(&path).unwrap();
        queue(&mut one, issue("/project", "one"));
        assert_eq!(one.claim_local_issues().unwrap().len(), 1);
        assert!(also_one.claim_local_issues().unwrap().is_empty());
        let mut other = Store::open(&directory.path().join("other.sqlite3")).unwrap();
        queue(&mut other, issue("/project", "other"));
        assert_eq!(other.claim_local_issues().unwrap().len(), 1);
    }

    #[test]
    fn an_existing_database_gains_an_empty_queue_without_losing_sessions() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let record = store
            .register(NewSession {
                parent: None,
                agent: Agent::Claude,
                profile: ProfileId::builtin(Agent::Claude),
                home: None,
                name: "existing".into(),
                cwd: "/project".into(),
                launch: Settings::default(),
                model: None,
                permissions: tsumugi_model::AgentPermissions::Default,
                started_ms: 1,
                name_given: true,
                code: None,
            })
            .unwrap()
            .0;
        store
            .connection
            .execute_batch("DROP TABLE local_issues; PRAGMA user_version = 8;")
            .unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.known(record).unwrap().name, "existing");
        assert!(store.local_issues().unwrap().is_empty());
    }

    #[test]
    fn an_idle_screen_finishes_only_after_work_was_seen_and_remembers_that_across_restarts() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let new = issue("/project", "screen agent");
        queue(&mut store, new.clone());
        store.claim_local_issues().unwrap();
        let record = store
            .register(NewSession {
                parent: None,
                agent: Agent::Claude,
                profile: ProfileId::builtin(Agent::Claude),
                home: None,
                name: "screen agent".into(),
                cwd: "/project".into(),
                launch: Settings::default(),
                model: None,
                permissions: tsumugi_model::AgentPermissions::Default,
                started_ms: 1,
                name_given: true,
                code: None,
            })
            .unwrap()
            .0;
        store.attach_local_issue(&new.id, record).unwrap();
        let mut session = tsumugi_model::testing::session("screen").build();
        session.delegation = Some(record);
        store.follow_local_issues(&[session.clone()]).unwrap();
        assert_ne!(store.local_issues().unwrap()[0].state, State::Done);
        session.state = tsumugi_model::State::Working;
        store.follow_local_issues(&[session.clone()]).unwrap();
        drop(store);
        let mut store = Store::open(&path).unwrap();
        session.state = tsumugi_model::State::Idle;
        store.follow_local_issues(&[session]).unwrap();
        assert_eq!(store.local_issues().unwrap()[0].state, State::Done);
    }

    /// What `followed` makes of a session in `state`, for an issue worked
    /// before, and of a task's leader or of a plain issue's agent.
    fn followed_as(state: tsumugi_model::State, left: super::Left, task: bool) -> (State, bool) {
        let record = SessionId::new();
        let mut session = tsumugi_model::testing::session("a").build();
        session.state = state;
        session.delegation = Some(record);
        let sessions = [session];
        let (state, _, worked) = super::followed(
            Some(record),
            &sessions,
            true,
            State::Running,
            left,
            task,
            None,
        );
        (state, worked)
    }

    #[test]
    fn a_task_stays_at_work_while_its_leader_waits_between_turns() {
        for between in [tsumugi_model::State::Idle, tsumugi_model::State::Done] {
            let (state, worked) = followed_as(between.clone(), super::Left::Not, true);
            assert!(state.is_active() && worked, "{between:?} {state:?}");
            // The agent of a plain issue is done with it as its turn ends.
            assert_eq!(followed_as(between, super::Left::Not, false).0, State::Done);
        }
    }

    /// What `followed` makes of a task's leader whose turn ended, when the
    /// host judged that the sessions in `replies` wait for the user's reply.
    fn leader_with(state: tsumugi_model::State, replies: &[&str]) -> State {
        let record = SessionId::new();
        let mut session = tsumugi_model::testing::session("leader").build();
        session.state = state;
        session.delegation = Some(record);
        let replies = replies.iter().map(|id| id.to_string()).collect();
        super::followed(
            Some(record),
            &[session],
            true,
            State::Running,
            super::Left::Not,
            true,
            Some(&replies),
        )
        .0
    }

    #[test]
    fn a_task_whose_leader_waits_for_a_reply_or_on_a_dialog_stands_as_waiting() {
        assert_eq!(
            leader_with(tsumugi_model::State::Done, &["leader"]),
            State::Waiting
        );
        for dialog in [tsumugi_model::Wait::Permission, tsumugi_model::Wait::Input] {
            assert_eq!(
                leader_with(tsumugi_model::State::Waiting(dialog), &[]),
                State::Waiting
            );
        }
    }

    #[test]
    fn a_task_s_leader_reporting_the_end_of_a_turn_leaves_the_task_running() {
        // Judged as a report, or an idle screen, it waits for no one.
        for between in [tsumugi_model::State::Done, tsumugi_model::State::Idle] {
            let state = leader_with(between.clone(), &[]);
            assert_eq!(state, State::Running, "{between:?}");
            assert!(state.is_active(), "the task is still at work");
        }
        // A host that does not judge leaves a turn that ended waiting.
        let (state, _) = followed_as(tsumugi_model::State::Done, super::Left::Not, true);
        assert_eq!(state, State::Waiting);
    }

    #[test]
    fn a_task_whose_leader_waits_for_its_workers_leaves_the_task_running() {
        for at_work in [
            tsumugi_model::State::Working,
            tsumugi_model::State::Awaiting,
            tsumugi_model::State::Background,
        ] {
            assert_eq!(
                followed_as(at_work.clone(), super::Left::Not, true).0,
                State::Running,
                "{at_work:?}"
            );
        }
    }

    #[test]
    fn a_task_ends_when_its_leader_s_session_ends() {
        let ended = |left, worked| {
            let (state, _, _) = super::followed(
                Some(SessionId::new()),
                &[],
                worked,
                State::Waiting,
                left,
                true,
                None,
            );
            state
        };
        assert_eq!(ended(super::Left::Ended, true), State::Done);
        assert_eq!(ended(super::Left::Lost, true), State::Failed);
        assert_eq!(ended(super::Left::Not, true), State::Waiting);
    }

    #[test]
    fn a_task_keeps_working_after_a_handoff_and_its_end_controls_the_dependent_queue() {
        use crate::local_issues::pulls::Completion;
        use tsumugi_model::github::{LinkedPull, PullKey, PullStage};

        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        store.create_project("p1", "EC", "").unwrap();
        let make_task = |title| NewLocalIssue {
            project: Some("p1".into()),
            ..issue(&format!("/tasks/{title}"), title)
        };
        let done = make_task("Delivered");
        let missed = make_task("Undelivered");
        let next = NewLocalIssue {
            after: vec![done.id.clone()],
            ..make_task("Follow-up")
        };
        for task in [&done, &missed, &next] {
            queue(&mut store, task.clone());
        }
        let claimed = store.claim_local_issues().unwrap();
        assert_eq!(claimed.len(), 2);
        let (first, _) = store
            .register(crate::delegation::store::tests::new(None, "first"))
            .unwrap();
        let (second, _) = store
            .register(crate::delegation::store::tests::new(None, "second"))
            .unwrap();
        store.attach_local_issue(&done.id, first).unwrap();
        store.attach_local_issue(&missed.id, second).unwrap();
        let draft = LinkedPull {
            key: PullKey {
                repository: "org/api".into(),
                number: 1,
            },
            title: "Deliver".into(),
            url: "https://github.com/org/api/pull/1".into(),
            stage: Some(PullStage::Draft),
            stale: false,
        };
        store
            .keep_linked_pull(&done.id, "/api".as_ref(), "feature", "abc", &draft)
            .unwrap();
        assert!(
            store
                .local_issue_named(&done.id)
                .unwrap()
                .1
                .state
                .is_active()
        );
        assert!(store.claim_local_issues().unwrap().is_empty());
        store.end(first).unwrap();
        store.end(second).unwrap();
        let error = "Missing pull request handoff: api".to_string();
        let settlements = [
            (done.id.clone(), Completion::HandedOff),
            (missed.id.clone(), Completion::Missing(error.clone())),
        ]
        .into();
        store
            .follow_local_issues_finishing(&[], None, Some(&settlements))
            .unwrap();
        assert_eq!(
            store.local_issue_named(&done.id).unwrap().1.state,
            State::Done
        );
        let failed = store.local_issue_named(&missed.id).unwrap().1;
        assert_eq!(failed.state, State::Failed);
        assert_eq!(failed.error, Some(error));
        assert_eq!(store.linked_pulls().unwrap()[&done.id], [draft]);
        assert_eq!(store.claim_local_issues().unwrap()[0].id, next.id);
    }

    #[test]
    fn issues_have_short_numbers_that_a_deletion_does_not_hand_on() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let [one, two] = ["one", "two"].map(|title| issue("/project", title));
        store.add_local_issue(one.clone()).unwrap();
        store.add_local_issue(two.clone()).unwrap();
        store.delete_local_issue(&two.id).unwrap();
        let three = issue("/project", "three");
        store.add_local_issue(three.clone()).unwrap();
        let numbers: Vec<_> = store
            .numbered_local_issues()
            .unwrap()
            .into_iter()
            .map(|(number, issue)| (number, issue.id))
            .collect();
        assert_eq!(numbers, [(1, one.id), (3, three.id)]);
        // The window is told the same numbers, on the issues themselves.
        let told: Vec<_> = store
            .local_issues()
            .unwrap()
            .into_iter()
            .map(|issue| issue.number)
            .collect();
        assert_eq!(told, [1, 3]);
    }

    fn named(store: &Store, selector: &str) -> std::result::Result<String, Error> {
        store
            .local_issue_named(selector)
            .map(|(_, issue)| issue.title)
    }

    #[test]
    fn an_issue_is_named_by_its_number_or_by_a_unique_prefix_of_its_id() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let mut one = issue("/project", "one");
        let mut two = issue("/project", "two");
        one.id = "ab12".to_owned() + &"0".repeat(28);
        two.id = "ab34".to_owned() + &"0".repeat(28);
        for new in [one.clone(), two.clone()] {
            store.add_local_issue(new).unwrap();
        }
        assert_eq!(named(&store, "2").unwrap(), "two");
        assert_eq!(named(&store, "#1").unwrap(), "one");
        assert_eq!(named(&store, "ab3").unwrap(), "two");
        assert_eq!(named(&store, "AB12").unwrap(), "one");
        assert_eq!(named(&store, &two.id).unwrap(), "two");
        let ambiguous = named(&store, "ab").unwrap_err();
        assert_eq!(ambiguous.code, Code::Invalid);
        assert!(ambiguous.message.contains("#1") && ambiguous.message.contains("#2"));
        for selector in ["9", "ff", "", "  ", "ab12/"] {
            let error = named(&store, selector).unwrap_err();
            assert!(
                matches!(error.code, Code::NotFound | Code::Invalid),
                "{selector:?}"
            );
        }
        assert_eq!(named(&store, "9").unwrap_err().code, Code::NotFound);
    }

    #[test]
    fn a_number_wins_over_an_id_that_starts_with_the_same_digits() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let mut one = issue("/project", "one");
        let mut two = issue("/project", "two");
        one.id = "2".to_owned() + &"0".repeat(31);
        two.id = "1".to_owned() + &"0".repeat(31);
        store.add_local_issue(one).unwrap();
        store.add_local_issue(two).unwrap();
        assert_eq!(named(&store, "1").unwrap(), "one");
        assert_eq!(named(&store, "10").unwrap(), "two");
    }

    #[test]
    fn an_action_changes_the_issue_named_and_hands_it_back() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        store.add_local_issue(issue("/project", "kept")).unwrap();
        let mut act = |action| {
            store
                .act_on_local_issue("1", action)
                .map(|(_, issue)| issue.state)
        };
        assert_eq!(act(LocalIssueAction::Start).unwrap(), State::Queued);
        assert_eq!(act(LocalIssueAction::Cancel).unwrap(), State::Cancelled);
        assert_eq!(act(LocalIssueAction::Retry).unwrap(), State::Queued);
        assert_eq!(act(LocalIssueAction::Close).unwrap(), State::Closed);
        assert_eq!(act(LocalIssueAction::Reopen).unwrap(), State::Open);
        assert_eq!(act(LocalIssueAction::Done).unwrap(), State::Done);
        assert_eq!(act(LocalIssueAction::Reopen).unwrap(), State::Open);
        assert_eq!(act(LocalIssueAction::Delete).unwrap(), State::Open);
        assert_eq!(
            store
                .act_on_local_issue("1", LocalIssueAction::Close)
                .unwrap_err()
                .code,
            Code::NotFound
        );
    }

    #[test]
    fn a_session_takes_up_an_issue_that_is_open_queued_failed_or_cancelled_and_no_other() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let mut new = issue("/project", "taken up");
        // `9` below names no number; an id starting with it would be named
        // by its prefix instead.
        new.id.replace_range(..1, "a");
        let id = new.id.clone();
        store.add_local_issue(new).unwrap();
        let stand = |store: &mut Store, state: &str| {
            store
                .connection
                .execute(
                    "UPDATE local_issues SET state = ?2 WHERE id = ?1",
                    params![id, state],
                )
                .unwrap();
        };
        for state in ["open", "queued", "failed", "cancelled"] {
            stand(&mut store, state);
            let (number, taken) = store.begin_local_issue("1").unwrap();
            assert_eq!((number, taken.state), (1, State::Starting), "{state}");
        }
        for state in ["starting", "running", "waiting", "done", "closed"] {
            stand(&mut store, state);
            let refused = store.begin_local_issue("1").unwrap_err();
            assert_eq!(refused.code, Code::Refused, "{state}");
        }
        assert_eq!(
            store.begin_local_issue("9").unwrap_err().code,
            Code::NotFound
        );
    }

    #[test]
    fn an_issue_taken_up_holds_its_directory_against_the_queue_and_keeps_its_session_across_restarts()
     {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let (taken, waiting) = (issue("/project", "taken"), issue("/project", "waiting"));
        store.add_local_issue(taken.clone()).unwrap();
        queue(&mut store, waiting.clone());
        let (_, begun) = store.begin_local_issue("1").unwrap();
        let record = store
            .register(NewSession {
                parent: None,
                agent: Agent::Claude,
                profile: ProfileId::builtin(Agent::Claude),
                home: None,
                name: "taken".into(),
                cwd: "/project".into(),
                launch: Settings::default(),
                model: None,
                permissions: tsumugi_model::AgentPermissions::Default,
                started_ms: 1,
                name_given: true,
                code: None,
            })
            .unwrap()
            .0;
        store.attach_local_issue(&begun.id, record).unwrap();
        store.attach(record, 15, None).unwrap();

        assert!(store.claim_local_issues().unwrap().is_empty());
        drop(store);
        let store = Store::open(&path).unwrap();
        let kept = &store.local_issues().unwrap()[0];
        assert_eq!(kept.record, Some(record));
        assert_eq!(
            kept.session.as_deref(),
            Some("0000000000000000000000000000000f")
        );
    }

    fn worked_in(store: &mut Store, title: &str, dir: &str) -> (String, SessionId) {
        let new = issue(dir, title);
        let id = new.id.clone();
        store.add_local_issue(new).unwrap();
        let (_, begun) = store.begin_local_issue(&id).unwrap();
        let record = store
            .register(NewSession {
                parent: None,
                agent: Agent::Claude,
                profile: ProfileId::builtin(Agent::Claude),
                home: None,
                name: title.into(),
                cwd: dir.into(),
                launch: Settings::default(),
                model: None,
                permissions: tsumugi_model::AgentPermissions::Default,
                started_ms: 1,
                name_given: true,
                code: None,
            })
            .unwrap()
            .0;
        store.attach_local_issue(&begun.id, record).unwrap();
        (id, record)
    }

    #[test]
    fn the_issue_a_session_in_a_worktree_works_on_is_found_by_the_worktree() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        worked_in(&mut store, "elsewhere", "/project-wt/other");
        worked_in(&mut store, "here", "/project-wt/here");

        let (number, found) = store
            .local_issue_worked_in(Path::new("/project-wt/here"))
            .unwrap()
            .unwrap();

        assert_eq!((number, found.title.as_str()), (2, "here"));
        assert!(
            store
                .local_issue_worked_in(Path::new("/project-wt/none"))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn an_issue_closed_already_is_not_the_one_a_worktree_works_on() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let (id, _) = worked_in(&mut store, "closed", "/project-wt/here");
        store
            .connection
            .execute(
                "UPDATE local_issues SET state = 'closed' WHERE id = ?1",
                [&id],
            )
            .unwrap();

        assert!(
            store
                .local_issue_worked_in(Path::new("/project-wt/here"))
                .unwrap()
                .is_none()
        );
        assert_eq!(
            store.finish_merged_local_issue(&id).unwrap_err().code,
            Code::Refused
        );
        assert_eq!(store.local_issue_named(&id).unwrap().1.state, State::Closed);
    }

    #[test]
    fn a_merged_issue_is_marked_done_whatever_state_its_session_left_it_in() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        for state in [
            "open",
            "queued",
            "starting",
            "running",
            "waiting",
            "done",
            "failed",
            "cancelled",
        ] {
            let (id, _) = worked_in(&mut store, state, "/project-wt/here");
            store
                .connection
                .execute(
                    "UPDATE local_issues SET state = ?2 WHERE id = ?1",
                    params![id, state],
                )
                .unwrap();

            store.finish_merged_local_issue(&id).unwrap();

            let finished = store.local_issue_named(&id).unwrap().1;
            assert_eq!(finished.state, State::Done, "{state}");
        }
    }

    #[test]
    fn an_issue_at_work_is_neither_closed_marked_done_nor_deleted_by_name() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        queue(&mut store, issue("/project", "busy"));
        store.claim_local_issues().unwrap();
        for action in [
            LocalIssueAction::Close,
            LocalIssueAction::Done,
            LocalIssueAction::Delete,
        ] {
            let error = store.act_on_local_issue("1", action).unwrap_err();
            assert_eq!(error.code, Code::Refused, "{}", action.word());
        }
        assert_eq!(store.local_issues().unwrap()[0].state, State::Starting);
    }

    /// An issue claimed and worked by a session, which the listing last
    /// showed waiting on the user, as it is when it asks whether to close.
    fn worked_then_waiting(store: &mut Store) -> SessionId {
        let new = issue("/project", "worked");
        queue(store, new.clone());
        store.claim_local_issues().unwrap();
        let record = store
            .register(NewSession {
                parent: None,
                agent: Agent::Claude,
                profile: ProfileId::builtin(Agent::Claude),
                home: None,
                name: "worked".into(),
                cwd: "/project".into(),
                launch: Settings::default(),
                model: None,
                permissions: tsumugi_model::AgentPermissions::Default,
                started_ms: 1,
                name_given: true,
                code: None,
            })
            .unwrap()
            .0;
        store.attach_local_issue(&new.id, record).unwrap();
        let mut session = tsumugi_model::testing::session("w").working().build();
        session.delegation = Some(record);
        store.follow_local_issues(&[session.clone()]).unwrap();
        session.state = tsumugi_model::State::Waiting(tsumugi_model::Wait::Input);
        store.follow_local_issues(&[session]).unwrap();
        assert_eq!(store.local_issues().unwrap()[0].state, State::Waiting);
        record
    }

    #[test]
    fn a_session_ended_after_its_work_leaves_its_issue_done() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let record = worked_then_waiting(&mut store);
        store.end(record).unwrap();
        store.follow_local_issues(&[]).unwrap();
        let issue = &store.local_issues().unwrap()[0];
        assert_eq!(issue.state, State::Done);
        assert!(issue.error.is_none());
    }

    #[test]
    fn a_session_gone_before_its_end_is_recorded_leaves_its_issue_as_it_stood() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        worked_then_waiting(&mut store);
        store.follow_local_issues(&[]).unwrap();
        assert_eq!(store.local_issues().unwrap()[0].state, State::Waiting);
    }

    #[test]
    fn a_session_interrupted_after_its_work_fails_its_issue() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        let record = worked_then_waiting(&mut store);
        store.interrupt(record).unwrap();
        store.follow_local_issues(&[]).unwrap();
        let issue = &store.local_issues().unwrap()[0];
        assert_eq!(issue.state, State::Failed);
        assert!(issue.error.is_some());
    }
}
