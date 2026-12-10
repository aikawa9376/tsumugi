//! What the hooks of Antigravity's plugin ask of the work host: which
//! conversation the session holds, where its language server answers, the
//! messages other sessions sent it, and how its turn ended.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tsumugi_agents::antigravity::Endpoint;
use tsumugi_model::{Agent, SessionId};

use super::Context;
use super::serve::answer;
use super::stopping::{Stop, hold, waiting};
use crate::delegation::{Result, Session, protocol};
use crate::hooked::Told;

/// What the hooks of each session told, kept while the work host runs: the
/// address of a language server lasts as long as its `agy` does.
#[derive(Clone, Default)]
pub(super) struct Hooks {
    heard: Arc<Mutex<HashMap<SessionId, Option<Endpoint>>>>,
}

impl Hooks {
    /// Note that a hook of `id` ran, telling `endpoint` if it did; whether it
    /// is the first the work host has heard from the session.
    fn hear(&self, id: SessionId, endpoint: Option<Endpoint>) -> bool {
        let mut heard = self.heard.lock().expect("the hooks' lock");
        let first = !heard.contains_key(&id);
        let known = heard.entry(id).or_default();
        if endpoint.is_some() {
            *known = endpoint;
        }
        first
    }

    /// Where the language server of `id` answers, once a hook told.
    pub(super) fn endpoint(&self, id: SessionId) -> Option<Endpoint> {
        self.heard
            .lock()
            .expect("the hooks' lock")
            .get(&id)
            .cloned()
            .flatten()
    }
}

/// Take in what the hook `asked` tells of `caller`'s conversation and
/// language server, and answer what its agent is to be told, if anything:
/// Tsumugi's instructions as the conversation starts, the messages waiting
/// for it as it is about to think, and, as it is about to stop, what keeps its
/// turn going; a turn that is let end is told to the work host as ended or
/// failed.
pub(super) async fn hook(
    context: &Context,
    caller: &Session,
    asked: protocol::AntigravityHook,
) -> Result<Value> {
    if caller.agent != Agent::Antigravity {
        return answer(protocol::Note { note: None });
    }
    let endpoint = asked
        .address
        .clone()
        .zip(asked.csrf.clone())
        .map(|(address, csrf)| Endpoint { address, csrf });
    let first = context.antigravity.hear(caller.id, endpoint);
    if let Some(conversation) = asked.conversation.as_deref().filter(|c| !c.is_empty()) {
        // What the first hook of a session names is its conversation, which
        // corrects a guess made from what `agy` keeps on disk. Later ones
        // may be the conversations of its subagents.
        let held = caller.conversation.as_deref();
        if held.is_none() || (first && held != Some(conversation)) {
            let (id, learned) = (caller.id, conversation.to_owned());
            context
                .call(move |store| store.learn_conversation(id, &learned))
                .await?;
        }
    }
    let note = match asked.event.as_str() {
        "SessionStart" => {
            super::commands::goes_on(caller);
            Some(instructions(context, caller)?)
        }
        "PreInvocation" => {
            super::mirroring::sync(context, caller).await;
            // A model call begins a turn, or goes on with one.
            super::commands::goes_on(caller);
            let messages = waiting(context, caller).await?;
            // Only the first of a turn is told of the timeline, as a prompt
            // is: Antigravity's hooks tell no prompt.
            let timeline = if context.holds.model_calls(caller.id) {
                context
                    .holds
                    .turn_began(caller.id, crate::delegation::now_ms());
                super::commands::timeline_at_prompt(context, caller).await?
            } else {
                None
            };
            match (messages, timeline) {
                (Some(messages), Some(timeline)) => Some(format!("{messages}\n\n{timeline}")),
                (messages, timeline) => messages.or(timeline),
            }
        }
        "Stop" => stopped(context, caller, &asked).await,
        _ => None,
    };
    answer(protocol::Note { note })
}

