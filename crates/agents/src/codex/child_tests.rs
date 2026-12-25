use super::{subagents::Behind, transcript::Transcript};
use crate::{ConversationReader, WorkBehind, testing::append};
use serde_json::json;
use tsumugi_model::subagents::{Standing, Step};

#[test]
fn children_refresh_after_the_parent_turn_and_ignore_incomplete_lines_and_other_parents() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("sessions")).unwrap();
    let id = |i| format!("00000000-0000-0000-0000-{i:012}");
    let path = |i| root.join(format!("sessions/rollout-example-{}.jsonl", id(i)));
    let mut reader = Transcript::open(root.into(), id(0), root, root);
    let mut behind = Behind::new(root.into(), id(0));
    for i in 1..=6 {
        let call = format!("launch{i}");
        for payload in [
            json!({"type":"function_call","name":"spawn_agent","call_id":call,"arguments":r#"{"message":"Check labels"}"#}),
            json!({"type":"function_call_output","call_id":call,"output":json!({"agent_id":id(i)}).to_string()}),
        ] {
            append(
                &path(0),
                &format!("{}\n", json!({"type":"response_item","payload":payload})),
            );
        }
        if i == 6 {
            continue;
        }
        let parent = if i == 5 { id(9) } else { id(0) };
        append(
            &path(i),
            &format!(
                "{}\n",
                json!({"type":"session_meta","payload":{"id":id(i),"source":{"subagent":{"thread_spawned_from_id":parent}}}})
            ),
        );
    }
    let event = |i, kind| {
        append(
            &path(i),
            &format!("{}\n", json!({"type":"event_msg","payload":{"type":kind}})),
        )
    };
    event(0, "task_complete");
    event(2, "error");
    event(3, "turn_aborted");
    std::fs::File::options()
        .write(true)
        .open(path(4))
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    append(
        &path(1),
        r#"{"type":"response_item","payload":{"type":"function_call","name":"search","arguments":"{}"}}
{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"text":"Checked"}]}}"#,
    );
    assert!(behind.follow().running);
    let list = reader.read().agents;
    assert_eq!(list[0].prompt, "Check labels");
    assert!(matches!(list[0].steps.as_slice(),[Step::Tool{name,..}] if name=="search"));
    assert!(!list.iter().any(|a| a.id == Some(id(5))));
    for (i, state) in [
        (1, Standing::Running),
        (2, Standing::Failed),
        (3, Standing::Stopped),
        (4, Standing::Stopped),
    ] {
        assert_eq!(
            list.iter().find(|a| a.id == Some(id(i))).unwrap().standing,
            state
        );
    }
    let first = reader.stamp();
    append(&path(1), "\n");
    event(1, "task_complete");
    assert_ne!(reader.stamp(), first);
    assert!(!behind.follow().running);
    let list = reader.read().agents;
    let finished = list.iter().find(|a| a.id == Some(id(1))).unwrap();
    assert_eq!(finished.standing, Standing::Done);
    assert_eq!(finished.steps.last(), Some(&Step::Said("Checked".into())));
}

#[test]
fn a_fork_skips_inherited_steps_and_a_parent_notice_can_end_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("sessions")).unwrap();
    let parent = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    let child = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
    let path = |id| root.join(format!("sessions/rollout-example-{id}.jsonl"));
    let mut reader = Transcript::open(root.into(), parent.into(), root, root);
    let spawn = json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"SubAgentActivity","kind":"started","agent_thread_id":child,"agent_path":"/root/check"}}});
    append(&path(parent), &format!("{spawn}\n"));
    let meta = json!({"type":"session_meta","payload":{"id":child,"subagent_history_start_ordinal":3,"source":{"subagent":{"thread_spawn":{"parent_thread_id":parent}}}}});
    append(&path(child), &format!("{meta}\n"));
    append(
        &path(child),
        r#"{"ordinal":1,"type":"response_item","payload":{"type":"function_call","name":"inherited"}}
{"ordinal":2,"type":"event_msg","payload":{"type":"turn_aborted"}}
{"ordinal":3,"type":"event_msg","payload":{"type":"task_started"}}
"#,
    );
    let list = reader.read().agents;
    assert_eq!(list[0].standing, Standing::Running);
    assert!(list[0].steps.is_empty());
    let notice = format!(
        "<subagent_notification>{}</subagent_notification>",
        json!({"agent_id":child,"status":{"errored":"Unavailable"}})
    );
    let message = json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"text":notice}]}});
    append(&path(parent), &format!("{message}\n"));
    assert_eq!(reader.read().agents[0].standing, Standing::Failed);
}

