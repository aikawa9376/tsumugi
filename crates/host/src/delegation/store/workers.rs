//! The sessions a session opened to supervise, and what they tell it: a
//! report of their own, or that they stopped without making one.
use std::collections::{HashMap, HashSet};

use rusqlite::{OptionalExtension, TransactionBehavior, params};
use tsumugi_model::ended::WorkReport;
use tsumugi_model::{Rest, Session as Shown, SessionId, State};

use super::requesters::Owners;
use super::{
    Code, Error, Message, MessageId, Result, Session, Store, insert_kind, session, waiting_message,
};

/// What `workers.event` holds once the worker reported itself: the last word,
/// after which nothing more is said of it.
pub(super) const REPORTED: &str = "reported";
/// What it holds once the worker's session ended without a report.
pub(super) const ENDED: &str = "ended";
/// What it holds once the worker put a question to its opener and has not
/// worked on since an answer reached it.
pub(super) const ASKING: &str = "asking";

/// What it holds once the worker stood idle without having been seen to work:
/// a first turn done since is still told.
const UNWORKED: &str = "unworked";

/// How a worker stands, as far as it is told of.
#[derive(Debug, PartialEq, Eq)]
enum Standing {
    Working,
    /// The turn ended and nothing but work it started runs on; shown so only
    /// once it has run on for a while.
    Lingering,
    /// The turn ended; whether its agent reported it done, which tells that a
    /// turn was made even when its work was never seen.
    TurnEnded {
        done: bool,
    },
    /// What it waits on, and what its screen or its question says of it.
    Waiting(String, Option<String>),
    Failed,
    Ended,
}

impl Standing {
    fn key(&self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Lingering => "lingering",
            Self::TurnEnded { .. } => "turn_ended",
            Self::Waiting(..) => "waiting",
            Self::Failed => "failed",
            Self::Ended => ENDED,
        }
    }

    /// How the tree shows a worker, `lingering` when it has stood in the
    /// background for a while; none while it only starts.
    fn of(state: &State, lingering: bool, detail: Option<&String>) -> Option<Self> {
        match state {
            State::Starting => None,
            State::Background if lingering => Some(Self::Lingering),
            // One waiting in `wait` has not stopped: a message brings it back.
            State::Working | State::Background | State::Awaiting => Some(Self::Working),
            State::Idle => Some(Self::TurnEnded { done: false }),
            State::Done => Some(Self::TurnEnded { done: true }),
            State::Waiting(wait) => Some(Self::Waiting(wait.to_string(), detail.cloned())),
            State::Failed => Some(Self::Failed),
        }
    }

    /// What `workers.event` holds once this follows `was`.
    fn event(&self, was: &str) -> &'static str {
        match self {
            Self::TurnEnded { done: false } if matches!(was, "" | UNWORKED) => UNWORKED,
            _ => self.key(),
        }
    }

    /// What its opener is told on moving to this from `was`, if anything: a
    /// turn that ends is told only after the worker worked, or when its
    /// agent says it is done, and a worker that still works behind its turn
    /// has not stopped until that has gone on for a while.
    fn told(&self, was: &str) -> Option<String> {
        let body = match self {
            Self::Working => return None,
            Self::TurnEnded { done }
                if matches!(was, "working" | "waiting")
                    || *done && matches!(was, "" | UNWORKED) =>
            {
                "worker_stopped\nevent: turn_ended\nThe worker's turn ended and it made no report. \
                 It may be waiting for a next prompt: read its console, or ask it."
                    .to_owned()
            }
            Self::TurnEnded { .. } => return None,
            Self::Lingering if matches!(was, "working" | "waiting") => {
                "worker_stopped\nevent: turn_ended\nThe worker's turn ended and it made no report, \
                 but work it started (a background shell or a subagent) still runs behind it, \
                 so it may stay busy for long. Read its console, or ask it."
                    .to_owned()
            }
            Self::Lingering => return None,
            Self::Waiting(wait, detail) => {
                let mut body = format!(
                    "worker_stopped\nevent: waiting\nThe worker waits on the user ({wait}). \
                     It cannot go on until the user answers in its console.\n"
                );
                if let Some(detail) = detail {
                    body.push_str(detail);
                    body.push('\n');
                }
                body.trim_end().to_owned()
            }
            Self::Failed => "worker_stopped\nevent: failed\noutcome: failed\n\
                 The agent of the worker reported a failure."
                .to_owned(),
            Self::Ended => "worker_stopped\nevent: ended\noutcome: failed\n\
                 The worker's session ended before it reported."
                .to_owned(),
        };
        Some(body)
    }
}

/// What is known of the workers besides how the tree shows them.
#[derive(Debug, Default)]
pub struct Hints {
    /// What each worker that waits on the user waits for.
    pub waiting: HashMap<SessionId, String>,
    /// Why each worker that cannot use Tsumugi's MCP tools cannot.
    pub mcp: HashMap<SessionId, crate::delegation::reach::NoMcp>,
}

/// What a worker's report says, as its opener reads it.
pub(super) fn report(outcome: &str, summary: &str, files: &[String]) -> String {
    let mut body = format!("worker_done\noutcome: {outcome}\nsummary: {summary}\n");
    if !files.is_empty() {
        body.push_str("files modified:\n");
        for file in files {
            body.push_str(&format!("- {file}\n"));
        }
    }
    body
}

