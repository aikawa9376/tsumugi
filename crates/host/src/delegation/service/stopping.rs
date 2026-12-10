//! Holding an agent at the hook that runs as its turn ends: the messages
//! waiting for it are handed over in place of its stopping, and a supervised
//! worker that said nothing to its supervisor is reminded once that it owes
//! a report or a question.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tsumugi_model::SessionId;

use super::Context;
use super::serve::envelope;
use crate::delegation::{Result, Session};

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
}

/// How each session's turns were held at their stop hooks.
#[derive(Clone, Default)]
pub(super) struct Holds {
    by_session: Arc<Mutex<HashMap<SessionId, Held>>>,
}

impl Holds {
    fn with<T>(&self, id: SessionId, f: impl FnOnce(&mut Held) -> T) -> T {
        let mut held = self.by_session.lock().unwrap_or_else(|e| e.into_inner());
        f(held.entry(id).or_default())
    }

    /// A turn began that no hook held: the count of holds in a row starts over.
    pub(super) fn begins(&self, id: SessionId) {
        self.with(id, |held| held.in_a_row = 0);
    }

    fn may_hold(&self, id: SessionId) -> bool {
        self.with(id, |held| held.in_a_row < IN_A_ROW)
    }

    fn holds(&self, id: SessionId) {
        self.with(id, |held| held.in_a_row += 1);
    }

    /// Notes that `id` is reminded; whether it is the first time.
    fn reminds(&self, id: SessionId) -> bool {
        self.with(id, |held| !std::mem::replace(&mut held.reminded, true))
    }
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
/// it owes its supervisor a report, as a worker. None lets it stop.
pub(super) async fn hold(
    context: &Context,
    caller: &Session,
    stop: Stop,
) -> Result<Option<String>> {
    super::mirroring::sync(context, caller).await;
    let id = caller.id;
    if !stop.continued {
        context.holds.begins(id);
    }
    if !context.holds.may_hold(id) {
        return Ok(None);
    }
    if let Some(messages) = waiting(context, caller).await? {
        context.holds.holds(id);
        return Ok(Some(messages));
    }
    if stop.continued || stop.busy || !context.call(move |store| store.owes_report(id)).await? {
        return Ok(None);
    }
    if !context.holds.reminds(id) {
        return Ok(None);
    }
    context.holds.holds(id);
    Ok(Some(owed(context.settings()?.delegation.ask_opener)))
}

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
    let (id, opener) = (caller.id, caller.parent);
    let taken = context
        .call(move |store| {
            let mut taken = Vec::new();
            while taken.len() < AT_MOST
                && let Some((message, sender)) = store.take_next(id)?
            {
                taken.push(envelope(&message, sender.as_ref(), opener));
            }
            Ok(taken)
        })
        .await?;
    Ok((!taken.is_empty()).then(|| taken.join("\n\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delegation::service::fixtures::{register, register_under, watching};
    use tsumugi_model::Agent;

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

    async fn hold_of(context: &Context, caller: &Session, stop: Stop) -> Option<String> {
        hold(context, caller, stop).await.unwrap()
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
        let (_dir, context, worker) = worker();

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
        let (_dir, context, worker) = worker();

        assert_eq!(hold_of(&context, &worker, CONTINUED).await, None);
        // It was not used up: a turn that ends for good is still reminded.
        assert!(hold_of(&context, &worker, FIRST).await.is_some());
    }

    #[tokio::test]
    async fn a_worker_with_work_running_behind_its_turn_is_not_reminded() {
        let (_dir, context, worker) = worker();
        let busy = Stop {
            busy: true,
            ..FIRST
        };

        assert_eq!(hold_of(&context, &worker, busy).await, None);
        assert!(hold_of(&context, &worker, FIRST).await.is_some());
    }

    #[tokio::test]
    async fn a_worker_that_asked_its_opener_or_reported_is_not_reminded() {
        let (_dir, context, asked) = worker();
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
        let (dir, context, worker) = worker();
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
        let (dir, context, worker) = worker();
        {
            let mut store = context.store.lock().unwrap();
            let sender = register(&mut store, Agent::Codex, "leader", dir.path());
            store.send(sender, worker.id, "go on").unwrap();
        }

        let held = hold_of(&context, &worker, FIRST).await.unwrap();

        assert!(held.contains("go on"), "{held}");
        assert!(!held.contains("report_done"), "{held}");
    }
}