#[test]
fn a_late_rollout_is_found_and_parent_tool_results_can_end_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("sessions")).unwrap();
    let parent = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    let child = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
    let path = |id| root.join(format!("sessions/rollout-example-{id}.jsonl"));
    for (tool, output, expected) in [
        (
            "close_agent",
            json!({"previous_status":"running"}),
            Standing::Stopped,
        ),
        (
            "wait_agent",
            json!({"status":{(child):{"completed":"Checked"}}}),
            Standing::Done,
        ),
    ] {
        let mut reader = Transcript::open(root.into(), parent.into(), root, root);
        std::fs::write(path(parent), "").unwrap();
        let response = |payload| {
            append(
                &path(parent),
                &format!("{}\n", json!({"type":"response_item","payload":payload})),
            )
        };
        response(
            json!({"type":"function_call","name":"spawn_agent","arguments":"{}","call_id":"launch"}),
        );
        response(
            json!({"type":"function_call_output","call_id":"launch","output":json!({"agent_id":child}).to_string()}),
        );
        assert!(reader.read().agents.is_empty());
        let stamp = reader.stamp();
        // Some file systems timestamp both creations in the same tick.
        std::thread::sleep(std::time::Duration::from_millis(10));
        let meta = json!({"type":"session_meta","payload":{"id":child,"source":{"subagent":{"thread_spawned_from_id":parent}}}});
        append(&path(child), &format!("{meta}\n"));
        assert_ne!(reader.stamp(), stamp);
        assert_eq!(reader.read().agents[0].standing, Standing::Running);
        response(
            json!({"type":"function_call","name":tool,"arguments":json!({"id":child}).to_string(),"call_id":"check"}),
        );
        response(
            json!({"type":"function_call_output","call_id":"check","output":output.to_string()}),
        );
        assert_eq!(reader.read().agents[0].standing, expected);
        std::fs::remove_file(path(child)).unwrap();
    }
}

#[test]
fn a_newer_child_turn_supersedes_a_completion_notice() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("sessions")).unwrap();
    let parent = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    let child = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
    let path = |id| root.join(format!("sessions/rollout-example-{id}.jsonl"));
    let mut reader = Transcript::open(root.into(), parent.into(), root, root);
    let mut behind = Behind::new(root.into(), parent.into());
    let spawn = json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"SubAgentActivity","kind":"started","agent_thread_id":child}}});
    let notice = format!(
        "<subagent_notification>{}</subagent_notification>",
        json!({"agent_id":child,"status":{"completed":"Ready"}})
    );
    let message = json!({"timestamp":"2025-01-01T00:00:02Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"text":notice}]}});
    append(&path(parent), &format!("{spawn}\n{message}\n"));
    let meta = json!({"type":"session_meta","payload":{"id":child,"source":{"subagent":{"thread_spawned_from_id":parent}}}});
    append(&path(child), &format!("{meta}\n"));
    for (second, kind, state) in [
        (1, "task_started", Standing::Done),
        (3, "task_started", Standing::Running),
        (4, "task_complete", Standing::Done),
    ] {
        let event = json!({"timestamp":format!("2025-01-01T00:00:0{second}Z"),"type":"event_msg","payload":{"type":kind}});
        append(&path(child), &format!("{event}\n"));
        assert_eq!(reader.read().agents[0].standing, state);
        assert_eq!(behind.follow().running, state == Standing::Running);
    }
}