/// The report `body` was made of by [`report`]; none for another word of a
/// worker.
pub(super) fn read_report(body: &str, at_ms: u64) -> Option<WorkReport> {
    let (outcome, said) = body
        .strip_prefix("worker_done\noutcome: ")?
        .split_once("\nsummary: ")?;
    let said = said.strip_suffix('\n').unwrap_or(said);
    let files = |list: &str| -> Option<Vec<String>> {
        list.lines()
            .map(|line| line.strip_prefix("- ").map(str::to_owned))
            .collect()
    };
    // The summary may hold such a line of its own; only a list to the end is
    // the files.
    let (summary, files) = said
        .rsplit_once("\nfiles modified:\n")
        .and_then(|(summary, list)| Some((summary, files(list)?)))
        .unwrap_or((said, Vec::new()));
    Some(WorkReport {
        succeeded: outcome == "succeeded",
        summary: summary.into(),
        files,
        at_ms,
    })
}

impl Store {
    /// Records that the session that opened `worker` supervises it.
    pub fn supervise(&mut self, worker: SessionId) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let record = session(&transaction, worker)?
            .ok_or_else(|| Error::new(Code::NotFound, "the session is unknown"))?;
        if record.parent.is_none() {
            return Err(Error::new(
                Code::Refused,
                "only a session another session opened can be supervised",
            ));
        }
        transaction.execute(
            "INSERT OR IGNORE INTO workers (session, event) VALUES (?1, '')",
            [worker.to_string()],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Records that the session that supervises `worker` ends it itself, so
    /// its session ending is not told to that session as a failure. A worker
    /// that reported, or that nobody supervises, is left as it is.
    pub fn release_worker(&mut self, worker: SessionId) -> Result<()> {
        self.connection.execute(
            "UPDATE workers SET event = ?2 WHERE session = ?1 AND event != ?3",
            params![worker.to_string(), ENDED, REPORTED],
        )?;
        Ok(())
    }

    /// Tells the session that opened `worker` how its work ended, once: a
    /// report that is refused leaves the worker free to make it again.
    pub fn report_done(
        &mut self,
        worker: SessionId,
        outcome: &str,
        summary: &str,
        files: &[String],
    ) -> Result<MessageId> {
        if !matches!(outcome, "succeeded" | "failed") {
            return Err(Error::new(
                Code::Invalid,
                "the outcome is succeeded or failed",
            ));
        }
        let summary = summary.trim();
        if summary.is_empty() {
            return Err(Error::new(Code::Invalid, "the summary is empty"));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(event) = event_of(&transaction, worker)? else {
            // Not a worker: the leader of a task a session queued reports to
            // that session instead.
            drop(transaction);
            return self.report_for_leader(worker, outcome, summary, files);
        };
        if event == REPORTED {
            return Err(Error::new(Code::Refused, "this session already reported"));
        }
        let opener = opener_of(&transaction, worker, &mut Owners::default())?;
        if opener.ended {
            return Err(Error::new(
                Code::Refused,
                format!("{} has ended and cannot be told", opener.name),
            ));
        }
        let id = insert_kind(
            &transaction,
            worker,
            opener.id,
            "worker",
            &report(outcome, summary, files),
        )?;
        transaction.execute(
            "UPDATE workers SET event = ?2 WHERE session = ?1",
            params![worker.to_string(), REPORTED],
        )?;
        transaction.commit()?;
        Ok(id)
    }

    /// Looks at how the tree shows each worker that has not reported, and
    /// tells its opener once of each stop: the turn ending after work, a
    /// dialog holding it, a failure, or its session ending. What was told is
    /// recorded in the same step as the message, so none is told twice.
    ///
    /// `lingering` are the workers that have stood in the background so long
    /// that their turn is told as ended.
    pub fn follow_workers(
        &mut self,
        shown: &[Shown],
        lingering: &HashSet<SessionId>,
    ) -> Result<()> {
        self.follow_workers_with(shown, lingering, &Hints::default())
    }

    /// As [`Self::follow_workers`], with what is known of the workers that
    /// the tree does not show.
    pub fn follow_workers_with(
        &mut self,
        shown: &[Shown],
        lingering: &HashSet<SessionId>,
        hints: &Hints,
    ) -> Result<()> {
        // A read outside the write transaction can only rule out work.
        if !super::budget::notices_pending(&self.connection)?
            && worker_changes(&self.connection, shown, lingering, hints)?.is_empty()
        {
            return Ok(());
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut owners = Owners::default();
        super::budget::retry_notices(&transaction, &mut owners)?;
        for (worker, was, standing) in worker_changes(&transaction, shown, lingering, hints)? {
            if let Some(mut body) = standing.told(&was) {
                // A worker that cannot reach Tsumugi's MCP server cannot
                // report: its supervisor is told why it stopped silent. One
                // held at a dialog may only not have connected yet.
                if let Some(lacking) = hints.mcp.get(&worker).filter(|lacking| {
                    !(lacking.may_be_early() && matches!(standing, Standing::Waiting(..)))
                }) {
                    body.push('\n');
                    body.push_str(lacking.told());
                }
                let opener = opener_of(&transaction, worker, &mut owners)?;
                if !opener.ended {
                    insert_kind(&transaction, worker, opener.id, "worker", &body)?;
                } else if owners.may_pass_on(&transaction, &opener, None)? {
                    // Told once its bot has a Home Chat again.
                    continue;
                }
            }
            transaction.execute(
                "UPDATE workers SET event = ?2 WHERE session = ?1",
                params![worker.to_string(), standing.event(&was)],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Whether `supervisor` has a worker it opened still at work: one starting
    /// or working, not one that reported, ended, stopped or waits on the user.
    /// Its turn then waits on that worker, not on the user.
    pub fn has_working_workers(&self, supervisor: SessionId) -> Result<bool> {
        self.has_workers(supervisor, true)
    }

    fn has_workers(&self, supervisor: SessionId, working: bool) -> Result<bool> {
        let mut query = self.connection.prepare_cached(
            "SELECT DISTINCT child.parent FROM workers w JOIN sessions child ON child.id=w.session
             JOIN sessions opener ON opener.id=child.parent
             WHERE child.ended=0 AND (child.parent=?1 OR opener.ended=1)
             AND CASE WHEN ?2 THEN w.event IN ('',?3,?4) ELSE w.event NOT IN (?5,?6) END",
        )?;
        let mut parents = query.query(params![
            supervisor.to_string(),
            working,
            Standing::Working.key(),
            Standing::Lingering.key(),
            REPORTED,
            ENDED
        ])?;
        let mut owners = Owners::cached(self);
        while let Some(row) = parents.next()? {
            let parent = row.get::<_, String>(0)?.parse().map_err(Error::storage)?;
            if owners.holder(&self.connection, &self.known(parent)?, None)? == Some(supervisor) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// A worker waiting on its own workers does not yet owe a report.
    pub fn owes_report(&self, worker: SessionId) -> Result<bool> {
        Ok(event_of(&self.connection, worker)?
            .is_some_and(|event| !matches!(event.as_str(), REPORTED | ENDED | ASKING))
            && !self.has_workers(worker, false)?)
    }

    /// Whether `session` is one that answers to another for its work, and
    /// so is asked to keep its timeline: a worker a session supervises that
    /// has not reported or ended, the leader of a task that has not reported,
    /// or a session working a local issue. Any other session is nobody's to
    /// ask.
    pub fn answers_with_timeline(&self, session: SessionId) -> Result<bool> {
        let id = session.to_string();
        let supervised: Option<String> = self
            .connection
            .query_row(
                "SELECT event FROM workers WHERE session = ?1",
                [&id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(event) = supervised {
            return Ok(event != REPORTED && event != ENDED);
        }
        Ok(self.connection.query_row(
            "SELECT EXISTS (
                 SELECT 1 FROM local_issues i
                 LEFT JOIN task_requesters r ON r.issue = i.id
                 WHERE i.session = ?1 AND i.state IN ('starting', 'running', 'waiting')
                   AND COALESCE(r.reported, 0) = 0)
             OR EXISTS (
                 SELECT 1 FROM issue_attempts a
                 WHERE a.session = ?1 AND a.state IN ('starting', 'running', 'waiting'))",
            [&id],
            |row| row.get(0),
        )?)
    }

    /// Takes the oldest message waiting for `recipient` as delivered, with
    /// its sender: what its agent reads in place of hearing it between its
    /// turns.
    pub fn take_next(
        &mut self,
        recipient: SessionId,
    ) -> Result<Option<(Message, Option<Session>)>> {
        let mut first = None;
        self.take_fitting(recipient, 1, |message, sender| {
            first = Some((message, sender));
            Ok(true)
        })?;
        Ok(first)
    }

    /// Commit only the prefix the caller could encode in its reply.
    pub(in crate::delegation) fn take_fitting(
        &self,
        recipient: SessionId,
        limit: usize,
        mut fits: impl FnMut(Message, Option<Session>) -> Result<bool>,
    ) -> Result<()> {
        let transaction =
            rusqlite::Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        let mut consult = None;
        for _ in 0..limit {
            let Some(message) = waiting_message(&transaction, recipient, &self.reservations)?
            else {
                break;
            };
            let id = message.id;
            let sender = message
                .sender
                .map(|id| session(&transaction, id))
                .transpose()?
                .flatten();
            if !fits(message, sender)? {
                break;
            }
            transaction.execute(
                "UPDATE messages SET delivered = 1 WHERE id = ?1",
                [id.to_string()],
            )?;
            super::budget::note_delivery(&transaction, recipient)?;
            consult = super::messages::consultation(&transaction, id)?;
            if consult.is_some() {
                break;
            }
        }
        transaction.commit()?;
        if let Some(sender) = consult {
            super::messages::begin_consult(recipient, sender);
        }
        Ok(())
    }
}

fn worker_changes(
    db: &rusqlite::Connection,
    shown: &[Shown],
    lingering: &HashSet<SessionId>,
    hints: &Hints,
) -> Result<Vec<(SessionId, String, Standing)>> {
    let workers: Vec<(String, String)> = {
        let mut statement = db.prepare_cached(
            "SELECT session, event FROM workers WHERE event NOT IN (?1, ?2) ORDER BY rowid",
        )?;
        statement
            .query_map([REPORTED, ENDED], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    let mut changes = Vec::new();
    for (worker, was) in workers {
        let worker: SessionId = worker.parse().map_err(Error::storage)?;
        let Some(record) = session(db, worker)? else {
            continue;
        };
        // Asleep, not ended: it is woken as the same worker.
        if record.rest == Some(Rest::Hibernated) {
            continue;
        }
        if !record.ended && super::budget::stopped(db, worker)?.is_some() {
            continue;
        }
        let standing = if record.ended {
            Some(Standing::Ended)
        } else {
            shown
                .iter()
                .find(|shown| shown.delegation == Some(worker))
                .and_then(|shown| {
                    Standing::of(
                        &shown.state,
                        lingering.contains(&worker),
                        hints.waiting.get(&worker),
                    )
                })
        };
        let Some(standing) = standing.filter(|standing| standing.event(&was) != was) else {
            continue;
        };
        // A worker that asked its opener stands by for the answer: its
        // turn ending, or work behind it, is not a stop until an answer
        // reached it and it worked on.
        if was == ASKING
            && match standing {
                Standing::TurnEnded { .. } | Standing::Lingering => true,
                Standing::Working => !answered(db, worker)?,
                _ => false,
            }
        {
            continue;
        }
        changes.push((worker, was, standing));
    }
    Ok(changes)
}

/// Whether a message reached `worker` since it last asked its opener.
fn answered(connection: &rusqlite::Connection, worker: SessionId) -> Result<bool> {
    Ok(connection.query_row(
        "SELECT EXISTS (
             SELECT 1 FROM messages
             WHERE recipient = ?1 AND delivered = 1 AND seq > COALESCE(
                 (SELECT MAX(seq) FROM messages WHERE sender = ?1 AND body LIKE 'worker_question%'), 0))",
        [worker.to_string()],
        |row| row.get(0),
    )?)
}

/// What was last told of `worker`, none when no session supervises it.
pub(super) fn event_of(
    connection: &rusqlite::Connection,
    worker: SessionId,
) -> Result<Option<String>> {
    Ok(connection
        .query_row(
            "SELECT event FROM workers WHERE session = ?1",
            [worker.to_string()],
            |row| row.get(0),
        )
        .optional()?)
}

/// The session that opened `worker`.
pub(super) fn opener_of(
    connection: &rusqlite::Connection,
    worker: SessionId,
    owners: &mut Owners,
) -> Result<Session> {
    let parent = session(connection, worker)?
        .and_then(|record| record.parent)
        .ok_or_else(|| Error::new(Code::NotFound, "the session has no opener"))?;
    let original = super::known(connection, parent)?;
    match owners.holder(connection, &original, None)? {
        Some(id) if id != parent => super::known(connection, id),
        _ => Ok(original),
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use std::collections::HashMap;

    use crate::delegation::reach::NoMcp;
    use crate::delegation::store::NewSession;
    use tsumugi_model::{State, Wait, testing::session};

    fn store() -> (tempfile::TempDir, Store) {
        crate::delegation::store::tests::prepared("state.sqlite3")
    }

    fn register(store: &mut Store, parent: Option<SessionId>, name: &str) -> SessionId {
        store
            .register(NewSession {
                parent,
                agent: Agent::Claude,
                profile: ProfileId::builtin(Agent::Claude),
                home: None,
                name: name.into(),
                cwd: "/repo".into(),
                launch: crate::settings::Settings::default(),
                model: None,
                permissions: AgentPermissions::Default,
                started_ms: 1,
                name_given: false,
                code: None,
            })
            .unwrap()
            .0
    }

    /// A supervisor and a worker it opened and asked to supervise.
    fn supervised(store: &mut Store) -> (SessionId, SessionId) {
        let supervisor = register(store, None, "supervisor");
        let worker = register(store, Some(supervisor), "worker");
        store.supervise(worker).unwrap();
        (supervisor, worker)
    }

    /// What the tree shows of `worker` while it stands as `state`.
    fn shown(worker: SessionId, state: State) -> Vec<tsumugi_model::Session> {
        let mut shown = session("a").build();
        shown.delegation = Some(worker);
        shown.state = state;
        vec![shown]
    }

    fn told(store: &mut Store, supervisor: SessionId) -> Vec<String> {
        let mut bodies = Vec::new();
        while let Some(message) = store.next_undelivered(supervisor).unwrap() {
            store.delivered(message.id).unwrap();
            bodies.push(message.body);
        }
        bodies
    }

    fn follow(store: &mut Store, worker: SessionId, state: State) {
        store
            .follow_workers(&shown(worker, state), &none())
            .unwrap();
    }

    fn none() -> std::collections::HashSet<SessionId> {
        std::collections::HashSet::new()
    }

    #[test]
    fn unchanged_workers_and_catch_up_can_read_beside_a_writer() {
        let (dir, mut store) = store();
        let (_, worker) = supervised(&mut store);
        follow(&mut store, worker, State::Working);
        store
            .connection
            .busy_timeout(std::time::Duration::ZERO)
            .unwrap();
        let other = rusqlite::Connection::open(dir.path().join("state.sqlite3")).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        follow(&mut store, worker, State::Working);
        store
            .read_catch_up(&tsumugi_protocol::TreeWork {
                listed: Some(Box::default()),
                ..Default::default()
            })
            .unwrap();
    }

    #[test]
    fn a_report_is_read_back_as_it_was_made() {
        let files = ["a.rs".to_string(), "b c.rs".to_string()];
        for summary in [
            "Merged",
            "Two\n\nparagraphs\n- and a list",
            "files modified:\nnone\n\nThe rest",
        ] {
            for files in [&files[..], &[]] {
                let read =
                    super::read_report(&super::report("succeeded", summary, files), 5).unwrap();
                assert_eq!((read.summary.as_str(), read.at_ms), (summary, 5));
                assert_eq!(read.files, files);
                assert!(read.succeeded);
            }
        }
        assert!(
            !super::read_report(&super::report("failed", "No", &[]), 5)
                .unwrap()
                .succeeded
        );
        assert!(super::read_report("worker_stopped\nevent: ended\n", 5).is_none());
    }

    #[test]
    fn only_a_session_another_opened_can_be_supervised() {
        let (_dir, mut store) = store();
        let alone = register(&mut store, None, "alone");

        let refused = store.supervise(alone).unwrap_err();

        assert_eq!(refused.code, Code::Refused);
    }

    #[test]
    fn a_worker_s_report_reaches_the_session_that_opened_it() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);

        store
            .report_done(
                worker,
                "succeeded",
                "Fixed the flaky test",
                &["a.rs".into()],
            )
            .unwrap();

        let body = told(&mut store, supervisor).remove(0);
        assert!(
            body.starts_with("worker_done\noutcome: succeeded\n"),
            "{body}"
        );
        assert!(body.contains("Fixed the flaky test"), "{body}");
        assert!(body.contains("- a.rs"), "{body}");
    }

    #[test]
    fn a_worker_reports_once() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        store.report_done(worker, "failed", "stuck", &[]).unwrap();

        let again = store.report_done(worker, "succeeded", "done", &[]);

        assert_eq!(again.unwrap_err().code, Code::Refused);
        assert_eq!(told(&mut store, supervisor).len(), 1);
    }

    #[test]
    fn a_supervisor_has_working_workers_until_they_report() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        assert!(store.has_working_workers(supervisor).unwrap());
        assert!(!store.has_working_workers(worker).unwrap());
        store.report_done(worker, "succeeded", "done", &[]).unwrap();
        assert!(!store.has_working_workers(supervisor).unwrap());
    }

    #[test]
    fn a_worker_waiting_on_the_user_is_not_at_work() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        store
            .connection
            .execute(
                "UPDATE workers SET event = 'waiting' WHERE session = ?1",
                [worker.to_string()],
            )
            .unwrap();
        assert!(!store.has_working_workers(supervisor).unwrap());
    }

    #[test]
    fn a_session_nobody_supervises_cannot_report() {
        let (_dir, mut store) = store();
        let opener = register(&mut store, None, "opener");
        let opened = register(&mut store, Some(opener), "opened");

        let refused = store.report_done(opened, "succeeded", "done", &[]);

        assert_eq!(refused.unwrap_err().code, Code::Refused);
        assert!(told(&mut store, opener).is_empty());
    }

    #[test]
    fn an_outcome_is_succeeded_or_failed() {
        let (_dir, mut store) = store();
        let (_, worker) = supervised(&mut store);

        let refused = store.report_done(worker, "meh", "done", &[]);

        assert_eq!(refused.unwrap_err().code, Code::Invalid);
    }

    #[test]
    fn a_report_to_an_opener_that_ended_is_refused_and_may_be_made_again() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        store.end(supervisor).unwrap();

        let refused = store.report_done(worker, "succeeded", "done", &[]);

        assert_eq!(refused.unwrap_err().code, Code::Refused);
        assert!(store.session(worker).unwrap().is_some());
    }

    #[test]
    fn a_worker_whose_turn_ends_is_reported_once_and_again_after_it_works() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);

        follow(&mut store, worker, State::Working);
        follow(&mut store, worker, State::Idle);
        follow(&mut store, worker, State::Idle);
        follow(&mut store, worker, State::Done);
        assert_eq!(told(&mut store, supervisor).len(), 1);

        follow(&mut store, worker, State::Working);
        follow(&mut store, worker, State::Done);
        let again = told(&mut store, supervisor);
        assert_eq!(again.len(), 1);
        assert!(
            again[0].starts_with("worker_stopped\nevent: turn_ended\n"),
            "{again:?}"
        );
    }

    #[test]
    fn a_worker_that_has_not_yet_worked_is_not_reported_idle() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);

        follow(&mut store, worker, State::Starting);
        follow(&mut store, worker, State::Idle);

        assert!(told(&mut store, supervisor).is_empty());
    }

    #[test]
    fn a_worker_first_seen_idle_still_reports_its_first_completed_turn() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        follow(&mut store, worker, State::Idle);
        follow(&mut store, worker, State::Idle);
        assert!(!store.has_working_workers(supervisor).unwrap());
        assert!(told(&mut store, supervisor).is_empty());

        follow(&mut store, worker, State::Done);
        follow(&mut store, worker, State::Idle);
        follow(&mut store, worker, State::Done);
        let notices = told(&mut store, supervisor);
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("event: turn_ended"));
    }

    #[test]
    fn a_worker_first_seen_with_its_turn_done_is_reported_though_its_work_was_missed() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);

        follow(&mut store, worker, State::Starting);
        follow(&mut store, worker, State::Done);
        follow(&mut store, worker, State::Idle);

        let told = told(&mut store, supervisor);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].starts_with("worker_stopped\nevent: turn_ended\n"));
    }

    #[test]
    fn a_worker_whose_background_work_outlasts_its_turn_is_reported_once_it_lingers() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        let lingering = std::collections::HashSet::from([worker]);

        follow(&mut store, worker, State::Working);
        follow(&mut store, worker, State::Background);
        assert!(told(&mut store, supervisor).is_empty());

        for _ in 0..2 {
            store
                .follow_workers(&shown(worker, State::Background), &lingering)
                .unwrap();
        }
        let told_now = told(&mut store, supervisor);
        assert_eq!(told_now.len(), 1, "{told_now:?}");
        assert!(told_now[0].contains("event: turn_ended"), "{told_now:?}");
        assert!(told_now[0].contains("still runs"), "{told_now:?}");

        // Its work ending afterwards is not a second stop of the same turn.
        follow(&mut store, worker, State::Done);
        assert!(told(&mut store, supervisor).is_empty());

        follow(&mut store, worker, State::Working);
        follow(&mut store, worker, State::Done);
        assert_eq!(told(&mut store, supervisor).len(), 1);
    }

    #[test]
    fn a_worker_that_works_behind_its_turn_is_not_reported() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);

        follow(&mut store, worker, State::Working);
        follow(&mut store, worker, State::Background);

        assert!(told(&mut store, supervisor).is_empty());
    }

    #[test]
    fn a_worker_held_at_a_dialog_is_reported_once_with_what_it_waits_on() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);

        follow(&mut store, worker, State::Working);
        follow(&mut store, worker, State::Waiting(Wait::Permission));
        follow(&mut store, worker, State::Waiting(Wait::Permission));

        let told = told(&mut store, supervisor);
        assert_eq!(told.len(), 1);
        assert!(
            told[0].starts_with("worker_stopped\nevent: waiting\n"),
            "{told:?}"
        );
        assert!(told[0].contains("permission"), "{told:?}");
    }

    #[test]
    fn a_worker_that_failed_is_reported_as_failed() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);

        follow(&mut store, worker, State::Working);
        follow(&mut store, worker, State::Failed);

        let told = told(&mut store, supervisor);
        assert!(told[0].contains("outcome: failed"), "{told:?}");
    }

    #[test]
    fn a_worker_asleep_is_not_reported_as_failed_and_goes_on_supervised_once_woken() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        follow(&mut store, worker, State::Working);
        store.hibernate(worker).unwrap();

        store.follow_workers(&[], &none()).unwrap();
        assert!(told(&mut store, supervisor).is_empty());

        let woken = register(&mut store, Some(supervisor), "worker");
        store.brought_back(worker, woken).unwrap();
        follow(&mut store, woken, State::Working);
        store.end(woken).unwrap();
        store.follow_workers(&[], &none()).unwrap();

        let told = told(&mut store, supervisor);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(
            told[0].starts_with("worker_stopped\nevent: ended\n"),
            "{told:?}"
        );
    }

    #[test]
    fn a_worker_that_ended_without_reporting_reaches_its_opener_as_a_failure_once() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        follow(&mut store, worker, State::Working);
        store.end(worker).unwrap();

        // The tree no longer shows it.
        store.follow_workers(&[], &none()).unwrap();
        store.follow_workers(&[], &none()).unwrap();

        let told = told(&mut store, supervisor);
        assert_eq!(told.len(), 1);
        assert!(
            told[0].starts_with("worker_stopped\nevent: ended\noutcome: failed\n"),
            "{told:?}"
        );
    }

    #[test]
    fn nothing_more_is_reported_once_the_worker_reported_itself() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        follow(&mut store, worker, State::Working);
        store.report_done(worker, "succeeded", "done", &[]).unwrap();

        follow(&mut store, worker, State::Done);
        follow(&mut store, worker, State::Waiting(Wait::Input));
        store.end(worker).unwrap();
        store.follow_workers(&[], &none()).unwrap();

        assert_eq!(told(&mut store, supervisor).len(), 1);
    }

    #[test]
    fn a_session_opened_without_supervision_is_never_reported() {
        let (_dir, mut store) = store();
        let opener = register(&mut store, None, "opener");
        let opened = register(&mut store, Some(opener), "opened");

        follow(&mut store, opened, State::Working);
        follow(&mut store, opened, State::Done);
        store.end(opened).unwrap();
        store.follow_workers(&[], &none()).unwrap();

        assert!(told(&mut store, opener).is_empty());
    }

    #[test]
    fn a_worker_its_supervisor_ended_is_not_reported_as_a_failure() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        follow(&mut store, worker, State::Working);

        store.release_worker(worker).unwrap();
        store.end(worker).unwrap();
        store.follow_workers(&[], &none()).unwrap();

        assert!(told(&mut store, supervisor).is_empty());
    }

    #[test]
    fn releasing_a_worker_that_reported_or_was_never_supervised_changes_nothing() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        let alone = register(&mut store, Some(supervisor), "alone");
        store.report_done(worker, "succeeded", "done", &[]).unwrap();

        store.release_worker(worker).unwrap();
        store.release_worker(alone).unwrap();

        assert_eq!(
            store
                .report_done(worker, "failed", "again", &[])
                .unwrap_err()
                .message,
            "this session already reported"
        );
        assert!(super::event_of(&store.connection, alone).unwrap().is_none());
    }

    #[test]
    fn waiting_takes_the_oldest_message_waiting_and_nothing_twice() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        store.report_done(worker, "succeeded", "done", &[]).unwrap();
        store.send(worker, supervisor, "one more thing").unwrap();

        let (first, sender) = store.take_next(supervisor).unwrap().unwrap();
        let (second, _) = store.take_next(supervisor).unwrap().unwrap();

        assert!(first.body.starts_with("worker_done\n"));
        assert_eq!(sender.unwrap().id, worker);
        assert_eq!(second.body, "one more thing");
        assert!(store.take_next(supervisor).unwrap().is_none());
        assert!(store.next_undelivered(supervisor).unwrap().is_none());
    }

    #[test]
    fn a_waiting_notice_carries_what_is_known_of_what_the_worker_waits_for() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        follow(&mut store, worker, State::Working);
        let detail = Hints {
            waiting: HashMap::from([(worker, "question: Which?\noptions:\n- a\n- b".to_owned())]),
            ..Hints::default()
        };

        store
            .follow_workers_with(
                &shown(worker, State::Waiting(Wait::Input)),
                &none(),
                &detail,
            )
            .unwrap();

        let told = told(&mut store, supervisor);
        assert_eq!(told.len(), 1);
        assert_eq!(
            told[0],
            "worker_stopped\nevent: waiting\nThe worker waits on the user (waiting for input). \
             It cannot go on until the user answers in its console.\n\
             question: Which?\noptions:\n- a\n- b"
        );
    }

    fn lacking(worker: SessionId, why: NoMcp) -> Hints {
        Hints {
            mcp: HashMap::from([(worker, why)]),
            ..Hints::default()
        }
    }

    #[test]
    fn a_stop_notice_says_when_the_worker_cannot_use_mcp_and_nothing_when_it_can() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        follow(&mut store, worker, State::Working);

        for why in [NoMcp::Command, NoMcp::OtherVersion, NoMcp::NeverConnected] {
            store
                .follow_workers_with(&shown(worker, State::Idle), &none(), &lacking(worker, why))
                .unwrap();
            let told = told(&mut store, supervisor);
            assert_eq!(told.len(), 1, "{why:?}");
            assert!(
                told[0].starts_with("worker_stopped\nevent: turn_ended\n"),
                "{why:?}: {told:?}"
            );
            assert!(
                told[0].contains("\nmcp: unavailable\n"),
                "{why:?}: {told:?}"
            );
            follow(&mut store, worker, State::Working);
            told_nothing(&mut store, supervisor);
        }

        follow(&mut store, worker, State::Idle);
        let told = told(&mut store, supervisor);
        assert!(!told[0].contains("mcp"), "{told:?}");
    }

    fn told_nothing(store: &mut Store, supervisor: SessionId) {
        assert!(told(store, supervisor).is_empty());
    }

    #[test]
    fn a_worker_at_a_dialog_that_has_not_connected_yet_is_not_said_to_lack_mcp() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        follow(&mut store, worker, State::Working);

        store
            .follow_workers_with(
                &shown(worker, State::Waiting(Wait::Permission)),
                &none(),
                &lacking(worker, NoMcp::NeverConnected),
            )
            .unwrap();
        store
            .follow_workers(&shown(worker, State::Working), &none())
            .unwrap();
        store
            .follow_workers_with(
                &shown(worker, State::Waiting(Wait::Permission)),
                &none(),
                &lacking(worker, NoMcp::Command),
            )
            .unwrap();

        let told = told(&mut store, supervisor);
        assert_eq!(told.len(), 2);
        assert!(!told[0].contains("mcp"), "{told:?}");
        assert!(told[1].contains("mcp: unavailable"), "{told:?}");
    }

    #[test]
    fn a_waiting_notice_without_detail_is_as_it_was() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        follow(&mut store, worker, State::Working);

        follow(&mut store, worker, State::Waiting(Wait::Permission));

        let told = told(&mut store, supervisor);
        assert!(told[0].ends_with("answers in its console."), "{told:?}");
    }

    fn asked(store: &mut Store, worker: SessionId, question: &str) -> Result<MessageId> {
        store
            .ask_opener(worker, question, &[], None)
            .map(|(id, _)| id)
    }

    #[test]
    fn a_worker_s_question_reaches_its_supervisor_with_who_asked_and_the_choices() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        let code = store.known(worker).unwrap().code;

        store
            .ask_opener(
                worker,
                "Which profile do I use?",
                &["fast".into(), "slow".into()],
                None,
            )
            .unwrap();

        let told = told(&mut store, supervisor);
        assert_eq!(told.len(), 1);
        let body = &told[0];
        assert!(body.starts_with("worker_question\n"), "{body}");
        assert!(body.contains(&format!("from: worker ({code})")), "{body}");
        assert!(body.contains("question: Which profile do I use?"), "{body}");
        assert!(body.contains("- fast\n- slow"), "{body}");
        assert!(body.contains("`send`"), "{body}");
        assert!(!body.contains("task:"), "{body}");
    }

    #[test]
    fn a_blank_question_is_refused_and_tells_nothing() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);

        let refused = asked(&mut store, worker, "  \n").unwrap_err();

        assert_eq!(refused.code, Code::Invalid);
        assert!(told(&mut store, supervisor).is_empty());
    }

    #[test]
    fn a_session_nobody_supervises_has_no_opener_to_ask() {
        let (_dir, mut store) = store();
        let opener = register(&mut store, None, "opener");
        let opened = register(&mut store, Some(opener), "opened");
        let alone = register(&mut store, None, "alone");

        for caller in [opened, alone] {
            let refused = asked(&mut store, caller, "Which?").unwrap_err();
            assert_eq!(refused.code, Code::Refused);
            assert!(
                refused.message.contains("ask the user"),
                "{}",
                refused.message
            );
        }
        assert!(told(&mut store, opener).is_empty());
    }

    #[test]
    fn a_worker_whose_supervisor_ended_is_told_to_ask_the_user() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        store.end(supervisor).unwrap();

        let refused = asked(&mut store, worker, "Which?").unwrap_err();

        assert_eq!(refused.code, Code::Refused);
        assert!(
            refused.message.contains("ask the user"),
            "{}",
            refused.message
        );
    }

    #[test]
    fn asking_does_not_settle_the_report() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);

        asked(&mut store, worker, "One?").unwrap();
        asked(&mut store, worker, "Two?").unwrap();
        store.report_done(worker, "succeeded", "done", &[]).unwrap();

        assert_eq!(told(&mut store, supervisor).len(), 3);
    }

    #[test]
    fn a_worker_that_ends_its_turn_after_asking_is_not_told_as_stopped_until_it_works_again() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        follow(&mut store, worker, State::Working);
        asked(&mut store, worker, "Which?").unwrap();
        assert_eq!(told(&mut store, supervisor).len(), 1);

        // The call returns, the turn ends, and the worker stands idle.
        follow(&mut store, worker, State::Working);
        follow(&mut store, worker, State::Idle);
        follow(&mut store, worker, State::Done);
        assert!(told(&mut store, supervisor).is_empty());

        // The answer is taken and the worker works on, then ends its turn.
        store.send(supervisor, worker, "Take fast").unwrap();
        store.take_next(worker).unwrap().unwrap();
        follow(&mut store, worker, State::Working);
        follow(&mut store, worker, State::Idle);
        let told = told(&mut store, supervisor);
        assert_eq!(told.len(), 1);
        assert!(told[0].contains("event: turn_ended"), "{told:?}");
    }

    #[test]
    fn a_worker_that_asked_still_working_before_any_answer_is_not_taken_for_resumed() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        follow(&mut store, worker, State::Working);
        asked(&mut store, worker, "Which?").unwrap();
        told(&mut store, supervisor);

        follow(&mut store, worker, State::Working);
        follow(&mut store, worker, State::Idle);

        assert!(told(&mut store, supervisor).is_empty());
    }

    #[test]
    fn a_worker_that_asked_is_still_told_when_it_waits_on_the_user_fails_or_ends() {
        let (_dir, mut store) = store();
        let (supervisor, worker) = supervised(&mut store);
        follow(&mut store, worker, State::Working);
        asked(&mut store, worker, "Which?").unwrap();
        told(&mut store, supervisor);

        follow(&mut store, worker, State::Waiting(Wait::Input));
        store.end(worker).unwrap();
        store.follow_workers(&[], &none()).unwrap();

        let told = told(&mut store, supervisor);
        assert_eq!(told.len(), 2);
        assert!(told[0].contains("event: waiting"), "{told:?}");
        assert!(told[1].contains("event: ended"), "{told:?}");
    }

    #[test]
    fn a_worker_owes_its_report_until_it_reports_asks_or_ends() {
        let (_dir, mut one) = store();
        let (_, worker) = supervised(&mut one);
        assert!(one.owes_report(worker).unwrap());
        follow(&mut one, worker, State::Working);
        assert!(one.owes_report(worker).unwrap());
        asked(&mut one, worker, "Which?").unwrap();
        assert!(!one.owes_report(worker).unwrap(), "it asked its opener");

        let (_dir, mut two) = store();
        let (_, worker) = supervised(&mut two);
        two.report_done(worker, "succeeded", "done", &[]).unwrap();
        assert!(!two.owes_report(worker).unwrap(), "it reported");

        let (_dir, mut three) = store();
        let (_, worker) = supervised(&mut three);
        three.end(worker).unwrap();
        three.follow_workers(&[], &none()).unwrap();
        assert!(!three.owes_report(worker).unwrap(), "it ended");
    }

    #[test]
    fn a_session_nobody_supervises_owes_no_report() {
        let (_dir, mut store) = store();
        let alone = register(&mut store, None, "alone");
        let opened = register(&mut store, Some(alone), "opened");

        assert!(!store.owes_report(alone).unwrap());
        assert!(!store.owes_report(opened).unwrap(), "not supervised");
    }

    #[test]
    fn a_worker_with_a_worker_of_its_own_still_at_work_owes_no_report_yet() {
        let (_dir, mut store) = store();
        let (_, worker) = supervised(&mut store);
        let child = register(&mut store, Some(worker), "child");
        store.supervise(child).unwrap();
        assert!(!store.owes_report(worker).unwrap());
        assert!(store.owes_report(child).unwrap());

        store.report_done(child, "succeeded", "done", &[]).unwrap();
        assert!(store.owes_report(worker).unwrap(), "its worker reported");
    }
    #[test]
    fn a_worker_answers_with_its_timeline_until_it_reports_or_ends() {
        let (_dir, mut one) = store();
        let (_, worker) = supervised(&mut one);
        assert!(one.answers_with_timeline(worker).unwrap());
        asked(&mut one, worker, "Which?").unwrap();
        assert!(one.answers_with_timeline(worker).unwrap(), "it only asked");
        one.report_done(worker, "succeeded", "done", &[]).unwrap();
        assert!(!one.answers_with_timeline(worker).unwrap(), "it reported");

        let (_dir, mut two) = store();
        let (_, worker) = supervised(&mut two);
        two.end(worker).unwrap();
        two.follow_workers(&[], &none()).unwrap();
        assert!(!two.answers_with_timeline(worker).unwrap(), "it ended");
    }

    #[test]
    fn a_session_nobody_supervises_and_no_issue_belongs_to_answers_with_no_timeline() {
        let (_dir, mut store) = store();
        let alone = register(&mut store, None, "alone");
        let opened = register(&mut store, Some(alone), "opened");

        assert!(!store.answers_with_timeline(alone).unwrap());
        assert!(!store.answers_with_timeline(opened).unwrap());
    }
}
