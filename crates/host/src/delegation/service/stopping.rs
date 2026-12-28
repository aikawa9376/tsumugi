//! Holding an agent at the hook that runs as its turn ends: the messages
//! waiting for it are handed over in place of its stopping, a supervised
//! worker that said nothing to its supervisor is reminded once that it owes
//! a report or a question, and a session that answers to another is reminded
//! once each of an empty and of a stale timeline.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tsumugi_model::SessionId;
use tsumugi_model::timeline::{Entry, Status, Timeline, mirror};

use super::Context;
use super::serve::delivery;
use crate::delegation::{Error, Result, Session, protocol};

/// How many messages one hold hands over at most.
const AT_MOST: usize = 16;

/// How many times in a row a session's turn is held by messages at most,
/// whatever arrives: a turn that a hook has held that many times goes on to
/// its end.
const IN_A_ROW: u32 = 3;

/// What a hold remembers of a session, while the work host runs.
#[derive(Debug, Default)]
struct Held {
    /// How many times its turn was held since a turn began that no hook held.
    in_a_row: u32,
    /// It was reminded that it owes its supervisor a report.
    reminded: bool,
    /// It was reminded that its timeline is empty.
    empty_reminded: bool,
    /// It was reminded that a task on its timeline is left in progress.
    stale_reminded: bool,
    /// When the turn it is in began, in milliseconds since the Unix epoch;
    /// zero while not known.
    turn_began_ms: u64,
    /// A model call of the turn it is in was seen, where the agent's hooks
    /// tell each one.
    in_turn: bool,
}

/// How each session's turns were held at their stop hooks.
#[derive(Clone, Default)]
pub(super) struct Holds {
    by_session: Arc<Mutex<HashMap<SessionId, Held>>>,
}

impl Holds {
    pub(super) fn discard_ended(&self, records: &[Session]) {
        let mut held = self.by_session.lock().unwrap_or_else(|e| e.into_inner());
        if held.is_empty() {
            return;
        }
        for session in records.iter().filter(|s| s.ended) {
            held.remove(&session.id);
        }
    }

    fn with<T>(&self, id: SessionId, f: impl FnOnce(&mut Held) -> T) -> T {
        let mut held = self.by_session.lock().unwrap_or_else(|e| e.into_inner());
        f(held.entry(id).or_default())
    }

    /// A turn began that no hook held: the count of holds in a row starts over.
    pub(super) fn begins(&self, id: SessionId) {
        self.with(id, |held| held.in_a_row = 0);
    }

    #[cfg(test)]
    fn in_a_row_of(&self, id: SessionId) -> u32 {
        self.with(id, |held| held.in_a_row)
    }

    fn may_hold(&self, id: SessionId) -> bool {
        self.with(id, |held| held.in_a_row < IN_A_ROW)
    }

    fn holds(&self, id: SessionId) {
        self.with(id, |held| held.in_a_row += 1);
    }

    /// A turn of `id` began at `at_ms`, by a prompt or a model call.
    pub(super) fn turn_began(&self, id: SessionId, at_ms: u64) {
        self.with(id, |held| {
            held.in_a_row = 0;
            held.turn_began_ms = at_ms;
        });
    }

    /// A model call of `id` begins: whether it is the first of its turn, a
    /// turn that its stop hook let end having ended the one before.
    pub(super) fn model_calls(&self, id: SessionId) -> bool {
        self.with(id, |held| !std::mem::replace(&mut held.in_turn, true))
    }

    /// The turn of `id` ended, no hook having held it.
    pub(super) fn turn_ended(&self, id: SessionId) {
        self.with(id, |held| held.in_turn = false);
    }

    /// Notes that `id` is reminded; whether it is the first time.
    fn reminds(&self, id: SessionId) -> bool {
        self.with(id, |held| !std::mem::replace(&mut held.reminded, true))
    }

    /// Notes that `id` is reminded of its timeline for `why`; whether it is
    /// the first time for that reason.
    fn reminds_of_timeline(&self, id: SessionId, why: Why) -> bool {
        self.with(id, |held| {
            let flag = match why {
                Why::Empty => &mut held.empty_reminded,
                Why::Stale => &mut held.stale_reminded,
            };
            !std::mem::replace(flag, true)
        })
    }