/// What keeps `caller`'s agent going as the turn it ends is let end or is
/// not: a turn that ended plainly is held by what waits for it, or told as
/// ended; one that failed is told as failed, and one the user cancelled, or
/// that hit a limit, is left to the screen. A hold that cannot be made lets
/// the agent stop.
async fn stopped(
    context: &Context,
    caller: &Session,
    asked: &protocol::AntigravityHook,
) -> Option<String> {
    match asked.reason.as_deref() {
        None | Some("NO_TOOL_CALL") => {
            let stop = Stop {
                continued: asked.continued,
                busy: asked.busy,
            };
            match hold(context, caller, stop).await {
                Ok(Some(note)) => return Some(note),
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "cannot hold a turn at its stop hook"),
            }
            context.holds.turn_ended(caller.id);
            if caller.terminal.is_some() {
                crate::turn_snapshots::stopped(&context.root, caller.id, &caller.cwd).await;
            }
            super::commands::tells(context, caller, Told::TurnEnded);
        }
        Some("ERROR") => {
            context.holds.turn_ended(caller.id);
            if caller.terminal.is_some() {
                crate::turn_snapshots::stopped(&context.root, caller.id, &caller.cwd).await;
            }
            super::commands::tells(context, caller, Told::Failed);
        }
        Some(_) => context.holds.turn_ended(caller.id),
    }
    None
}

