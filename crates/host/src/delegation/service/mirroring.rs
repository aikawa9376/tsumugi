//! Following the plan an agent keeps in a tool of its own onto its session's
//! timeline: what the hooks of Claude Code and the plugin of OpenCode tell as
//! the tool ends, and what the transcripts of Codex and Antigravity hold when
//! a prompt arrives, a turn ends or a model call begins.
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use serde_json::Value;
use tsumugi_agents::ConversationReader;
use tsumugi_model::timeline::{Timeline, mirror};
use tsumugi_model::{Agent, SessionId};

use super::Context;
use crate::delegation::{Result, Session, protocol};

/// Follow the call of the agent's plan tool that the hook around it told:
/// nothing for a tool that is not one, or while the session records with
/// Tsumugi's own tool.
pub(super) async fn follow(
    context: &Context,
    caller: &Session,
    told: protocol::Plan,
) -> Result<Value> {
    if let Some(change) = mirror::read(&told.tool, &told.input, told.output.as_ref()) {
        apply(context, caller, change).await?;
    }
    Ok(Value::Null)
}

/// Follow the plan the transcript of a session whose agent writes its plan
/// there holds, as of its latest call: nothing for any other agent. It
/// never fails the hook it runs in.
pub(super) async fn sync(context: &Context, caller: &Session) {
    if !matches!(caller.agent, Agent::Codex | Agent::Antigravity) {
        return;
    }
    if let Err(error) = read(context, caller).await {
        tracing::warn!(%error, "cannot follow the plan in the transcript");
    }
}

async fn read(context: &Context, caller: &Session) -> Result<()> {
    let code = caller.code.clone();
    if context
        .call(move |store| Ok(mirror::explicit(&store.timeline_of(&code)?)))
        .await?
    {
        return Ok(());
    }
    let id = caller.id;
    let Some(session) = context
        .watched
        .host()
        .work()
        .tree()
        .sessions()
        .iter()
        .find(|s| s.delegation == Some(id))
        .cloned()
    else {
        return Ok(());
    };
    if session.session_id.is_empty() {
        return Ok(());
    }
    // Its plan is whole in each call, so the latest says all.
    let Some(last) = latest(session).await else {
        return Ok(());
    };
    if let Some(change) = mirror::read(&last.tool, &last.input, None) {
        apply(context, caller, change).await?;
    }
    Ok(())
}

/// What a reader of a session's conversation kept, with the conversation it
/// reads.
type Held = (String, Box<dyn ConversationReader>);

/// The reader of each session's transcript read, kept while it runs so
/// that a call is read from where the last was.
static READERS: LazyLock<Mutex<HashMap<SessionId, Held>>> = LazyLock::new(Default::default);

pub(crate) fn keep_only(kept: &[SessionId]) {
    READERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|id, _| kept.contains(id));
}

/// The latest call of the plan tool in `session`'s transcript.
async fn latest(session: tsumugi_model::Session) -> Option<tsumugi_agents::links::PlanCall> {
    let id = session.delegation?;
    let held = READERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id)
        .filter(|(conversation, _)| *conversation == session.session_id);
    let mut reader = match held {
        Some((_, reader)) => reader,
        None => {
            let context = crate::programs::of_session(&session).await.ok()?;
            tsumugi_agents::adapter(session.agent).transcript(
                &context,
                &crate::paths::home(),
                &session,
            )?
        }
    };
    let (reader, last) = crate::environment::spawn_blocking(move || {
        reader.read();
        let last = reader.plans().pop();
        (reader, last)
    })
    .await
    .ok()?;
    READERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id, (session.session_id, reader));
    last
}