    /// When the turn `id` is in began, if it is known.
    fn turn_began_at(&self, id: SessionId) -> Option<u64> {
        self.with(id, |held| Some(held.turn_began_ms).filter(|&at| at > 0))
    }
}

/// Why a session's timeline is brought up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// Nothing was ever recorded on it.
    Empty,
    /// A task is left in progress by a turn that recorded nothing.
    Stale,
}

/// What a stop hook says of the turn it ends.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Stop {
    /// An earlier stop hook already kept this turn going.
    pub continued: bool,
    /// Work the agent started still runs behind the turn.
    pub busy: bool,
}

/// What `caller`'s agent is told in place of stopping, if its turn is to go on:
/// the messages waiting for it, which are taken as delivered, or, once, that
/// it owes its supervisor a report, as a worker, or, once for each reason,
/// that its timeline is empty or leaves a task in progress, as a session that
/// answers to another. None lets it stop.
pub(super) async fn hold(
    context: &Context,
    caller: &Session,
    stop: Stop,
) -> Result<Option<String>> {
    let id = caller.id;
    if usage_stops(context, id).await? {
        return Ok(None);
    }
    if !stop.continued {
        context.holds.begins(id);
    }
    super::mirroring::sync(context, caller).await;
    if !context.holds.may_hold(id) {
        return Ok(None);
    }
    if let Some(messages) = waiting(context, caller).await? {
        context.holds.holds(id);
        return Ok(Some(messages));
    }
    if stop.continued || stop.busy {
        return Ok(None);
    }
    // A worker owed a report is told that, which says more and settles the
    // timeline itself, and not also of its timeline in the same stop.
    if context.call(move |store| store.owes_report(id)).await? && context.holds.reminds(id) {
        context.holds.holds(id);
        return Ok(Some(owed(context.settings()?.delegation.ask_opener)));
    }
    if context.call(move |store| store.owes_run_report(id)).await? && context.holds.reminds(id) {
        context.holds.holds(id);
        return Ok(Some(RUN_OWED.to_owned()));
    }
    let Some(why) = timeline_to_bring_up(context, caller).await? else {
        return Ok(None);
    };
    if !context.holds.reminds_of_timeline(id, why) {
        return Ok(None);
    }
    context.holds.holds(id);
    Ok(Some(match why {
        Why::Empty => EMPTY.to_owned(),
        Why::Stale => STALE.to_owned(),
    }))
}

async fn usage_stops(context: &Context, id: SessionId) -> Result<bool> {
    if !context.call(move |store| store.has_budget(id)).await? {
        return Ok(false);
    }
    let session = context
        .watched
        .host()
        .work()
        .tree()
        .sessions()
        .iter()
        .find(|session| session.delegation == Some(id))
        .cloned();
    if let Some(session) = session
        && let Some(stats) = crate::watch::conversation::stats_at_stop(&session).await
    {
        return crate::watch::budget::observe(
            &context.watched,
            &context.root,
            &session,
            stats,
            true,
        )
        .await;
    }
    context
        .call(move |store| Ok(store.budget_stop(id)?.is_some()))
        .await
}

/// What a session that answers to another is asked of its timeline as it
/// ends its turn: to record one while it is empty, and to bring it up to date
/// while a task is in progress that the turn did not touch. Never asked of
/// any other session.
async fn timeline_to_bring_up(context: &Context, caller: &Session) -> Result<Option<Why>> {
    let (id, code) = (caller.id, caller.code.clone());
    let began = context.holds.turn_began_at(id);
    context
        .call(move |store| {
            if !store.answers_with_timeline(id)? {
                return Ok(None);
            }
            let entries = store.timeline_of(&code)?;
            let timeline = Timeline::replay(&entries);
            if !mirror::planned(&timeline) {
                return Ok((!has_rollup(store, id)?).then_some(Why::Empty));
            }
            Ok(began
                .filter(|&at| left_in_progress(&timeline, &entries, at))
                .map(|_| Why::Stale))
        })
        .await
}

