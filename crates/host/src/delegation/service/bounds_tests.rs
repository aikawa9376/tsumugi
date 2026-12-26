use serde_json::json;
use tsumugi_model::TriggerMode::{DraftFix, Investigate};

use super::*;

fn bound(mode: TriggerMode) -> Bound {
    Bound {
        issue: "task".into(),
        mode,
    }
}

fn command(name: &str, mut asked: serde_json::Value) -> Command {
    if asked.is_null() {
        asked = json!({});
    }
    asked["op"] = name.into();
    serde_json::from_value(asked.clone()).unwrap_or_else(|error| panic!("{asked}: {error}"))
}

fn start(asked: serde_json::Value) -> protocol::Start {
    serde_json::from_value(asked).unwrap()
}

#[test]
fn a_session_of_a_run_is_refused_whatever_would_deliver_its_work() {
    for mode in [Investigate, DraftFix] {
        for refused in [
            command("merge_worktree", json!({})),
            command("open_pull_request", json!({"title": "t", "body": "b"})),
            command("request_gate", json!({})),
            command("annotate", json!({})),
            command("write_review_guide", json!({})),
            command("write_review_guide", json!({"delete": true})),
            command("cleanup_worktrees", json!({"remove": true})),
            command("create_local_issue", json!({"title": "t", "body": "b"})),
            command("start_local_issue", json!({"issue": "1"})),
            command("bot_chat", json!({"bot": "b", "message": "m"})),
            command("add_resource", json!({"target": "https://example.com"})),
            command("remove_resource", json!({"id": "r"})),
            command("done_local_issue", json!({"issue": "1"})),
            command("ask_opener", json!({"question": "q"})),
            command("connector_scope", json!(null)),
            command("reset_home_chat", json!(null)),
        ] {
            let name = format!("{refused:?}");
            let error = allowed(&bound(mode), false, refused).expect_err(&name);
            assert_eq!(error.code, Code::Refused, "{name}");
        }
        for read in [
            command("context", json!(null)),
            command("merge_worktree", json!({"check": true})),
            command("cleanup_worktrees", json!({})),
            command(
                "report_done",
                json!({"outcome": "succeeded", "summary": "s"}),
            ),
            command("prompted", json!({"cleared": false})),
        ] {
            allowed(&bound(mode), false, read).unwrap();
        }
        // A worker asks the session of the run that opened it.
        allowed(
            &bound(mode),
            true,
            command("ask_opener", json!({"question": "q"})),
        )
        .unwrap();
    }
}

#[test]
fn a_worktree_is_made_only_for_a_draft_and_of_its_own_task() {
    let asked = || {
        command(
            "add_task_repository",
            json!({"repository": "api", "task": "9"}),
        )
    };
    assert!(allowed(&bound(Investigate), false, asked()).is_err());
    let Command::AddTaskRepository(given) = allowed(&bound(DraftFix), false, asked()).unwrap()
    else {
        panic!("another command");
    };
    assert_eq!(given.task.as_deref(), Some("task"));
}

#[test]
fn an_investigation_opens_only_read_only_sessions() {
    let folder = tempfile::tempdir().unwrap();
    let within = |asked| {
        start_within(
            &bound(Investigate),
            folder.path(),
            folder.path(),
            start(asked),
        )
    };
    for asked in [
        json!({"prompt": "p"}),
        json!({"prompt": "p", "permissions": {"profile": "default"}}),
    ] {
        let given = within(asked).unwrap();
        assert_eq!(given.permissions, Some(AgentPermissions::ReadOnly));
    }
}

#[test]
fn a_draft_is_written_only_in_the_runs_own_folder() {
    let folder = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let worktree = folder.path().join("api");
    std::fs::create_dir(&worktree).unwrap();
    let within = |asked| start_within(&bound(DraftFix), folder.path(), folder.path(), start(asked));
    let given = within(json!({"prompt": "p", "dir": worktree})).unwrap();
    assert_eq!(given.permissions, None);
    let read = within(json!({"prompt": "p", "dir": elsewhere.path()})).unwrap();
    assert_eq!(read.permissions, Some(AgentPermissions::ReadOnly));
    // A path that climbs out of the folder is judged by where it leads.
    let climbs = worktree.join("../..");
    let read = within(json!({"prompt": "p", "dir": climbs})).unwrap();
    assert_eq!(read.permissions, Some(AgentPermissions::ReadOnly));
    for refused in [
        json!({"prompt": "p", "worktree": true}),
        json!({"prompt": "p", "resume": "abc"}),
        json!({"prompt": "p", "issue": "1"}),
        json!({"prompt": "p", "bot": "Ops"}),
    ] {
        assert_eq!(within(refused).unwrap_err().code, Code::Refused);
    }
    let mut custom = start(json!({"prompt": "p", "dir": worktree}));
    custom.permissions = Some(AgentPermissions::Custom(Box::new(
        tsumugi_model::CustomPermissions::Codex {
            approval_policy: "never".into(),
            sandbox_mode: "danger-full-access".into(),
        },
    )));
    assert!(start_within(&bound(DraftFix), folder.path(), folder.path(), custom).is_err());
}

#[tokio::test]
async fn a_session_of_a_run_writes_only_to_the_sessions_of_its_run() {
    use super::super::fixtures::{conversation_watch, register, register_under};
    use tsumugi_model::Agent;

    let (dir, context, outside, _) = conversation_watch("review");
    let (leader, worker) = context
        .call({
            let dir = dir.path().to_path_buf();
            move |store| {
                store.create_project("p", "Shop", "")?;
                store.create_bot("b", "p", "Ops", "", None, None)?;
                let source = tsumugi_model::TriggerSource::GithubCheckFailed;
                store.set_trigger(&tsumugi_model::Trigger {
                    enabled: true,
                    ..tsumugi_model::Trigger::new("p", source, "b")
                })?;
                let happened = crate::delegation::store::Happened {
                    source,
                    subject: "o/r#1".into(),
                    url: "https://github.com/o/r/pull/1".into(),
                    events: vec![("check:a:build".into(), "build".into())],
                    repository: None,
                    base: None,
                };
                let events = ["check:a:build".to_owned()];
                let issue = store
                    .queue_trigger_run("p", &happened, &events, ("t", "b".into()), 1)?
                    .unwrap();
                let bound = store.run_joined(Some(&issue), None, None)?.unwrap();
                let leader = register(store, Agent::Codex, "leader", &dir);
                let worker = register_under(store, Some(leader), Agent::Codex, "worker", &dir);
                store.join_run(leader, &bound, true)?;
                store.join_run(worker, &bound, false)?;
                Ok((store.known(leader)?, store.known(worker)?))
            }
        })
        .await
        .unwrap();
    let send = |to: &Session| command("send", json!({"to": to.id.to_string(), "body": "x"}));
    within(&context, &leader, send(&worker)).await.unwrap();
    within(&context, &worker, send(&leader)).await.unwrap();
    assert_eq!(
        within(&context, &worker, send(&outside))
            .await
            .unwrap_err()
            .code,
        Code::Refused
    );
    // Any other session is as free as before.
    within(&context, &outside, send(&leader)).await.unwrap();
    within(&context, &outside, command("merge_worktree", json!({})))
        .await
        .unwrap();
}