/// Bring the mirror of `caller`'s timeline to what `change` says, recording
/// only what differs. Nothing while the session records with Tsumugi's own
/// tool.
async fn apply(context: &Context, caller: &Session, change: mirror::Change) -> Result<()> {
    let code = caller.code.clone();
    context
        .call(move |store| {
            let entries = store.timeline_of(&code)?;
            if mirror::explicit(&entries) {
                return Ok(());
            }
            let entry = mirror::entry(
                &Timeline::replay(&entries),
                &change,
                crate::delegation::now_ms(),
            );
            if entry.ops.is_empty() && entry.order.is_none() {
                return Ok(());
            }
            store.record_timeline(&code, &entry)
        })
        .await
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tsumugi_model::timeline::{Entry, mirror::TOP};

    use super::super::fixtures::conversation_watch;
    use super::*;
    use crate::delegation::Code;

    #[test]
    fn only_active_transcript_readers_are_kept() {
        struct Reader;
        impl ConversationReader for Reader {
            fn read(&mut self) -> tsumugi_agents::links::Links {
                unreachable!()
            }
        }
        let active = SessionId::new();
        let ended = SessionId::new();
        for id in [active, ended] {
            READERS
                .lock()
                .unwrap()
                .insert(id, (String::new(), Box::new(Reader)));
        }
        keep_only(&[active]);
        let mut readers = READERS.lock().unwrap();
        assert!(readers.remove(&active).is_some());
        assert!(!readers.contains_key(&ended));
    }

    fn told(tool: &str, input: Value) -> protocol::Plan {
        protocol::Plan {
            tool: tool.into(),
            input,
            output: None,
        }
    }

    fn todos(items: &[(&str, &str)]) -> protocol::Plan {
        let items: Vec<_> = items
            .iter()
            .map(|(content, status)| json!({"content": content, "status": status}))
            .collect();
        told("TodoWrite", json!({"todos": items}))
    }

    fn journal(context: &Context, caller: &Session) -> Vec<Entry> {
        context
            .store
            .lock()
            .unwrap()
            .timeline_of(&caller.code)
            .unwrap()
    }

    fn tasks(ops: Value) -> protocol::TimelineTasks {
        serde_json::from_value(json!({ "ops": ops })).unwrap()
    }

    #[tokio::test]
    async fn a_session_that_never_recorded_has_a_timeline_that_is_not_empty_once_its_plan_is_followed()
     {
        let (_dir, context, caller, _) = conversation_watch("plan");
        follow(
            &context,
            &caller,
            todos(&[("a", "in_progress"), ("b", "pending")]),
        )
        .await
        .unwrap();
        let timeline = Timeline::replay(&journal(&context, &caller));
        assert_eq!(timeline.children(None).count(), 1);
        assert_eq!(timeline.children(Some(TOP)).count(), 2);
    }

    #[tokio::test]
    async fn a_reordered_plan_is_journaled_once_even_without_operations() {
        let (_dir, context, caller, _) = conversation_watch("plan");
        for (a, b) in [("a", "b"), ("b", "a"), ("b", "a")] {
            follow(&context, &caller, todos(&[(a, "pending"), (b, "pending")]))
                .await
                .unwrap();
        }
        let entries = journal(&context, &caller);
        assert_eq!(entries.len(), 2);
        assert!(entries[0].order.is_none());
        assert!(entries[1].ops.is_empty());
        assert!(entries[1].order.is_some());
        assert_eq!(Timeline::replay(&entries).rows(TOP)[0].task.title, "b");
    }

    #[tokio::test]
    async fn the_same_list_again_adds_nothing_to_the_journal_and_a_change_adds_one_entry() {
        let (_dir, context, caller, _) = conversation_watch("plan");
        let same = || todos(&[("a", "in_progress"), ("b", "pending")]);
        follow(&context, &caller, same()).await.unwrap();
        follow(&context, &caller, same()).await.unwrap();
        assert_eq!(journal(&context, &caller).len(), 1);
        follow(
            &context,
            &caller,
            todos(&[("a", "completed"), ("b", "pending")]),
        )
        .await
        .unwrap();
        assert_eq!(journal(&context, &caller).len(), 2);
    }

    #[tokio::test]
    async fn claude_code_s_task_tools_make_and_change_one_item_each() {
        let (_dir, context, caller, _) = conversation_watch("plan");
        let create = |subject: &str, said: &str| protocol::Plan {
            tool: "TaskCreate".into(),
            input: json!({"subject": subject}),
            output: Some(json!(said)),
        };
        follow(
            &context,
            &caller,
            create("a", "Task #1 created successfully: a"),
        )
        .await
        .unwrap();
        follow(
            &context,
            &caller,
            create("b", "Task #2 created successfully: b"),
        )
        .await
        .unwrap();
        follow(
            &context,
            &caller,
            told(
                "TaskUpdate",
                json!({"taskId": "2", "status": "in_progress"}),
            ),
        )
        .await
        .unwrap();
        let timeline = Timeline::replay(&journal(&context, &caller));
        let steps: Vec<_> = timeline
            .children(Some(TOP))
            .map(|t| (t.id.as_str(), t.status))
            .collect();
        assert_eq!(
            steps,
            [
                ("mirror:t1", tsumugi_model::timeline::Status::Pending),
                ("mirror:t2", tsumugi_model::timeline::Status::InProgress)
            ]
        );
    }

    #[tokio::test]
    async fn the_first_call_of_tsumugi_s_own_tool_removes_the_followed_tree_and_the_agent_s_own_tool_then_adds_nothing()
     {
        let (_dir, context, caller, _) = conversation_watch("plan");
        follow(&context, &caller, todos(&[("a", "pending")]))
            .await
            .unwrap();
        super::super::commands::record_timeline(
            &context,
            &caller,
            tasks(json!([{"op": "add", "id": "goal", "title": "On purpose"}])),
        )
        .await
        .unwrap();
        let kept = journal(&context, &caller);
        let timeline = Timeline::replay(&kept);
        assert!(timeline.task(TOP).is_none());
        assert_eq!(timeline.children(None).count(), 1);
        assert!(timeline.task("goal").is_some());
        follow(
            &context,
            &caller,
            todos(&[("a", "completed"), ("z", "pending")]),
        )
        .await
        .unwrap();
        assert_eq!(journal(&context, &caller), kept);
    }

    #[tokio::test]
    async fn a_call_of_the_session_s_own_tool_that_cannot_be_made_leaves_the_followed_tree() {
        let (_dir, context, caller, _) = conversation_watch("plan");
        follow(&context, &caller, todos(&[("a", "pending")]))
            .await
            .unwrap();
        super::super::commands::record_timeline(
            &context,
            &caller,
            tasks(json!([{"op": "remove", "id": "ghost"}])),
        )
        .await
        .unwrap_err();
        let timeline = Timeline::replay(&journal(&context, &caller));
        assert!(timeline.task(TOP).is_some());
        // Nothing was explicit, so the agent's own tool is still followed.
        follow(&context, &caller, todos(&[("a", "completed")]))
            .await
            .unwrap();
        assert_eq!(journal(&context, &caller).len(), 2);
    }

    #[tokio::test]
    async fn tsumugi_s_own_tool_refuses_a_task_id_of_the_followed_tree() {
        let (_dir, context, caller, _) = conversation_watch("plan");
        for ops in [
            json!([{"op": "add", "id": "mirror:9", "title": "x"}]),
            json!([{"op": "add", "id": "ok", "title": "x"}, {"op": "update", "id": TOP, "status": "completed"}]),
            json!([{"op": "add", "id": "y", "parent": "mirror:plan", "title": "x"}]),
        ] {
            let refused = super::super::commands::record_timeline(&context, &caller, tasks(ops))
                .await
                .unwrap_err();
            assert_eq!(refused.code, Code::Invalid);
            assert!(refused.message.contains("mirror:"), "{}", refused.message);
        }
        assert!(journal(&context, &caller).is_empty());
    }

    #[tokio::test]
    async fn a_session_whose_agent_keeps_its_plan_in_hooks_is_not_read_from_a_transcript() {
        // A Codex session not in the tree, as in these tests, has nothing to read, and
        // an agent that is not read from a transcript is not looked for at all.
        let (_dir, context, mut caller, _) = conversation_watch("plan");
        sync(&context, &caller).await;
        caller.agent = Agent::Claude;
        sync(&context, &caller).await;
        assert!(journal(&context, &caller).is_empty());
    }
}