pub(super) fn needs_plan(
    store: &crate::delegation::store::Store,
    id: SessionId,
    entries: &[Entry],
) -> Result<bool> {
    Ok(!mirror::planned(&Timeline::replay(entries)) && !has_rollup(store, id)?)
}

fn has_rollup(store: &crate::delegation::store::Store, id: SessionId) -> Result<bool> {
    Ok(crate::rollup::has_work(
        id,
        &store.rollup_records()?,
        &store.local_issue_records()?,
    ))
}

/// Whether a task is in progress after `entries` though none of them was
/// made since `began`.
fn left_in_progress(timeline: &Timeline, entries: &[Entry], began: u64) -> bool {
    if entries.iter().any(|entry| entry.at_ms >= began) {
        return false;
    }
    timeline.tasks().iter().any(|task| {
        timeline.status_of(&task.id) == Some(Status::InProgress)
            && timeline.children(Some(&task.id)).next().is_none()
    })
}

const RUN_OWED: &str = "Before you stop: this run has reported nothing. \
    If your work is done or you cannot go on, call `report_done` with the outcome and a summary: it is what the user reads in Catch Up. \
    If you wait for a worker or for the user, end your turn again: this is said once.";

const EMPTY: &str = "Before you stop: your timeline is empty. \
    If your own work took several steps, record only those steps with `timeline_tasks` and mark each task as it stands. \
    If it was a single quick step, end your turn again: this is said once.";

const STALE: &str = "Before you stop: a task on your timeline is still in progress, and this turn recorded nothing on it. \
    Bring it up to date with `timeline_tasks`: completed, blocked, or what is left. \
    If it truly is still in progress, end your turn again: this is said once.";

/// What a worker is told as it ends its turn with nothing said, naming the
/// tool to ask its opener only while that is on.
fn owed(ask_opener: bool) -> String {
    let asking = if ask_opener {
        " If you need an answer from the session that opened you, call `ask_opener` instead."
    } else {
        ""
    };
    format!(
        "Before you stop: you are a supervised worker, and the session that opened you has heard nothing from you. \
         If your work is done or you cannot go on, call `report_done` with the outcome and a summary.{asking} \
         If neither is so, because you wait for sessions you opened or for work running in the background, \
         end your turn again: this is said once."
    )
}

/// The messages waiting for `caller`, taken, as its agent reads them.
pub(super) async fn waiting(context: &Context, caller: &Session) -> Result<Option<String>> {
    waiting_with_timeline(context, caller, None).await
}