/// What `caller`'s agent is told as its conversation starts.
fn instructions(context: &Context, caller: &Session) -> Result<String> {
    let settings = context.settings()?;
    let scratch = crate::scratch::holds(
        &crate::settings::scratch_folder(&settings, &crate::paths::home()),
        &caller.cwd,
    );
    let told = crate::delegation::launch::antigravity_instructions(
        &context.program,
        scratch,
        settings.delegation.ask_opener,
    );
    Ok(if settings.rename_sessions && !caller.name_given {
        format!(
            "{told}\n\n{}",
            crate::delegation::launch::naming(&caller.name)
        )
    } else {
        told
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delegation::service::fixtures::{register, watching};

    fn told(event: &str, reason: Option<&str>) -> protocol::AntigravityHook {
        protocol::AntigravityHook {
            event: event.into(),
            reason: reason.map(Into::into),
            ..Default::default()
        }
    }

    fn note(answer: Value) -> Option<String> {
        serde_json::from_value::<protocol::Note>(answer)
            .unwrap()
            .note
    }

    /// A session of Antigravity, and a message another session sent it.
    fn messaged(body: &str) -> (tempfile::TempDir, Context, Session) {
        let (dir, context, caller, _) = watching(Agent::Antigravity, None, Vec::new());
        {
            let mut store = context.store.lock().unwrap();
            let sender = register(&mut store, Agent::Claude, "leader", dir.path());
            store.send(sender, caller.id, body).unwrap();
        }
        (dir, context, caller)
    }

    #[tokio::test]
    async fn a_message_waiting_as_the_turn_ends_keeps_the_agent_going_once() {
        let (_dir, context, caller) = messaged("the tests pass");
        let first = note(
            hook(&context, &caller, told("Stop", Some("NO_TOOL_CALL")))
                .await
                .unwrap(),
        )
        .unwrap();
        assert!(first.starts_with("[message] from leader"), "{first}");
        assert!(first.ends_with("the tests pass"), "{first}");
        let again = hook(&context, &caller, told("Stop", Some("NO_TOOL_CALL")))
            .await
            .unwrap();
        assert_eq!(note(again), None, "a message is handed over once");
    }

    #[tokio::test]
    async fn a_turn_the_user_cancelled_or_that_failed_is_not_kept_going_with_a_message() {
        let (_dir, context, caller) = messaged("hello");
        for reason in ["USER_CANCELED", "ERROR", "MAX_INVOCATIONS"] {
            let answer = hook(&context, &caller, told("Stop", Some(reason)))
                .await
                .unwrap();
            assert_eq!(note(answer), None, "{reason}");
        }
        let next = hook(&context, &caller, told("PreInvocation", None))
            .await
            .unwrap();
        assert!(
            note(next).unwrap().starts_with("[message]"),
            "left for the next call"
        );
    }

    #[tokio::test]
    async fn the_messages_waiting_as_the_model_is_called_go_in_with_the_call_in_order() {
        let (dir, context, caller) = messaged("first");
        {
            let mut store = context.store.lock().unwrap();
            let other = register(&mut store, Agent::Codex, "helper", dir.path());
            store.send(other, caller.id, "second").unwrap();
        }
        let both = note(
            hook(&context, &caller, told("PreInvocation", None))
                .await
                .unwrap(),
        )
        .unwrap();
        let (first, second) = (both.find("first").unwrap(), both.find("second").unwrap());
        assert!(first < second, "{both}");
        assert!(both.contains("from helper"), "{both}");
        let again = hook(&context, &caller, told("PreInvocation", None))
            .await
            .unwrap();
        assert_eq!(note(again), None);
    }

    #[tokio::test]
    async fn the_first_model_call_of_a_turn_reminds_a_session_whose_timeline_is_empty() {
        let (_dir, context, caller, _) = watching(Agent::Antigravity, None, Vec::new());

        let first = note(
            hook(&context, &caller, told("PreInvocation", None))
                .await
                .unwrap(),
        )
        .unwrap();

        assert!(first.contains("`timeline_tasks`"), "{first}");
        let later = hook(&context, &caller, told("PreInvocation", None))
            .await
            .unwrap();
        assert_eq!(note(later), None, "the turn is the same");
    }

    #[tokio::test]
    async fn the_first_model_call_of_the_next_turn_reminds_again_while_the_timeline_is_empty() {
        let (_dir, context, caller, _) = watching(Agent::Antigravity, None, Vec::new());
        hook(&context, &caller, told("PreInvocation", None))
            .await
            .unwrap();
        hook(&context, &caller, told("Stop", Some("NO_TOOL_CALL")))
            .await
            .unwrap();

        let next = hook(&context, &caller, told("PreInvocation", None))
            .await
            .unwrap();

        assert!(note(next).unwrap().contains("`timeline_tasks`"));
    }

    #[tokio::test]
    async fn a_turn_a_stop_hook_kept_going_goes_on_with_the_same_turn() {
        let (_dir, context, caller) = messaged("go on");
        hook(&context, &caller, told("PreInvocation", None))
            .await
            .unwrap();
        // Nothing is waiting any more, but a message sent meanwhile holds the stop.
        {
            let mut store = context.store.lock().unwrap();
            let sender = register(&mut store, Agent::Claude, "again", _dir.path());
            store.send(sender, caller.id, "more").unwrap();
        }
        let held = hook(&context, &caller, told("Stop", Some("NO_TOOL_CALL")))
            .await
            .unwrap();
        assert!(note(held).is_some());

        let next = hook(&context, &caller, told("PreInvocation", None))
            .await
            .unwrap();

        assert_eq!(note(next), None);
    }

    #[tokio::test]
    async fn a_timeline_that_holds_tasks_is_not_reminded_at_a_model_call() {
        let (_dir, context, caller, _) = watching(Agent::Antigravity, None, Vec::new());
        recorded(&context, &caller);

        let first = hook(&context, &caller, told("PreInvocation", None))
            .await
            .unwrap();

        assert_eq!(note(first), None);
    }

    #[tokio::test]
    async fn the_conversation_starts_with_tsumugi_s_instructions_and_how_to_wait() {
        let (_dir, context, caller, _) = watching(Agent::Antigravity, None, Vec::new());
        let told = note(
            hook(&context, &caller, told("SessionStart", None))
                .await
                .unwrap(),
        )
        .unwrap();
        assert!(told.contains("You run in Tsumugi"), "{told}");
        assert!(told.contains("/tsumugi terminal start"), "{told}");
        assert!(
            told.contains("end your turn instead of calling `wait`"),
            "{told}"
        );
    }

    #[tokio::test]
    async fn the_first_hook_names_the_conversation_and_later_ones_leave_it_be() {
        let (_dir, context, caller, _) = watching(Agent::Antigravity, None, Vec::new());
        let ask = |conversation: &str| protocol::AntigravityHook {
            conversation: Some(conversation.into()),
            ..told("PreInvocation", None)
        };
        let held = |context: &Context| {
            context
                .store
                .lock()
                .unwrap()
                .known(caller.id)
                .unwrap()
                .conversation
        };
        // A guess made from what `agy` kept on disk is corrected.
        hook(&context, &caller, ask("real")).await.unwrap();
        assert_eq!(held(&context).as_deref(), Some("real"));
        // The conversation of a subagent is not the session's.
        let now = context.store.lock().unwrap().known(caller.id).unwrap();
        hook(&context, &now, ask("subagent")).await.unwrap();
        assert_eq!(held(&context).as_deref(), Some("real"));
    }

    #[tokio::test]
    async fn a_session_without_a_conversation_is_told_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let (_dir, context, _, _) = watching(Agent::Antigravity, None, Vec::new());
        let bare = {
            let mut store = context.store.lock().unwrap();
            let id = register(&mut store, Agent::Antigravity, "bare", dir.path());
            store.known(id).unwrap()
        };
        assert_eq!(bare.conversation, None);
        let ask = protocol::AntigravityHook {
            conversation: Some("c1".into()),
            ..told("SessionStart", None)
        };
        // Even a later hook says it when none is known.
        context.antigravity.hear(bare.id, None);
        hook(&context, &bare, ask).await.unwrap();
        let now = context.store.lock().unwrap().known(bare.id).unwrap();
        assert_eq!(now.conversation.as_deref(), Some("c1"));
    }

    #[tokio::test]
    async fn the_language_server_a_hook_names_is_kept_until_another_is_named() {
        let (_dir, context, caller, _) = watching(Agent::Antigravity, None, Vec::new());
        assert_eq!(context.antigravity.endpoint(caller.id), None);
        let with = |address: Option<&str>, csrf: Option<&str>| protocol::AntigravityHook {
            address: address.map(Into::into),
            csrf: csrf.map(Into::into),
            ..told("PreInvocation", None)
        };
        hook(&context, &caller, with(None, None)).await.unwrap();
        assert_eq!(context.antigravity.endpoint(caller.id), None);
        hook(&context, &caller, with(Some("127.0.0.1:1"), None))
            .await
            .unwrap();
        assert_eq!(context.antigravity.endpoint(caller.id), None, "no token");
        hook(&context, &caller, with(Some("127.0.0.1:1"), Some("t")))
            .await
            .unwrap();
        let endpoint = Endpoint {
            address: "127.0.0.1:1".into(),
            csrf: "t".into(),
        };
        assert_eq!(
            context.antigravity.endpoint(caller.id),
            Some(endpoint.clone())
        );
        hook(&context, &caller, with(None, None)).await.unwrap();
        assert_eq!(context.antigravity.endpoint(caller.id), Some(endpoint));
    }

    /// A session of Antigravity that runs in the terminal `terminal`, and how
    /// the work host sees its hooks tell the turn stands as `reported`.
    fn terminal(terminal: u128) -> (tempfile::TempDir, Context, Session, String) {
        let (dir, context, mut caller, _) = watching(Agent::Antigravity, None, Vec::new());
        caller.terminal = Some(terminal);
        (dir, context, caller, tsumugi_model::daemon::hex(terminal))
    }

    fn stood(session: &str) -> Option<tsumugi_model::State> {
        crate::hooked::peek(session, &tsumugi_model::State::Working, None).map(|told| told.state)
    }

    #[tokio::test]
    async fn a_turn_that_ends_plainly_is_told_to_the_work_host_and_the_next_model_call_forgets_it()
    {
        let (_dir, context, caller, session) = terminal(0xa701);

        hook(&context, &caller, told("Stop", Some("NO_TOOL_CALL")))
            .await
            .unwrap();
        assert_eq!(stood(&session), Some(tsumugi_model::State::Done));

        hook(&context, &caller, told("PreInvocation", None))
            .await
            .unwrap();
        assert_eq!(stood(&session), None);
    }

    #[tokio::test]
    async fn a_turn_that_failed_is_told_as_failed_and_one_the_user_cancelled_tells_nothing() {
        let (_dir, context, caller, session) = terminal(0xa702);
        hook(&context, &caller, told("Stop", Some("ERROR")))
            .await
            .unwrap();
        assert_eq!(stood(&session), Some(tsumugi_model::State::Failed));

        let (_dir, context, caller, session) = terminal(0xa703);
        for reason in ["USER_CANCELED", "MAX_INVOCATIONS", "TERMINAL_STEP_TYPE"] {
            hook(&context, &caller, told("Stop", Some(reason)))
                .await
                .unwrap();
            assert_eq!(stood(&session), None, "{reason}");
        }
    }

    #[tokio::test]
    async fn a_turn_kept_going_by_a_message_is_not_told_as_ended() {
        let (_dir, context, mut caller, _) = watching(Agent::Antigravity, None, Vec::new());
        caller.terminal = Some(0xa704);
        let session = tsumugi_model::daemon::hex(0xa704);
        {
            let mut store = context.store.lock().unwrap();
            let sender = register(&mut store, Agent::Claude, "leader", _dir.path());
            store.send(sender, caller.id, "go on").unwrap();
        }

        hook(&context, &caller, told("Stop", None)).await.unwrap();

        assert_eq!(stood(&session), None);
    }

    /// Journal a task of `session`, so that its timeline is not empty.
    fn recorded(context: &Context, session: &Session) {
        context
            .store
            .lock()
            .unwrap()
            .record_timeline(
                &session.code,
                &tsumugi_model::timeline::Entry {
                    at_ms: 1,
                    ops: vec![tsumugi_model::timeline::Op::Add {
                        id: "a".into(),
                        parent: None,
                        title: "Work".into(),
                        weight: None,
                        status: Some(tsumugi_model::timeline::Status::Completed),
                        progress: None,
                        description: None,
                        note: None,
                    }],
                },
            )
            .unwrap();
    }

    /// A worker of Antigravity a supervisor supervises.
    fn worker(terminal: u128) -> (tempfile::TempDir, Context, Session) {
        let (dir, context, supervisor, _) = watching(Agent::Claude, None, Vec::new());
        let worker = {
            let mut store = context.store.lock().unwrap();
            let id = crate::delegation::service::fixtures::register_under(
                &mut store,
                Some(supervisor.id),
                Agent::Antigravity,
                "worker",
                dir.path(),
            );
            store.supervise(id).unwrap();
            let mut worker = store.known(id).unwrap();
            worker.terminal = Some(terminal);
            worker
        };
        (dir, context, worker)
    }

    #[tokio::test]
    async fn a_worker_that_stops_saying_nothing_is_reminded_once_and_not_told_as_ended() {
        let (_dir, context, worker) = worker(0xa705);
        let session = tsumugi_model::daemon::hex(0xa705);
        recorded(&context, &worker);

        let first = note(
            hook(&context, &worker, told("Stop", Some("NO_TOOL_CALL")))
                .await
                .unwrap(),
        )
        .unwrap();
        assert!(first.contains("`report_done`"), "{first}");
        assert_eq!(stood(&session), None);

        let again = hook(&context, &worker, told("Stop", Some("NO_TOOL_CALL")))
            .await
            .unwrap();
        assert_eq!(note(again), None);
        assert_eq!(stood(&session), Some(tsumugi_model::State::Done));
    }

    #[tokio::test]
    async fn a_worker_whose_background_work_still_runs_is_not_reminded() {
        let (_dir, context, worker) = worker(0xa706);
        let busy = protocol::AntigravityHook {
            busy: true,
            ..told("Stop", Some("NO_TOOL_CALL"))
        };

        let answer = hook(&context, &worker, busy).await.unwrap();

        assert_eq!(note(answer), None);
    }

    #[tokio::test]
    async fn a_turn_a_stop_hook_kept_going_is_not_reminded() {
        let (_dir, context, worker) = worker(0xa707);
        let continued = protocol::AntigravityHook {
            continued: true,
            ..told("Stop", Some("NO_TOOL_CALL"))
        };

        let answer = hook(&context, &worker, continued).await.unwrap();

        assert_eq!(note(answer), None);
    }

    #[tokio::test]
    async fn a_session_of_another_agent_is_told_nothing_and_loses_no_message() {
        let (dir, context, caller, _) = watching(Agent::Claude, None, Vec::new());
        {
            let mut store = context.store.lock().unwrap();
            let sender = register(&mut store, Agent::Codex, "helper", dir.path());
            store.send(sender, caller.id, "hi").unwrap();
        }
        let answer = hook(&context, &caller, told("Stop", None)).await.unwrap();
        assert_eq!(note(answer), None);
        assert!(
            context
                .store
                .lock()
                .unwrap()
                .next_undelivered(caller.id)
                .unwrap()
                .is_some()
        );
    }
}