pub(super) async fn waiting_with_timeline(
    context: &Context,
    caller: &Session,
    timeline: Option<String>,
) -> Result<Option<String>> {
    let id = caller.id;
    context
        .call(move |store| {
            let mut note = String::new();
            let base = protocol::Note {
                note: Some(timeline.clone().unwrap_or_default()),
            };
            let mut size = super::serve::reply_size(super::serve::answer(base)?)?;
            store.take_fitting(id, AT_MOST, |message, sender| {
                let content = delivery(store, &message, sender.as_ref())?.content;
                // The reply already includes the string's quotes. Each separator
                // is two newlines, each escaped as two bytes in JSON.
                size += serde_json::to_vec(&content).map_err(Error::storage)?.len() - 2;
                if !note.is_empty() || timeline.is_some() {
                    size += 4;
                }
                if size > protocol::MAX_FRAME {
                    return Ok(false);
                }
                if !note.is_empty() {
                    note.push_str("\n\n");
                }
                note.push_str(&content);
                Ok(true)
            })?;
            if note.is_empty() {
                return Ok(timeline);
            }
            if let Some(timeline) = timeline {
                note.push_str("\n\n");
                note.push_str(&timeline);
            }
            Ok(Some(note))
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delegation::service::fixtures::{register, register_under, watching};
    use tsumugi_model::Agent;

    #[test]
    fn a_sweep_discards_only_the_holds_of_ended_sessions() {
        let (dir, context, caller, _) = watching(Agent::Claude, None, Vec::new());
        let mut store = context.store.lock().unwrap();
        let ended = register(&mut store, Agent::Codex, "ended", dir.path());
        store.end(ended).unwrap();
        context.holds.holds(caller.id);
        context.holds.holds(ended);
        context.holds.discard_ended(&store.sessions().unwrap());
        let held = context.holds.by_session.lock().unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(held[&caller.id].in_a_row, 1);
    }

    const FIRST: Stop = Stop {
        continued: false,
        busy: false,
    };
    const CONTINUED: Stop = Stop {
        continued: true,
        busy: false,
    };

    /// A caller of Claude with a message another session sent it.
    fn messaged(body: &str) -> (tempfile::TempDir, Context, Session) {
        let (dir, context, caller, _) = watching(Agent::Claude, None, Vec::new());
        {
            let mut store = context.store.lock().unwrap();
            let sender = register(&mut store, Agent::Codex, "leader", dir.path());
            store.send(sender, caller.id, body).unwrap();
        }
        (dir, context, caller)
    }

    #[tokio::test]
    async fn a_hook_leaves_the_messages_that_do_not_fit_for_the_next_call() {
        for body in ["x".repeat(600 * 1024), "\"".repeat(300 * 1024)] {
            let (dir, context, caller) = messaged(&body);
            {
                let mut store = context.store.lock().unwrap();
                let other = register(&mut store, Agent::Codex, "other", dir.path());
                store.send(other, caller.id, &body).unwrap();
            }
            for name in ["leader", "other"] {
                let note = waiting(&context, &caller).await.unwrap().unwrap();
                assert!(note.contains(name));
                assert_eq!(note.matches(&body).count(), 1);
            }
            assert!(waiting(&context, &caller).await.unwrap().is_none());
        }
    }

    #[test]
    fn send_refuses_a_message_that_cannot_fit_even_on_its_own() {
        let (dir, context, caller, _) = watching(Agent::Claude, None, Vec::new());
        let mut store = context.store.lock().unwrap();
        let sender = register(&mut store, Agent::Codex, "leader", dir.path());
        let body = "\"".repeat(crate::delegation::protocol::MAX_FRAME / 2);
        assert!(store.send(sender, caller.id, &body).is_err());
        assert!(store.next_undelivered(caller.id).unwrap().is_none());
    }

    /// A worker of Claude its supervisor supervises.
    fn worker() -> (tempfile::TempDir, Context, Session) {
        let (dir, context, caller, _) = watching(Agent::Claude, None, Vec::new());
        let worker = {
            let mut store = context.store.lock().unwrap();
            let worker =
                register_under(&mut store, Some(caller.id), Agent::Claude, "w", dir.path());
            store.supervise(worker).unwrap();
            store.known(worker).unwrap()
        };
        (dir, context, worker)
    }

    #[tokio::test]
    async fn a_stopped_budget_lets_the_hook_end_the_turn_without_a_prompt_or_reminder() {
        let (dir, context, opener, _) = watching(Agent::Claude, None, Vec::new());
        let caller = {
            let mut store = context.store.lock().unwrap();
            let (worker, _) = store
                .register_with_limits(
                    crate::delegation::store::NewSession {
                        parent: Some(opener.id),
                        agent: Agent::Claude,
                        profile: opener.profile.clone(),
                        home: None,
                        name: "Worker".into(),
                        cwd: dir.path().to_path_buf(),
                        launch: crate::settings::Settings::default(),
                        model: None,
                        permissions: Default::default(),
                        started_ms: 1,
                        name_given: false,
                        code: None,
                    },
                    crate::delegation::budget::Limits {
                        turns: Some(1),
                        ..Default::default()
                    },
                )
                .unwrap();
            store.supervise(worker).unwrap();
            // This message was waiting before the worker stopped.
            store.send(opener.id, worker, "Earlier answer").unwrap();
            store
                .observe_budget(
                    worker,
                    "chat",
                    &tsumugi_model::ConversationStats {
                        user_turns: 1,
                        ..Default::default()
                    },
                    true,
                )
                .unwrap()
                .unwrap();
            store.known(worker).unwrap()
        };

        assert_eq!(hold_of(&context, &caller, FIRST).await, None);
        let mut store = context.store.lock().unwrap();
        assert!(store.take_next(caller.id).unwrap().is_none());
        store.send(opener.id, caller.id, "Go on").unwrap();
        assert_eq!(store.take_next(caller.id).unwrap().unwrap().0.body, "Go on");
    }

    async fn hold_of(context: &Context, caller: &Session, stop: Stop) -> Option<String> {
        hold(context, caller, stop).await.unwrap()
    }

    /// Journal a call of `session` made at `at_ms` that adds one task.
    fn record(context: &Context, session: &Session, at_ms: u64, status: Status) {
        use tsumugi_model::timeline::Op;
        let entry = Entry {
            order: None,
            at_ms,
            ops: vec![Op::Add {
                id: format!("t{at_ms}"),
                parent: None,
                title: "Work".into(),
                weight: None,
                status: Some(status),
                progress: None,
                description: None,
                note: None,
            }],
        };
        context
            .store
            .lock()
            .unwrap()
            .record_timeline(&session.code, &entry)
            .unwrap();
    }

    /// A worker that kept its timeline, so that only its report is owed.
    fn worker_with_timeline() -> (tempfile::TempDir, Context, Session) {
        let (dir, context, worker) = worker();
        record(&context, &worker, 1, Status::Completed);
        (dir, context, worker)
    }

    /// A session of Claude that works an issue nobody requested.
    fn issue_session() -> (tempfile::TempDir, Context, Session) {
        let (dir, context, caller, _) = watching(Agent::Claude, None, Vec::new());
        {
            let mut store = context.store.lock().unwrap();
            let issue = SessionId::new().to_string();
            store
                .add_local_issue(tsumugi_model::NewLocalIssue {
                    id: issue.clone(),
                    dir: dir.path().into(),
                    title: "Fix".into(),
                    body: "Fix it".into(),
                    project: None,
                    priority: Default::default(),
                    after: Vec::new(),
                    bot: None,
                })
                .unwrap();
            store.begin_local_issue(&issue).unwrap();
            store.attach_local_issue(&issue, caller.id).unwrap();
        }
        (dir, context, caller)
    }

    #[tokio::test]
    async fn a_message_waiting_as_a_turn_ends_holds_the_turn_with_the_message_once() {
        let (_dir, context, caller) = messaged("the tests pass");

        let held = hold_of(&context, &caller, FIRST).await.unwrap();

        assert!(held.starts_with("[message] from leader"), "{held}");
        assert!(held.ends_with("the tests pass"), "{held}");
        assert_eq!(hold_of(&context, &caller, CONTINUED).await, None);
    }

    #[tokio::test]
    async fn no_message_and_no_worker_holds_nothing() {
        let (_dir, context, caller, _) = watching(Agent::Claude, None, Vec::new());

        assert_eq!(hold_of(&context, &caller, FIRST).await, None);
    }

    #[tokio::test]
    async fn the_messages_come_in_order_and_each_is_marked_delivered() {
        let (dir, context, caller) = messaged("first");
        {
            let mut store = context.store.lock().unwrap();
            let other = register(&mut store, Agent::Codex, "helper", dir.path());
            store.send(other, caller.id, "second").unwrap();
        }

        let held = hold_of(&context, &caller, FIRST).await.unwrap();

        assert!(
            held.find("first").unwrap() < held.find("second").unwrap(),
            "{held}"
        );
        let store = context.store.lock().unwrap();
        assert!(store.next_undelivered(caller.id).unwrap().is_none());
    }

    #[tokio::test]
    async fn a_turn_kept_going_again_and_again_is_let_stop_after_a_few_holds() {
        let (dir, context, caller) = messaged("0");
        let sender = {
            let mut store = context.store.lock().unwrap();
            register(&mut store, Agent::Codex, "chatty", dir.path())
        };
        let mut held = 0;
        for n in 1..=10 {
            if hold_of(&context, &caller, CONTINUED).await.is_some() {
                held += 1;
            }
            let mut store = context.store.lock().unwrap();
            store.send(sender, caller.id, &n.to_string()).unwrap();
        }

        assert_eq!(held, IN_A_ROW);
        let store = context.store.lock().unwrap();
        assert!(
            store.next_undelivered(caller.id).unwrap().is_some(),
            "left waiting"
        );
    }

    #[tokio::test]
    async fn a_turn_no_hook_held_starts_the_count_afresh() {
        let (dir, context, caller) = messaged("0");
        let sender = {
            let mut store = context.store.lock().unwrap();
            register(&mut store, Agent::Codex, "chatty", dir.path())
        };
        for n in 1..=IN_A_ROW {
            hold_of(&context, &caller, CONTINUED).await;
            let mut store = context.store.lock().unwrap();
            store.send(sender, caller.id, &n.to_string()).unwrap();
        }
        assert_eq!(hold_of(&context, &caller, CONTINUED).await, None);

        let held = hold_of(&context, &caller, FIRST).await;

        assert!(held.is_some(), "a new turn is held again");
    }

    #[tokio::test]
    async fn a_prompt_starts_the_count_afresh_too() {
        let (dir, context, caller) = messaged("0");
        let sender = {
            let mut store = context.store.lock().unwrap();
            register(&mut store, Agent::Codex, "chatty", dir.path())
        };
        for n in 1..=IN_A_ROW {
            hold_of(&context, &caller, CONTINUED).await;
            let mut store = context.store.lock().unwrap();
            store.send(sender, caller.id, &n.to_string()).unwrap();
        }
        context.holds.begins(caller.id);

        assert!(hold_of(&context, &caller, CONTINUED).await.is_some());
    }

    #[tokio::test]
    async fn a_worker_that_ends_its_turn_with_nothing_said_is_reminded_once() {
        let (_dir, context, worker) = worker_with_timeline();

        let held = hold_of(&context, &worker, FIRST).await.unwrap();

        assert!(held.contains("`report_done`"), "{held}");
        assert!(held.contains("end your turn again"), "{held}");
        assert_eq!(hold_of(&context, &worker, FIRST).await, None);
        assert_eq!(hold_of(&context, &worker, CONTINUED).await, None);
    }

    #[tokio::test]
    async fn the_reminder_names_asking_the_opener_only_while_that_is_on() {
        assert!(owed(true).contains("`ask_opener`"));
        assert!(!owed(false).contains("ask_opener"));
    }

    #[tokio::test]
    async fn a_turn_a_hook_already_held_is_not_reminded() {
        let (_dir, context, worker) = worker_with_timeline();

        assert_eq!(hold_of(&context, &worker, CONTINUED).await, None);
        // It was not used up: a turn that ends for good is still reminded.
        assert!(hold_of(&context, &worker, FIRST).await.is_some());
    }

    #[tokio::test]
    async fn a_worker_with_work_running_behind_its_turn_is_not_reminded() {
        let (_dir, context, worker) = worker_with_timeline();
        let busy = Stop {
            busy: true,
            ..FIRST
        };

        assert_eq!(hold_of(&context, &worker, busy).await, None);
        assert!(hold_of(&context, &worker, FIRST).await.is_some());
    }

    #[tokio::test]
    async fn a_worker_that_asked_its_opener_or_reported_is_not_reminded() {
        let (_dir, context, asked) = worker_with_timeline();
        let (_dir2, context2, reported) = worker();
        context
            .store
            .lock()
            .unwrap()
            .ask_opener(asked.id, "Which?", &[], None)
            .unwrap();
        context2
            .store
            .lock()
            .unwrap()
            .report_done(reported.id, "succeeded", "done", &[])
            .unwrap();

        assert_eq!(hold_of(&context, &asked, FIRST).await, None);
        assert_eq!(hold_of(&context2, &reported, FIRST).await, None);
    }

    #[tokio::test]
    async fn a_worker_waiting_for_a_worker_of_its_own_is_not_reminded() {
        let (dir, context, worker) = worker_with_timeline();
        {
            let mut store = context.store.lock().unwrap();
            let child = register_under(&mut store, Some(worker.id), Agent::Claude, "c", dir.path());
            store.supervise(child).unwrap();
        }

        assert_eq!(hold_of(&context, &worker, FIRST).await, None);
    }

    #[tokio::test]
    async fn a_session_nobody_supervises_is_never_reminded() {
        let (dir, context, caller, _) = watching(Agent::Claude, None, Vec::new());
        let opened = {
            let mut store = context.store.lock().unwrap();
            let id = register_under(&mut store, Some(caller.id), Agent::Claude, "o", dir.path());
            store.known(id).unwrap()
        };

        assert_eq!(hold_of(&context, &opened, FIRST).await, None);
        assert_eq!(hold_of(&context, &caller, FIRST).await, None);
    }

    #[tokio::test]
    async fn a_worker_is_handed_its_message_before_it_is_reminded() {
        let (dir, context, worker) = worker_with_timeline();
        {
            let mut store = context.store.lock().unwrap();
            let sender = register(&mut store, Agent::Codex, "leader", dir.path());
            store.send(sender, worker.id, "go on").unwrap();
        }

        let held = hold_of(&context, &worker, FIRST).await.unwrap();

        assert!(held.contains("go on"), "{held}");
        assert!(!held.contains("report_done"), "{held}");
    }
    #[tokio::test]
    async fn a_worker_with_an_empty_timeline_is_held_once_for_it_and_not_again() {
        let (_dir, context, worker) = worker();
        // Its report is owed first, which says more.
        assert!(
            hold_of(&context, &worker, FIRST)
                .await
                .unwrap()
                .contains("report_done")
        );

        let held = hold_of(&context, &worker, FIRST).await.unwrap();

        assert!(held.contains("timeline is empty"), "{held}");
        assert!(held.contains("`timeline_tasks`"), "{held}");
        assert_eq!(hold_of(&context, &worker, FIRST).await, None);
    }

    #[tokio::test]
    async fn the_stop_that_is_held_for_a_report_is_not_held_for_the_timeline_and_keeps_it_for_later()
     {
        let (_dir, context, worker) = worker();

        let owed = hold_of(&context, &worker, FIRST).await.unwrap();

        assert!(owed.contains("report_done"), "{owed}");
        assert!(!owed.contains("timeline"), "{owed}");
        let later = hold_of(&context, &worker, FIRST).await.unwrap();
        assert!(
            later.contains("timeline is empty"),
            "the flag was not used: {later}"
        );
    }

    #[tokio::test]
    async fn the_leader_of_a_task_and_a_session_working_an_issue_are_held_for_an_empty_timeline_once()
     {
        let (_dir, context, caller) = issue_session();

        let held = hold_of(&context, &caller, FIRST).await.unwrap();

        assert!(held.contains("timeline is empty"), "{held}");
        assert_eq!(hold_of(&context, &caller, FIRST).await, None);
    }

    #[tokio::test]
    async fn a_parent_with_a_worker_gets_no_empty_timeline_reminder_at_prompt_or_stop() {
        let (dir, context, caller) = issue_session();
        register_under(
            &mut context.store.lock().unwrap(),
            Some(caller.id),
            Agent::Claude,
            "child",
            dir.path(),
        );
        assert!(
            super::super::commands::timeline_at_prompt(&context, &caller)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(hold_of(&context, &caller, FIRST).await, None);
    }

    #[tokio::test]
    async fn a_session_that_answers_to_no_one_is_never_held_for_its_timeline() {
        let (_dir, context, caller, _) = watching(Agent::Claude, None, Vec::new());
        context.holds.turn_began(caller.id, 1_000);
        record(&context, &caller, 10, Status::InProgress);

        assert_eq!(hold_of(&context, &caller, FIRST).await, None);
        let (_dir, context, caller, _) = watching(Agent::Claude, None, Vec::new());
        assert_eq!(hold_of(&context, &caller, FIRST).await, None, "empty");
    }

    #[tokio::test]
    async fn a_worker_that_reported_is_not_held_for_its_timeline() {
        let (_dir, context, worker) = worker();
        context
            .store
            .lock()
            .unwrap()
            .report_done(worker.id, "succeeded", "done", &[])
            .unwrap();

        assert_eq!(hold_of(&context, &worker, FIRST).await, None);
    }

    #[tokio::test]
    async fn a_task_left_in_progress_by_a_turn_that_recorded_nothing_holds_the_stop_once() {
        let (_dir, context, caller) = issue_session();
        record(&context, &caller, 10, Status::InProgress);
        context.holds.turn_began(caller.id, 1_000);

        let held = hold_of(&context, &caller, FIRST).await.unwrap();

        assert!(held.contains("still in progress"), "{held}");
        assert_eq!(hold_of(&context, &caller, FIRST).await, None);
        // A later turn that leaves it so is not asked again.
        context.holds.turn_began(caller.id, 2_000);
        assert_eq!(hold_of(&context, &caller, FIRST).await, None);
    }

    #[tokio::test]
    async fn an_empty_timeline_and_a_stale_one_are_each_asked_once() {
        let (_dir, context, caller) = issue_session();
        assert!(
            hold_of(&context, &caller, FIRST)
                .await
                .unwrap()
                .contains("empty")
        );
        record(&context, &caller, 10, Status::InProgress);
        context.holds.turn_began(caller.id, 1_000);

        let held = hold_of(&context, &caller, FIRST).await.unwrap();

        assert!(held.contains("still in progress"), "{held}");
    }

    #[tokio::test]
    async fn a_journal_that_leaves_no_task_is_as_empty_as_one_with_no_entry() {
        use tsumugi_model::timeline::Op;
        let (_dir, context, caller) = issue_session();
        record(&context, &caller, 10, Status::InProgress);
        context
            .store
            .lock()
            .unwrap()
            .record_timeline(
                &caller.code,
                &Entry {
                    order: None,
                    at_ms: 11,
                    ops: vec![Op::Remove { id: "t10".into() }],
                },
            )
            .unwrap();

        let held = hold_of(&context, &caller, FIRST).await.unwrap();

        assert!(held.contains("timeline is empty"), "{held}");
    }

    #[tokio::test]
    async fn a_task_in_progress_that_the_turn_updated_does_not_hold_the_stop() {
        let (_dir, context, caller) = issue_session();
        record(&context, &caller, 10, Status::InProgress);
        context.holds.turn_began(caller.id, 1_000);
        record(&context, &caller, 1_500, Status::InProgress);

        assert_eq!(hold_of(&context, &caller, FIRST).await, None);
    }

    #[tokio::test]
    async fn a_timeline_with_nothing_in_progress_and_a_turn_of_unknown_start_hold_nothing() {
        let (_dir, context, caller) = issue_session();
        record(&context, &caller, 10, Status::Completed);
        context.holds.turn_began(caller.id, 1_000);
        assert_eq!(hold_of(&context, &caller, FIRST).await, None);

        let (_dir, context, caller) = issue_session();
        record(&context, &caller, 10, Status::InProgress);
        assert_eq!(
            hold_of(&context, &caller, FIRST).await,
            None,
            "no turn began"
        );
    }

    #[tokio::test]
    async fn a_turn_already_kept_going_or_with_work_behind_it_is_not_held_for_the_timeline() {
        let (_dir, context, caller) = issue_session();
        let busy = Stop {
            busy: true,
            ..FIRST
        };

        assert_eq!(hold_of(&context, &caller, CONTINUED).await, None);
        assert_eq!(hold_of(&context, &caller, busy).await, None);
        // Neither used the reminder up.
        assert!(hold_of(&context, &caller, FIRST).await.is_some());
    }

    #[tokio::test]
    async fn a_hold_for_the_timeline_counts_among_the_holds_in_a_row() {
        let (_dir, context, caller) = issue_session();
        context.holds.holds(caller.id);
        context.holds.holds(caller.id);
        context.holds.holds(caller.id);

        assert_eq!(hold_of(&context, &caller, CONTINUED).await, None);

        let (_dir, context, caller) = issue_session();
        assert!(hold_of(&context, &caller, FIRST).await.is_some());
        assert_eq!(context.holds.in_a_row_of(caller.id), 1);
    }

    #[tokio::test]
    async fn the_first_model_call_after_a_turn_ended_begins_a_turn_and_later_ones_do_not() {
        let holds = Holds::default();
        let id = SessionId::new();

        assert!(holds.model_calls(id));
        assert!(!holds.model_calls(id));
        holds.turn_ended(id);
        assert!(holds.model_calls(id));
    }
}
