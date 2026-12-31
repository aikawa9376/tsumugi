use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use tsumugi_term::Daemon;

use super::*;
use crate::delegation::protocol::Command;
use crate::delegation::service::fixtures::conversation_watch;
use crate::settings::Settings;
use crate::testing::record;
use tsumugi_model::LocalIssueAction;

#[tokio::test]
async fn research_can_be_saved_as_a_local_issue_in_the_callers_directory_without_starting() {
    let (dir, context, caller, _) = conversation_watch("research");
    let result = create_local_issue(
        &context,
        &caller,
        protocol::CreateLocalIssue {
            title: "Compare Orca".into(),
            body: "Findings and proposed follow-up".into(),
            dir: None,
            priority: None,
            after: Vec::new(),
            project: None,
            bot: None,
        },
    )
    .await
    .unwrap();
    let saved: tsumugi_model::LocalIssue = serde_json::from_value(result).unwrap();
    assert_eq!(
        saved.dir,
        tsumugi_sys::fs::canonicalize(dir.path()).unwrap()
    );
    assert_eq!(saved.title, "Compare Orca");
    assert_eq!(saved.body, "Findings and proposed follow-up");
    assert_eq!(saved.state, tsumugi_model::LocalIssueState::Open);
    assert!(saved.session.is_none());
    assert!(
        context
            .store
            .lock()
            .unwrap()
            .claim_local_issues()
            .unwrap()
            .is_empty()
    );
    assert!(
        Command::CreateLocalIssue(protocol::CreateLocalIssue {
            title: "Follow-up".into(),
            body: String::new(),
            dir: None,
            priority: None,
            after: Vec::new(),
            project: None,
            bot: None,
        })
        .acts()
    );
}

#[tokio::test]
async fn an_agent_keeps_a_resource_in_its_project_and_finds_it_by_loose_words() {
    let (dir, context, caller, _) = conversation_watch("resources");
    std::fs::write(dir.path().join("nginx.conf"), "").unwrap();
    for (target, label) in [
        ("nginx.conf", Some("Web server")),
        ("https://example.com/guide", None),
    ] {
        add_resource(
            &context,
            &caller,
            protocol::AddResource {
                target: target.into(),
                label: label.map(Into::into),
                note: None,
                dir: None,
            },
        )
        .await
        .unwrap();
    }
    let found = resources(
        &context,
        &caller,
        protocol::Resources {
            query: Some("CONF web".into()),
            dir: None,
        },
    )
    .await
    .unwrap();
    let root = tsumugi_sys::fs::canonicalize(dir.path()).unwrap();
    assert_eq!(found["project"], json!(root));
    let kept = found["resources"].as_array().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0]["title"], "Web server");
    assert_eq!(kept[0]["kind"], "path");
    assert_eq!(kept[0]["exists"], true);
    assert_eq!(kept[0]["target"], json!(root.join("nginx.conf")));
}

#[tokio::test]
async fn a_memo_is_listed_among_the_resources_as_one_to_read_and_write_by_its_path() {
    let (dir, context, caller, _) = conversation_watch("resources");
    let memo = dir.path().join("a.memo.md");
    std::fs::write(&memo, "# Plan\n").unwrap();
    for target in [
        memo.to_string_lossy().into_owned(),
        "https://example.com/".into(),
    ] {
        add_resource(
            &context,
            &caller,
            protocol::AddResource {
                target,
                label: None,
                note: None,
                dir: None,
            },
        )
        .await
        .unwrap();
    }

    let found = resources(
        &context,
        &caller,
        protocol::Resources {
            query: None,
            dir: None,
        },
    )
    .await
    .unwrap();

    let kept = found["resources"].as_array().unwrap();
    assert_eq!(kept[0]["memo"], true);
    assert_eq!(kept[1]["memo"], false);
}

#[tokio::test]
async fn a_resource_whose_file_is_gone_is_still_listed_and_said_to_be_missing() {
    let (_dir, context, caller, _) = conversation_watch("resources");
    add_resource(
        &context,
        &caller,
        protocol::AddResource {
            target: "gone.md".into(),
            label: None,
            note: Some("Old design".into()),
            dir: None,
        },
    )
    .await
    .unwrap();
    let found = resources(&context, &caller, protocol::Resources::default())
        .await
        .unwrap();
    assert_eq!(found["resources"][0]["exists"], false);
    assert_eq!(found["resources"][0]["note"], "Old design");
}

#[tokio::test]
async fn an_address_is_kept_as_written_and_never_said_to_be_missing() {
    let (_dir, context, caller, _) = conversation_watch("resources");
    add_resource(
        &context,
        &caller,
        protocol::AddResource {
            target: "https://example.com/a".into(),
            label: None,
            note: None,
            dir: None,
        },
    )
    .await
    .unwrap();
    let found = resources(&context, &caller, protocol::Resources::default())
        .await
        .unwrap();
    assert_eq!(found["resources"][0]["kind"], "address");
    assert_eq!(found["resources"][0]["target"], "https://example.com/a");
    assert_eq!(found["resources"][0]["exists"], Value::Null);
}

#[tokio::test]
async fn a_project_s_resources_stay_out_of_the_sight_of_another_project() {
    let (_dir, context, caller, _) = conversation_watch("resources");
    let other = tempfile::tempdir().unwrap();
    add_resource(
        &context,
        &caller,
        protocol::AddResource {
            target: "https://example.com/a".into(),
            label: None,
            note: None,
            dir: Some(other.path().to_owned()),
        },
    )
    .await
    .unwrap();
    let own = resources(&context, &caller, protocol::Resources::default())
        .await
        .unwrap();
    assert!(own["resources"].as_array().unwrap().is_empty());
    let theirs = resources(
        &context,
        &caller,
        protocol::Resources {
            query: None,
            dir: Some(other.path().to_owned()),
        },
    )
    .await
    .unwrap();
    assert_eq!(theirs["resources"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn keeping_a_resource_acts_for_the_session_and_reading_them_does_not() {
    assert!(
        Command::AddResource(protocol::AddResource {
            target: "https://example.com".into(),
            label: None,
            note: None,
            dir: None,
        })
        .acts()
    );
    assert!(!Command::Resources(protocol::Resources::default()).acts());
}

#[tokio::test]
async fn an_agent_removes_a_resource_by_its_id_and_cannot_remove_one_twice() {
    let (_dir, context, caller, _) = conversation_watch("resources");
    let kept = add_resource(
        &context,
        &caller,
        protocol::AddResource {
            target: "https://example.com/a".into(),
            label: None,
            note: None,
            dir: None,
        },
    )
    .await
    .unwrap();
    let id = kept["id"].as_str().unwrap().to_owned();
    remove_resource(&context, protocol::RemoveResource { id: id.clone() })
        .await
        .unwrap();
    let left = resources(&context, &caller, protocol::Resources::default())
        .await
        .unwrap();
    assert!(left["resources"].as_array().unwrap().is_empty());
    let again = remove_resource(&context, protocol::RemoveResource { id })
        .await
        .unwrap_err();
    assert_eq!(again.code, Code::NotFound);
    assert!(Command::RemoveResource(protocol::RemoveResource { id: "x".into() }).acts());
}

/// A terminal host serving in `dir`, and a terminal running there.
async fn serving(dir: &Path) -> (Daemon, u128) {
    let socket = dir.join("daemon.sock");
    crate::testing::serve_terminal(socket.clone());
    let daemon = Daemon::new(socket);
    for _ in 0..100 {
        if daemon.sessions().await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let terminal = daemon
        .spawn(tsumugi_term::Spawn {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "read answer".into()],
            cwd: dir.into(),
            env: Vec::new(),
            tags: Vec::new(),
            cols: 80,
            rows: 24,
        })
        .await
        .unwrap();
    (daemon, terminal)
}

#[tokio::test]
#[cfg_attr(windows, ignore = "runs its terminal's program with /bin/sh")]
async fn a_session_closing_itself_is_answered_before_it_ends_and_is_recorded_ended() {
    let dir = tempfile::Builder::new()
        .prefix("tsumugi-")
        .tempdir_in(tsumugi_sys::local::temp_dir())
        .unwrap();
    tsumugi_sys::fs::set_mode(dir.path(), 0o700).unwrap();
    let (_state, mut context, caller, _) = conversation_watch("review");
    let (daemon, terminal) = serving(dir.path()).await;
    context.daemon = daemon.clone();
    context
        .store
        .lock()
        .unwrap()
        .attach(caller.id, terminal, None)
        .unwrap();
    let caller = context.store.lock().unwrap().known(caller.id).unwrap();

    close(&context, &caller, protocol::CloseSession::default())
        .await
        .unwrap();

    let runs =
        |sessions: &[tsumugi_term::Session]| sessions.iter().any(|s| s.id == terminal && !s.exited);
    assert!(runs(&daemon.sessions().await.unwrap()));
    let mut ended = false;
    for _ in 0..200 {
        let gone = !runs(&daemon.sessions().await.unwrap());
        if gone
            && context
                .store
                .lock()
                .unwrap()
                .known(caller.id)
                .unwrap()
                .ended
        {
            ended = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(ended, "the session still runs or is not recorded ended");
}

#[tokio::test]
async fn a_session_with_no_terminal_yet_cannot_close_itself() {
    let (_dir, context, caller, _) = conversation_watch("review");

    let refused = close(&context, &caller, protocol::CloseSession::default())
        .await
        .unwrap_err();

    assert_eq!(refused.code, Code::Refused);
}

#[test]
fn a_codex_subagent_cannot_close_its_session() {
    assert!(Command::Close(protocol::CloseSession::default()).acts());
}

fn renaming(name: &str) -> protocol::Rename {
    protocol::Rename { name: name.into() }
}

#[tokio::test]
async fn a_session_is_not_renamed_by_its_agent_while_renaming_is_switched_off() {
    let (_dir, mut context, caller, _) = conversation_watch("review");
    context.settings = Arc::new(|| Ok(Settings::parse("rename_sessions = false\n").unwrap()));

    let refused = rename(&context, &caller, renaming("レビュー"))
        .await
        .unwrap_err();

    assert_eq!(refused.code, Code::Refused);
    assert!(refused.message.contains("keep"), "{}", refused.message);
}

#[tokio::test]
async fn a_name_a_person_gave_is_not_changed_by_the_session_s_agent() {
    let (_dir, context, mut caller, _) = conversation_watch("review");
    caller.name_given = true;

    let refused = rename(&context, &caller, renaming("レビュー"))
        .await
        .unwrap_err();

    assert_eq!(refused.code, Code::Refused);
    assert!(refused.message.contains("review"), "{}", refused.message);
}

#[tokio::test]
async fn a_name_without_letters_or_digits_is_refused() {
    let (_dir, context, caller, _) = conversation_watch("review");

    let refused = rename(&context, &caller, renaming(" ！？ "))
        .await
        .unwrap_err();

    assert_eq!(refused.code, Code::Invalid);
}

fn tasks(ops: Value) -> protocol::TimelineTasks {
    serde_json::from_value(serde_json::json!({ "ops": ops })).unwrap()
}

#[tokio::test]
async fn a_timeline_call_is_journaled_and_answered_with_the_trees() {
    let (_dir, context, caller, _) = conversation_watch("review");

    let answer = record_timeline(
        &context,
        &caller,
        tasks(json!([
            {"op": "add", "id": "goal", "title": "Review"},
            {"op": "add", "id": "a", "parent": "goal", "title": "Read", "status": "completed"},
            {"op": "add", "id": "b", "parent": "goal", "title": "Write"},
        ])),
    )
    .await
    .unwrap();

    let text = answer.as_str().unwrap();
    assert!(text.contains("50.00% completed"), "{text}");
    let kept = context
        .store
        .lock()
        .unwrap()
        .timeline_of(&caller.code)
        .unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].ops.len(), 3);
}

#[tokio::test]
async fn the_last_note_of_a_timeline_call_becomes_the_line_of_the_callers_worktree() {
    let (dir, context, caller, _) = conversation_watch("review");

    record_timeline(
        &context,
        &caller,
        tasks(json!([
            {"op": "add", "id": "a", "title": "Read", "note": "first"},
            {"op": "add", "id": "b", "title": "Write", "note": "  tests are red\nmore"},
            {"op": "add", "id": "c", "title": "Ship"},
        ])),
    )
    .await
    .unwrap();
    record_timeline(
        &context,
        &caller,
        tasks(json!([{"op": "update", "id": "c", "status": "in_progress"}])),
    )
    .await
    .unwrap();

    let kept = context.store.lock().unwrap().checkpoints().unwrap();
    let [said] = &kept[..] else {
        panic!("one checkpoint: {kept:?}")
    };
    assert_eq!(
        said.worktree,
        tsumugi_sys::fs::canonicalize(dir.path()).unwrap()
    );
    assert_eq!(said.noted, "tests are red");
    assert_eq!(said.comment, "");
}

#[tokio::test]
async fn a_refused_timeline_note_never_reaches_the_checkpoint() {
    let (_dir, context, caller, _) = conversation_watch("review");
    record_timeline(
        &context,
        &caller,
        tasks(json!([
            {"op": "add", "id": "a", "title": "Read", "note": "accepted"},
            {"op": "add", "id": "a", "title": "Duplicate", "note": "refused"}
        ])),
    )
    .await
    .unwrap();
    let kept = context.store.lock().unwrap().checkpoints().unwrap();
    assert_eq!(kept[0].noted, "accepted");
}

fn checkpoint(words: Value) -> protocol::WorktreeCheckpoint {
    serde_json::from_value(words).unwrap()
}

#[tokio::test]
async fn an_agent_says_how_its_worktree_stands_and_reads_it_back_without_changing_it() {
    let (dir, context, caller, _) = conversation_watch("review");
    let worktree = tsumugi_sys::fs::canonicalize(dir.path()).unwrap();

    let said = worktree_checkpoint(
        &context,
        &caller,
        checkpoint(json!({"comment": "tests are red\nmore", "status": "review"})),
    )
    .await
    .unwrap();
    assert_eq!(said["line"], "In review · tests are red");

    let read = worktree_checkpoint(&context, &caller, checkpoint(json!({})))
        .await
        .unwrap();
    assert_eq!(read["line"], "In review · tests are red");
    let kept = context.store.lock().unwrap().checkpoints().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].worktree, worktree);

    let cleared = worktree_checkpoint(
        &context,
        &caller,
        checkpoint(json!({"clear_comment": true, "clear_status": true})),
    )
    .await
    .unwrap();
    assert_eq!(cleared["line"], "");
}

#[tokio::test]
async fn a_checkpoint_with_a_status_nobody_knows_or_no_directory_is_refused() {
    let (dir, context, caller, _) = conversation_watch("review");
    let refused = worktree_checkpoint(&context, &caller, checkpoint(json!({"status": "blocked"})))
        .await
        .unwrap_err();
    assert_eq!(refused.code, Code::Invalid);
    let gone = dir.path().join("gone");
    let refused = worktree_checkpoint(
        &context,
        &caller,
        checkpoint(json!({"comment": "x", "dir": gone})),
    )
    .await
    .unwrap_err();
    assert_eq!(refused.code, Code::Invalid);
    assert!(
        context
            .store
            .lock()
            .unwrap()
            .checkpoints()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_timeline_call_says_which_changes_it_could_not_make() {
    let (_dir, context, caller, _) = conversation_watch("review");

    let answer = record_timeline(
        &context,
        &caller,
        tasks(json!([
            {"op": "add", "id": "goal", "title": "Review"},
            {"op": "update", "id": "ghost", "status": "completed"},
        ])),
    )
    .await
    .unwrap();

    let text = answer.as_str().unwrap();
    assert!(text.contains("Not made:\nghost: no such task"), "{text}");
}

#[tokio::test]
async fn a_timeline_call_that_makes_no_change_is_refused_and_not_journaled() {
    let (_dir, context, caller, _) = conversation_watch("review");

    let refused = record_timeline(
        &context,
        &caller,
        tasks(json!([{"op": "remove", "id": "ghost"}])),
    )
    .await
    .unwrap_err();

    assert_eq!(refused.code, Code::Invalid);
    assert!(refused.message.contains("ghost"), "{}", refused.message);
    let kept = context
        .store
        .lock()
        .unwrap()
        .timeline_of(&caller.code)
        .unwrap();
    assert!(kept.is_empty());
}

fn note_of(answer: Value) -> Option<String> {
    answer["note"].as_str().map(String::from)
}

#[tokio::test]
async fn after_a_clear_the_agent_is_asked_to_name_its_session_for_the_work_that_follows() {
    let (_dir, context, caller, _) = conversation_watch("review");

    let note = note_of(prompted(&context, &caller, true).await.unwrap()).unwrap();

    assert!(note.contains("`review`"), "{note}");
    assert!(note.contains("cleared"), "{note}");
    assert!(note.contains("call `rename_session`"), "{note}");
}

#[tokio::test]
async fn at_each_prompt_the_agent_keeps_the_name_unless_the_work_turned() {
    let (_dir, context, caller, _) = conversation_watch("review");

    let note = note_of(prompted(&context, &caller, false).await.unwrap()).unwrap();

    assert!(note.contains("`review`"), "{note}");
    assert!(note.contains("`rename_session`"), "{note}");
    assert!(note.contains("keep the name"), "{note}");
}

#[tokio::test]
async fn a_clear_hands_a_name_the_user_gave_back_to_the_agent() {
    let (_dir, context, mut caller, _) = conversation_watch("review");
    context
        .store
        .lock()
        .unwrap()
        .rename(caller.id, "review", true)
        .unwrap();
    caller.name_given = true;

    let note = note_of(prompted(&context, &caller, true).await.unwrap()).unwrap();

    assert!(note.contains("call `rename_session`"), "{note}");
    let kept = context.store.lock().unwrap().known(caller.id).unwrap();
    assert!(!kept.name_given);
}

#[tokio::test]
async fn a_session_whose_name_its_agent_may_not_change_is_not_asked_to_name_it() {
    let (_dir, mut context, mut caller, _) = conversation_watch("review");
    caller.name_given = true;
    let note = note_of(prompted(&context, &caller, false).await.unwrap()).unwrap();
    assert!(!note.contains("`rename_session`"), "{note}");

    caller.name_given = false;
    context.settings = Arc::new(|| Ok(Settings::parse("rename_sessions = false\n").unwrap()));
    let note = note_of(prompted(&context, &caller, false).await.unwrap()).unwrap();
    assert!(!note.contains("`rename_session`"), "{note}");
}

#[tokio::test]
async fn at_each_prompt_a_session_with_nothing_on_its_timeline_is_reminded_to_record_its_plan() {
    let (_dir, context, mut caller, _) = conversation_watch("review");
    caller.name_given = true;

    let note = note_of(prompted(&context, &caller, false).await.unwrap()).unwrap();

    assert!(note.contains("`timeline_tasks`"), "{note}");
}

#[tokio::test]
async fn once_its_agent_has_recorded_a_timeline_a_prompt_no_longer_reminds_it() {
    let (_dir, context, mut caller, _) = conversation_watch("review");
    record_timeline(
        &context,
        &caller,
        tasks(json!([{"op": "add", "id": "goal", "title": "Review"}])),
    )
    .await
    .unwrap();

    let note = note_of(prompted(&context, &caller, false).await.unwrap()).unwrap();
    assert!(!note.contains("`timeline_tasks`"), "{note}");

    caller.name_given = true;
    assert_eq!(
        note_of(prompted(&context, &caller, false).await.unwrap()),
        None
    );
}

#[tokio::test]
async fn a_start_while_sessions_opening_sessions_is_switched_off_is_refused_and_leaves_nothing() {
    let (dir, mut context, caller, _) = conversation_watch("review");
    let worktrees = dir.path().join("repo");
    std::fs::create_dir(&worktrees).unwrap();
    context.settings = Arc::new(|| Ok(Settings::parse("[delegation]\nenabled = false\n").unwrap()));
    let request = serde_json::from_value(serde_json::json!({
        "prompt": "review the change",
        "dir": worktrees,
        "worktree": true,
    }))
    .unwrap();

    let refused = start(&context, &caller, request).await.unwrap_err();

    assert_eq!(refused.code, Code::Refused);
    assert!(
        refused.message.contains("carry on yourself"),
        "{}",
        refused.message
    );
    assert!(
        refused.message.contains("ask the user"),
        "{}",
        refused.message
    );
    let sessions = context.call(|store| store.sessions()).await.unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(std::fs::read_dir(&worktrees).unwrap().count(), 0);
}

#[tokio::test]
async fn sessions_are_listed_with_their_codes_and_the_code_of_the_one_that_opened_them() {
    let opener = record("opener").build();
    let opened = record("opened").parent(opener.id).build();
    let listed = listed(
        vec![opener.clone(), opened.clone()],
        &protocol::Sessions::default(),
    )
    .await
    .unwrap();

    assert_eq!(listed[0]["code"], opener.code.as_str());
    assert_eq!(listed[1]["code"], opened.code.as_str());
    assert_eq!(listed[1]["opened_by"]["code"], opener.code.as_str());
}

#[tokio::test]
async fn a_session_asleep_is_listed_as_asleep_and_one_that_exited_or_ended_is_not_listed() {
    let mut asleep = record("asleep").ended().build();
    asleep.rest = Some(tsumugi_model::Rest::Hibernated);
    let mut exited = record("exited").ended().build();
    exited.rest = Some(tsumugi_model::Rest::Exited);
    let ended = record("ended").ended().build();
    let running = record("running").build();

    let listed = listed(
        vec![asleep.clone(), exited, ended, running.clone()],
        &protocol::Sessions::default(),
    )
    .await
    .unwrap();

    assert_eq!(listed.as_array().unwrap().len(), 2);
    assert_eq!(listed[0]["code"], asleep.code.as_str());
    assert_eq!(listed[0]["asleep"], true);
    assert_eq!(listed[1]["code"], running.code.as_str());
    assert!(listed[1].get("asleep").is_none());
}

async fn saved(context: &Context, caller: &Session, title: &str, dir: &Path) -> String {
    saved_ordered(context, caller, title, dir, None, &[]).await
}

async fn saved_ordered(
    context: &Context,
    caller: &Session,
    title: &str,
    dir: &Path,
    priority: Option<tsumugi_model::Priority>,
    after: &[&str],
) -> String {
    let result = create_local_issue(
        context,
        caller,
        protocol::CreateLocalIssue {
            title: title.into(),
            body: format!("About {title}"),
            dir: Some(dir.into()),
            priority,
            after: after.iter().map(|s| (*s).into()).collect(),
            project: None,
            bot: None,
        },
    )
    .await
    .unwrap();
    serde_json::from_value::<tsumugi_model::LocalIssue>(result)
        .unwrap()
        .id
}

fn read_issue(issue: &str) -> protocol::ReadLocalIssue {
    serde_json::from_value(json!({"issue":issue})).unwrap()
}

fn named(issue: &str) -> protocol::LocalIssueName {
    protocol::LocalIssueName {
        issue: issue.into(),
    }
}

#[tokio::test]
async fn local_issues_list_summaries_with_dependencies_and_linked_pulls() {
    use tsumugi_model::github::{LinkedPull, PullKey};

    let (dir, context, caller, _) = conversation_watch("summary");
    let id = saved(&context, &caller, "first", dir.path()).await;
    let pull = LinkedPull {
        key: PullKey {
            repository: "org/repo".into(),
            number: 17,
        },
        title: "Review this".into(),
        url: "https://github.com/org/repo/pull/17".into(),
        stage: None,
        stale: false,
    };
    context
        .store
        .lock()
        .unwrap()
        .keep_linked_pull(&id, dir.path(), "topic", "head", &pull)
        .unwrap();
    let listed = local_issues(&context, &caller, Default::default())
        .await
        .unwrap();
    let summary = &listed["issues"][0];
    let read = local_issue(&context, None, read_issue("1")).await.unwrap();
    let detail = &read["issue"];
    assert_eq!(detail["body"], "About first");
    assert_eq!(summary["linked_pulls"], json!([pull]));
    for key in [
        "number",
        "id",
        "title",
        "state",
        "priority",
        "dir",
        "after",
        "waiting_on",
    ] {
        assert_eq!(summary.get(key), Some(&detail[key]), "{key}");
    }
    for key in [
        "body",
        "session",
        "error",
        "schedule",
        "attempts",
        "project",
        "bot",
        "requester",
        "hidden",
    ] {
        assert!(summary.get(key).is_none(), "{key}");
        assert!(detail.get(key).is_some(), "{key}");
    }
}

#[tokio::test]
async fn an_agent_lists_the_environments_issues_by_state_and_reads_one_by_number() {
    let (dir, context, caller, _) = conversation_watch("listing");
    saved(&context, &caller, "first", dir.path()).await;
    let second = saved(&context, &caller, "second", dir.path()).await;
    change_local_issue(&context, &caller, LocalIssueAction::Close, named(&second))
        .await
        .unwrap();
    let all = local_issues(&context, &caller, protocol::LocalIssues::default())
        .await
        .unwrap();
    assert_eq!(all["issues"].as_array().unwrap().len(), 2);
    for issue in all["issues"].as_array().unwrap() {
        assert!(issue.get("body").is_none());
    }
    let closed = local_issues(
        &context,
        &caller,
        protocol::LocalIssues {
            state: Some("closed".into()),
            dir: Some(dir.path().into()),
            project: None,
            hidden: false,
            all_projects: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(closed["issues"][0]["title"], "second");
    assert_eq!(closed["issues"][0]["number"], 2);
    let elsewhere = local_issues(
        &context,
        &caller,
        protocol::LocalIssues {
            state: None,
            dir: Some(dir.path().join("nowhere")),
            project: None,
            hidden: false,
            all_projects: false,
        },
    )
    .await
    .unwrap();
    assert!(elsewhere["issues"].as_array().unwrap().is_empty());
    let bad = local_issues(
        &context,
        &caller,
        protocol::LocalIssues {
            state: Some("stuck".into()),
            dir: None,
            project: None,
            hidden: false,
            all_projects: false,
        },
    )
    .await
    .unwrap_err();
    assert_eq!(bad.code, Code::Invalid);
    let read = local_issue(&context, None, read_issue("1")).await.unwrap();
    assert_eq!(read["issue"]["body"], "About first");
}

#[tokio::test]
async fn an_agent_saves_issues_with_a_priority_and_lists_them_in_the_order_to_work_them() {
    use tsumugi_model::Priority;
    let (dir, context, caller, _) = conversation_watch("ordering");
    saved(&context, &caller, "first", dir.path()).await;
    saved_ordered(
        &context,
        &caller,
        "later",
        dir.path(),
        Some(Priority::Low),
        &[],
    )
    .await;
    saved_ordered(
        &context,
        &caller,
        "urgent",
        dir.path(),
        Some(Priority::High),
        &["1"],
    )
    .await;

    let listed = local_issues(&context, &caller, protocol::LocalIssues::default())
        .await
        .unwrap();
    let numbers: Vec<_> = listed["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["number"].as_u64().unwrap())
        .collect();
    assert_eq!(numbers, [3, 1, 2]);
    let urgent = &listed["issues"][0];
    assert_eq!(urgent["priority"], "high");
    assert_eq!(urgent["after"], json!([1]));
    assert_eq!(urgent["waiting_on"], json!([1]));

    change_local_issue(&context, &caller, LocalIssueAction::Close, named("1"))
        .await
        .unwrap();
    let read = local_issue(&context, None, read_issue("3")).await.unwrap();
    assert_eq!(read["issue"]["after"], json!([1]));
    assert_eq!(read["issue"]["waiting_on"], json!([]));
}

#[tokio::test]
async fn an_agent_changes_the_order_of_an_issue_but_a_loop_is_refused() {
    use tsumugi_model::Priority;
    let (dir, context, caller, _) = conversation_watch("reordering");
    saved(&context, &caller, "one", dir.path()).await;
    saved_ordered(&context, &caller, "two", dir.path(), None, &["1"]).await;
    let order = |issue: &str, priority, after: Option<Vec<String>>| {
        let context = context.clone();
        let asked = protocol::OrderLocalIssue {
            issue: issue.into(),
            priority,
            after,
        };
        let caller = caller.clone();
        async move { order_local_issue(&context, &caller, asked).await }
    };

    let moved = order("1", Some(Priority::Low), None).await.unwrap();
    assert_eq!(moved["issue"]["priority"], "low");
    let freed = order("2", None, Some(Vec::new())).await.unwrap();
    assert_eq!(freed["issue"]["after"], json!([]));
    order("2", None, Some(vec!["1".into()])).await.unwrap();
    let looped = order("1", None, Some(vec!["2".into()])).await.unwrap_err();
    assert_eq!(looped.code, Code::Invalid);
    assert_eq!(
        order("1", None, None).await.unwrap_err().code,
        Code::Invalid
    );
    assert!(
        Command::OrderLocalIssue(protocol::OrderLocalIssue {
            issue: "1".into(),
            priority: None,
            after: None,
        })
        .acts()
    );
}

#[tokio::test]
async fn closing_marking_done_reopening_and_cancelling_an_issue_leaves_it_out_of_the_queue() {
    use LocalIssueAction as Action;
    let (dir, context, caller, _) = conversation_watch("closing");
    let id = saved(&context, &caller, "kept", dir.path()).await;
    let state = |done: Value| done["issue"]["state"].as_str().unwrap().to_owned();
    let act = |action, issue: String| {
        let context = context.clone();
        let caller = caller.clone();
        async move { change_local_issue(&context, &caller, action, named(&issue)).await }
    };
    assert_eq!(
        state(act(Action::Close, id.clone()).await.unwrap()),
        "closed"
    );
    assert_eq!(
        state(act(Action::Reopen, id.clone()).await.unwrap()),
        "open"
    );
    assert_eq!(state(act(Action::Done, id.clone()).await.unwrap()), "done");
    assert_eq!(
        act(Action::Done, id.clone()).await.unwrap_err().code,
        Code::Refused,
        "a done issue is not marked again"
    );
    assert_eq!(
        act(Action::Close, id.clone()).await.unwrap_err().code,
        Code::Refused,
        "a done issue is reopened, not closed"
    );
    assert_eq!(
        state(act(Action::Reopen, id.clone()).await.unwrap()),
        "open"
    );
    assert_eq!(
        state(act(Action::Cancel, id.clone()).await.unwrap()),
        "cancelled"
    );
    assert_eq!(
        // Not a hex digit, so no random issue id can start with it.
        act(Action::Close, "zz".into()).await.unwrap_err().code,
        Code::NotFound
    );
    act(Action::Reopen, id.clone()).await.unwrap();
    for action in [Action::Start, Action::Retry, Action::Delete] {
        let error = act(action, id.clone()).await.unwrap_err();
        assert_eq!(error.code, Code::Refused, "{}", action.word());
    }
    assert_eq!(
        state(local_issue(&context, None, read_issue(&id)).await.unwrap()),
        "open"
    );
    assert!(
        context
            .store
            .lock()
            .unwrap()
            .claim_local_issues()
            .unwrap()
            .is_empty()
    );
    for command in [
        Command::CloseLocalIssue(named("1")),
        Command::DoneLocalIssue(named("1")),
        Command::HideLocalIssue(named("1")),
        Command::UnhideLocalIssue(named("1")),
        Command::ReopenLocalIssue(named("1")),
        Command::CancelLocalIssue(named("1")),
    ] {
        assert!(command.acts());
    }
    assert!(!Command::LocalIssues(Default::default()).acts());
    assert!(!Command::ReadLocalIssue(read_issue("1")).acts());
}

#[tokio::test]
async fn an_agent_takes_an_issue_off_the_lists_and_lists_those_taken_off_apart() {
    use LocalIssueAction as Action;
    let (dir, context, caller, _) = conversation_watch("hiding");
    let id = saved(&context, &caller, "kept", dir.path()).await;
    let ask = |hidden: bool| {
        let (context, caller) = (context.clone(), caller.clone());
        async move {
            local_issues(
                &context,
                &caller,
                protocol::LocalIssues {
                    hidden,
                    ..Default::default()
                },
            )
            .await
            .unwrap()["issues"]
                .as_array()
                .unwrap()
                .len()
        }
    };
    assert_eq!((ask(false).await, ask(true).await), (1, 0));
    let off = change_local_issue(&context, &caller, Action::Hide, named(&id))
        .await
        .unwrap();
    assert_eq!(off["issue"]["hidden"], true);
    assert!(
        off["issue"].get("body").is_none(),
        "the asker is not told the request it can read"
    );
    assert_eq!(off["issue"]["state"], "open", "only the flag changes");
    assert_eq!((ask(false).await, ask(true).await), (0, 1));
    change_local_issue(&context, &caller, Action::Unhide, named(&id))
        .await
        .unwrap();
    assert_eq!((ask(false).await, ask(true).await), (1, 0));
    // An issue at work is not taken off.
    {
        let mut store = context.store.lock().unwrap();
        store.start_local_issue(&id).unwrap();
        store.claim_local_issues().unwrap();
    }
    let error = change_local_issue(&context, &caller, Action::Hide, named(&id))
        .await
        .unwrap_err();
    assert_eq!(error.code, Code::Refused);
}

#[tokio::test]
async fn an_issue_at_work_is_neither_closed_nor_marked_done_by_an_agent() {
    let (dir, context, caller, _) = conversation_watch("busy");
    let id = saved(&context, &caller, "busy", dir.path()).await;
    {
        let mut store = context.store.lock().unwrap();
        store.start_local_issue(&id).unwrap();
        store.claim_local_issues().unwrap();
    }
    for action in [LocalIssueAction::Close, LocalIssueAction::Done] {
        let error = change_local_issue(&context, &caller, action, named("1"))
            .await
            .unwrap_err();
        assert_eq!(error.code, Code::Refused, "{}", action.word());
    }
}

/// A session `caller` opened and supervises.
async fn worker_of(context: &Context, caller: &Session) -> Session {
    let (opener, worker) = (caller.id, "worker");
    context
        .call(move |store| {
            let (id, _) = store.register(crate::delegation::store::NewSession {
                parent: Some(opener),
                agent: tsumugi_model::Agent::Claude,
                profile: tsumugi_model::profile::ProfileId::builtin(tsumugi_model::Agent::Claude),
                home: None,
                name: worker.into(),
                cwd: "/repo".into(),
                launch: Settings::default(),
                model: None,
                permissions: Default::default(),
                started_ms: 1,
                name_given: false,
                code: None,
            })?;
            store.supervise(id)?;
            store.known(id)
        })
        .await
        .unwrap()
}

fn done(outcome: protocol::Outcome, summary: &str) -> protocol::ReportDone {
    protocol::ReportDone {
        outcome,
        summary: summary.into(),
        files: vec!["src/lib.rs".into()],
    }
}

#[test]
fn reporting_and_waiting_act_for_the_session() {
    assert!(Command::ReportDone(done(protocol::Outcome::Succeeded, "done")).acts());
    assert!(Command::Wait(protocol::Wait::default()).acts());
}

#[tokio::test]
async fn a_worker_reports_done_to_the_session_that_opened_it() {
    let (_dir, context, supervisor, _) = conversation_watch("lead");
    let worker = worker_of(&context, &supervisor).await;

    report_done(
        &context,
        &worker,
        done(protocol::Outcome::Succeeded, "Fixed it"),
    )
    .await
    .unwrap();

    let heard = context
        .call(move |store| store.next_undelivered(supervisor.id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(heard.sender, Some(worker.id));
    assert!(heard.body.contains("outcome: succeeded"), "{}", heard.body);
}

#[tokio::test]
async fn a_second_report_is_refused_and_tells_the_opener_nothing_more() {
    let (_dir, context, supervisor, _) = conversation_watch("lead");
    let worker = worker_of(&context, &supervisor).await;
    report_done(&context, &worker, done(protocol::Outcome::Failed, "stuck"))
        .await
        .unwrap();

    let refused = report_done(&context, &worker, done(protocol::Outcome::Succeeded, "ok"))
        .await
        .unwrap_err();

    assert_eq!(refused.code, Code::Refused);
    let count = context
        .call(move |store| Ok(store.messages_of(supervisor.id)?.len()))
        .await
        .unwrap();
    assert_eq!(count, 1);
}

/// What the timeline of `session` stands as, by the journal.
async fn timeline_of(context: &Context, session: &Session) -> tsumugi_model::timeline::Timeline {
    let code = session.code.clone();
    let entries = context
        .call(move |store| store.timeline_of(&code))
        .await
        .unwrap();
    tsumugi_model::timeline::Timeline::replay(&entries)
}

async fn journal(context: &Context, session: &Session, ops: Value) {
    record_timeline(context, session, tasks(ops)).await.unwrap();
}

/// Journal what Tsumugi followed of an agent's own plan: the tool refuses
/// these ids to the agent.
async fn followed(context: &Context, session: &Session, ops: Value) {
    let (code, ops) = (session.code.clone(), tasks(ops).ops);
    context
        .call(move |store| {
            store.record_timeline(
                &code,
                &tsumugi_model::timeline::Entry {
                    order: None,
                    at_ms: crate::delegation::now_ms(),
                    ops,
                },
            )
        })
        .await
        .unwrap();
}

fn unfinished() -> Value {
    json!([
        {"op": "add", "id": "goal", "title": "Fix"},
        {"op": "add", "id": "a", "parent": "goal", "title": "Read", "status": "completed"},
        {"op": "add", "id": "b", "parent": "goal", "title": "Write", "status": "in_progress"},
        {"op": "add", "id": "c", "parent": "goal", "title": "Test"},
    ])
}

#[tokio::test]
async fn a_report_that_succeeded_completes_the_timeline_and_notes_the_top_task() {
    let (_dir, context, supervisor, _) = conversation_watch("lead");
    let worker = worker_of(&context, &supervisor).await;
    journal(&context, &worker, unfinished()).await;

    report_done(
        &context,
        &worker,
        done(protocol::Outcome::Succeeded, "Fixed it"),
    )
    .await
    .unwrap();

    let timeline = timeline_of(&context, &worker).await;
    for id in ["goal", "a", "b", "c"] {
        assert_eq!(
            timeline.status_of(id),
            Some(tsumugi_model::timeline::Status::Completed),
            "{id}"
        );
    }
    assert_eq!(
        timeline.task("goal").unwrap().note.as_deref(),
        Some("Fixed it")
    );
}

#[tokio::test]
async fn a_report_that_failed_blocks_what_was_in_progress_and_leaves_what_was_not_started() {
    let (_dir, context, supervisor, _) = conversation_watch("lead");
    let worker = worker_of(&context, &supervisor).await;
    journal(&context, &worker, unfinished()).await;

    report_done(&context, &worker, done(protocol::Outcome::Failed, "Stuck"))
        .await
        .unwrap();

    use tsumugi_model::timeline::Status;
    let timeline = timeline_of(&context, &worker).await;
    assert_eq!(timeline.status_of("b"), Some(Status::Blocked));
    assert_eq!(timeline.task("b").unwrap().note.as_deref(), Some("Stuck"));
    assert_eq!(timeline.status_of("c"), Some(Status::Pending));
    assert_eq!(timeline.status_of("a"), Some(Status::Completed));
    assert_eq!(
        timeline.task("goal").unwrap().note.as_deref(),
        Some("Stuck")
    );
}

#[tokio::test]
async fn a_report_that_is_refused_leaves_the_timeline_as_it_was() {
    let (_dir, context, supervisor, _) = conversation_watch("lead");
    let worker = worker_of(&context, &supervisor).await;
    journal(&context, &worker, unfinished()).await;
    report_done(&context, &worker, done(protocol::Outcome::Failed, "Stuck"))
        .await
        .unwrap();
    let before = timeline_of(&context, &worker).await;

    let refused = report_done(&context, &worker, done(protocol::Outcome::Succeeded, "ok"))
        .await
        .unwrap_err();
    let nobody = report_done(
        &context,
        &supervisor,
        done(protocol::Outcome::Succeeded, "ok"),
    )
    .await
    .unwrap_err();

    assert_eq!(refused.code, Code::Refused);
    assert_eq!(nobody.code, Code::Refused);
    assert_eq!(timeline_of(&context, &worker).await, before);
    assert_eq!(timeline_of(&context, &supervisor).await.tasks(), &[]);
}

#[tokio::test]
async fn a_report_with_nothing_unfinished_adds_nothing_to_the_journal() {
    let (_dir, context, supervisor, _) = conversation_watch("lead");
    let worker = worker_of(&context, &supervisor).await;
    journal(
        &context,
        &worker,
        json!([{"op": "add", "id": "goal", "title": "Fix", "status": "completed"}]),
    )
    .await;

    report_done(&context, &worker, done(protocol::Outcome::Succeeded, "ok"))
        .await
        .unwrap();

    let code = worker.code.clone();
    let entries = context
        .call(move |store| store.timeline_of(&code))
        .await
        .unwrap();
    assert_eq!(entries.len(), 1);
}

#[tokio::test]
async fn a_prompt_reminds_a_timeline_whose_tasks_were_all_removed_and_not_one_that_holds_a_mirror()
{
    let (_dir, context, caller, _) = conversation_watch("review");
    followed(
        &context,
        &caller,
        json!([{"op": "add", "id": "mirror:plan", "title": "Plan"}]),
    )
    .await;
    let note = note_of(prompted(&context, &caller, false).await.unwrap());
    assert!(!note.unwrap_or_default().contains("`timeline_tasks`"));

    followed(
        &context,
        &caller,
        json!([{"op": "remove", "id": "mirror:plan"}]),
    )
    .await;
    let note = note_of(prompted(&context, &caller, false).await.unwrap()).unwrap();
    assert!(note.contains("`timeline_tasks`"), "{note}");
}

#[tokio::test]
async fn a_report_settles_a_followed_tree_like_any_other() {
    let (_dir, context, supervisor, _) = conversation_watch("lead");
    let worker = worker_of(&context, &supervisor).await;
    followed(
        &context,
        &worker,
        json!([
            {"op": "add", "id": "mirror:plan", "title": "Plan"},
            {"op": "add", "id": "mirror:1", "parent": "mirror:plan", "title": "Step", "status": "in_progress"},
        ]),
    )
    .await;

    report_done(
        &context,
        &worker,
        done(protocol::Outcome::Succeeded, "Done"),
    )
    .await
    .unwrap();

    let timeline = timeline_of(&context, &worker).await;
    assert_eq!(
        timeline.status_of("mirror:1"),
        Some(tsumugi_model::timeline::Status::Completed)
    );
    assert_eq!(
        timeline.task("mirror:plan").unwrap().note.as_deref(),
        Some("Done")
    );
}

fn question(text: &str, options: &[&str]) -> protocol::AskOpener {
    protocol::AskOpener {
        question: text.into(),
        options: options.iter().map(|option| (*option).into()).collect(),
    }
}

#[test]
fn asking_the_opener_acts_for_the_session() {
    assert!(Command::AskOpener(question("Which?", &[])).acts());
}

#[tokio::test]
async fn a_worker_s_question_reaches_its_supervisor_and_the_reply_reaches_the_worker_waiting() {
    let (_dir, context, supervisor, _) = conversation_watch("lead");
    let worker = worker_of(&context, &supervisor).await;

    let answered = ask_opener(&context, &worker, question("Which?", &["a", "b"]))
        .await
        .unwrap();

    assert_eq!(answered["to"], supervisor.code.to_string());
    let heard = context
        .call(move |store| store.next_undelivered(supervisor.id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(heard.sender, Some(worker.id));
    assert!(
        heard.body.starts_with("worker_question\n"),
        "{}",
        heard.body
    );
    assert!(heard.body.contains("- a\n- b"), "{}", heard.body);
    let (supervisor_id, worker_id) = (supervisor.id, worker.id);
    context
        .call(move |store| store.send(supervisor_id, worker_id, "Take a").map(|_| ()))
        .await
        .unwrap();
    let waited = wait(
        &context,
        &worker,
        protocol::Wait {
            timeout_seconds: Some(1),
        },
    )
    .await
    .unwrap();
    assert!(
        waited["message"]["content"]
            .as_str()
            .unwrap()
            .ends_with("Take a"),
        "{waited}"
    );
}

#[tokio::test]
async fn asking_the_opener_is_refused_for_a_blank_question_an_unsupervised_session_and_when_it_is_off()
 {
    let (_dir, mut context, supervisor, _) = conversation_watch("lead");
    let worker = worker_of(&context, &supervisor).await;

    let blank = ask_opener(&context, &worker, question(" ", &[]))
        .await
        .unwrap_err();
    let alone = ask_opener(&context, &supervisor, question("Which?", &[]))
        .await
        .unwrap_err();
    with_settings(&mut context, "[delegation]\nask_opener = false\n");
    let off = ask_opener(&context, &worker, question("Which?", &[]))
        .await
        .unwrap_err();

    assert_eq!(blank.code, Code::Invalid);
    assert_eq!(alone.code, Code::Refused);
    assert_eq!(off.code, Code::Refused);
    assert!(off.message.contains("ask the user"), "{}", off.message);
    let count = context
        .call(move |store| Ok(store.messages_of(supervisor.id)?.len()))
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn waiting_answers_with_the_oldest_message_and_takes_it_for_good() {
    let (_dir, context, supervisor, _) = conversation_watch("lead");
    let worker = worker_of(&context, &supervisor).await;
    report_done(
        &context,
        &worker,
        done(protocol::Outcome::Succeeded, "Fixed it"),
    )
    .await
    .unwrap();

    let first = wait(
        &context,
        &supervisor,
        protocol::Wait {
            timeout_seconds: Some(60),
        },
    )
    .await
    .unwrap();
    let again = wait(
        &context,
        &supervisor,
        protocol::Wait {
            timeout_seconds: Some(0),
        },
    )
    .await
    .unwrap();

    assert_eq!(first["timed_out"], false);
    assert_eq!(first["message"]["from"], json!(worker.id));
    assert!(
        first["message"]["content"]
            .as_str()
            .unwrap()
            .contains("Fixed it")
    );
    assert_eq!(again["timed_out"], true);
    assert_eq!(again["message"], Value::Null);
}

#[tokio::test]
async fn a_session_waiting_is_woken_by_a_report_made_meanwhile() {
    let (_dir, context, supervisor, _) =
        super::super::fixtures::watching(Agent::Pi, None, Vec::new());
    let worker = worker_of(&context, &supervisor).await;
    let waiting = {
        let (context, supervisor) = (context.clone(), supervisor.clone());
        tokio::spawn(async move {
            wait(
                &context,
                &supervisor,
                protocol::Wait {
                    timeout_seconds: Some(20),
                },
            )
            .await
        })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;

    report_done(
        &context,
        &worker,
        done(protocol::Outcome::Failed, "no luck"),
    )
    .await
    .unwrap();

    let woken = waiting.await.unwrap().unwrap();
    assert_eq!(woken["timed_out"], false);
    assert!(
        woken["message"]["content"]
            .as_str()
            .unwrap()
            .contains("outcome: failed")
    );
}

#[test]
fn a_worker_is_told_who_supervises_it_and_to_report_when_done() {
    let supervisor = record("lead").build();

    let brief = supervised_prompt("Fix the flaky test", &supervisor, false);

    assert!(brief.starts_with("Fix the flaky test"), "{brief}");
    assert!(brief.contains("report_done"), "{brief}");
    assert!(brief.contains(supervisor.code.as_str()), "{brief}");
    assert!(brief.contains("user"), "{brief}");
}

#[test]
fn a_worker_is_told_what_to_ask_its_supervisor_and_what_the_user_only_while_consulting_is_on() {
    let supervisor = record("lead").build();

    let on = supervised_prompt("Fix the flaky test", &supervisor, true);
    let off = supervised_prompt("Fix the flaky test", &supervisor, false);

    assert!(on.contains("`ask_opener`"), "{on}");
    assert!(on.contains("technical judgment"), "{on}");
    assert!(on.contains("Then end your turn"), "{on}");
    assert!(on.contains("product decision"), "{on}");
    assert!(on.contains("consent to merge into `main`"), "{on}");
    assert!(!off.contains("ask_opener"), "{off}");
}

#[test]
fn a_start_supervises_only_when_asked_to() {
    let start = |value: Value| serde_json::from_value::<protocol::Start>(value).unwrap();

    assert!(!start(json!({"prompt": "go"})).supervised);
    assert!(start(json!({"prompt": "go", "supervised": true})).supervised);
}

/// A session `caller` opened, running in `terminal` and working in `cwd`.
async fn opened_by(
    context: &Context,
    caller: &Session,
    cwd: &Path,
    terminal: Option<u128>,
) -> Session {
    registered(context, Some(caller.id), cwd, terminal).await
}

async fn registered(
    context: &Context,
    parent: Option<tsumugi_model::SessionId>,
    cwd: &Path,
    terminal: Option<u128>,
) -> Session {
    let cwd = cwd.to_path_buf();
    context
        .call(move |store| {
            let (id, _) = store.register(crate::delegation::store::NewSession {
                parent,
                agent: tsumugi_model::Agent::Claude,
                profile: tsumugi_model::profile::ProfileId::builtin(tsumugi_model::Agent::Claude),
                home: None,
                name: "child".into(),
                cwd,
                launch: Settings::default(),
                model: None,
                permissions: Default::default(),
                started_ms: 1,
                name_given: false,
                code: None,
            })?;
            if let Some(terminal) = terminal {
                store.attach(id, terminal, None)?;
            }
            store.known(id)
        })
        .await
        .unwrap()
}

fn target(session: &Session) -> protocol::CloseSession {
    protocol::CloseSession {
        target: Some(session.code.to_string()),
        force: false,
    }
}

fn private_dir() -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("tsumugi-")
        .tempdir_in(tsumugi_sys::local::temp_dir())
        .unwrap();
    tsumugi_sys::fs::set_mode(dir.path(), 0o700).unwrap();
    dir
}

async fn runs(daemon: &Daemon, terminal: u128) -> bool {
    daemon
        .sessions()
        .await
        .unwrap()
        .iter()
        .any(|s| s.id == terminal && !s.exited)
}

#[tokio::test]
#[cfg_attr(windows, ignore = "runs its terminal's program with /bin/sh")]
async fn a_session_ends_a_session_it_opened_and_leaves_a_note_the_user_reads_in_both() {
    let dir = private_dir();
    let (_state, mut context, caller, _) = conversation_watch("lead");
    let (daemon, terminal) = serving(dir.path()).await;
    context.daemon = daemon.clone();
    let child = opened_by(&context, &caller, dir.path(), Some(terminal)).await;
    let worker = child.id;
    context
        .call(move |store| store.supervise(worker))
        .await
        .unwrap();

    let answered = close(&context, &caller, target(&child)).await.unwrap();

    assert_eq!(answered["closed"], json!(child.id));
    assert_eq!(answered["code"], child.code.as_str());
    assert!(!runs(&daemon, terminal).await);
    let (id, caller_id) = (child.id, caller.id);
    let (ended, notes, told) = context
        .call(move |store| {
            store.follow_workers(&[], &Default::default())?;
            Ok((
                store.known(id)?.ended,
                store.messages_of(id)?,
                store.messages_of(caller_id)?,
            ))
        })
        .await
        .unwrap();
    assert!(ended);
    assert!(
        notes
            .iter()
            .any(|m| m.sender == Some(caller.id) && m.delivered && m.body.contains("closed")),
        "{notes:?}"
    );
    assert!(
        told.iter().all(|m| !m.body.contains("worker_stopped")),
        "a supervisor is not told of the end it made itself: {told:?}"
    );
}

#[tokio::test]
async fn a_session_cannot_end_one_the_user_or_another_session_opened() {
    let (_state, context, caller, _) = conversation_watch("lead");
    let (users, others) = context
        .call(|store| {
            let new = |parent, name: &str| crate::delegation::store::NewSession {
                parent,
                agent: tsumugi_model::Agent::Claude,
                profile: tsumugi_model::profile::ProfileId::builtin(tsumugi_model::Agent::Claude),
                home: None,
                name: name.into(),
                cwd: "/repo".into(),
                launch: Settings::default(),
                model: None,
                permissions: Default::default(),
                started_ms: 1,
                name_given: false,
                code: None,
            };
            let (users, _) = store.register(new(None, "users"))?;
            let (second, _) = store.register(new(None, "second"))?;
            let (others, _) = store.register(new(Some(second), "others"))?;
            Ok((store.known(users)?, store.known(others)?))
        })
        .await
        .unwrap();

    for session in [&users, &others] {
        let refused = close(&context, &caller, target(session)).await.unwrap_err();
        assert_eq!(refused.code, Code::Refused, "{}", session.name);
        assert!(refused.message.contains("opened"), "{}", refused.message);
    }
    let all = context.call(|store| store.sessions()).await.unwrap();
    assert!(all.iter().all(|s| !s.ended));
}

#[tokio::test]
async fn a_session_that_does_not_exist_or_ended_already_is_named_as_such() {
    let (_state, context, caller, _) = conversation_watch("lead");
    let child = opened_by(&context, &caller, Path::new("/repo"), Some(7)).await;
    let id = child.id;
    context.call(move |store| store.end(id)).await.unwrap();

    let unknown = close(
        &context,
        &caller,
        protocol::CloseSession {
            target: Some("zzzz".into()),
            force: false,
        },
    )
    .await
    .unwrap_err();
    let ended = close(&context, &caller, target(&child)).await.unwrap_err();

    assert_eq!(unknown.code, Code::NotFound);
    assert_eq!(ended.code, Code::Refused);
    assert!(ended.message.contains("already"), "{}", ended.message);
}

#[tokio::test]
#[cfg_attr(windows, ignore = "runs its terminal's program with /bin/sh")]
async fn uncommitted_changes_refuse_the_end_of_a_session_until_it_is_forced() {
    let dir = private_dir();
    let work = tempfile::tempdir().unwrap();
    let repo = crate::testing::repository(work.path());
    std::fs::write(repo.join("draft.txt"), "unsaved").unwrap();
    let (_state, mut context, caller, _) = conversation_watch("lead");
    let (daemon, terminal) = serving(dir.path()).await;
    context.daemon = daemon.clone();
    let child = opened_by(&context, &caller, &repo, Some(terminal)).await;

    let refused = close(&context, &caller, target(&child)).await.unwrap_err();

    assert_eq!(refused.code, Code::Refused);
    assert!(
        refused.message.contains("uncommitted"),
        "{}",
        refused.message
    );
    assert!(refused.message.contains("force"), "{}", refused.message);
    assert!(runs(&daemon, terminal).await);
    let forced = protocol::CloseSession {
        force: true,
        ..target(&child)
    };
    close(&context, &caller, forced).await.unwrap();
    assert!(!runs(&daemon, terminal).await);
}

#[test]
fn what_ending_a_session_may_lose_is_its_work_in_hand_and_its_unsaved_changes() {
    use tsumugi_model::{State, Wait};
    assert!(losses(Some(&State::Idle), 0).is_empty());
    assert!(losses(None, 0).is_empty());
    assert!(losses(Some(&State::Done), 0).is_empty());
    assert!(losses(Some(&State::Working), 0)[0].contains("working"));
    assert!(losses(Some(&State::Waiting(Wait::Permission)), 0)[0].contains("waits"));
    let both = losses(Some(&State::Working), 2);
    assert_eq!(both.len(), 2);
    assert!(both[1].contains("2 uncommitted"), "{both:?}");
}

fn ended_with(name: &str, conversation: &str) -> Session {
    record(name).conversation(conversation).ended().build()
}

#[test]
fn an_ended_session_is_found_to_resume_by_its_code_its_id_or_its_conversation() {
    let old = ended_with("old", "c-1");
    let all = [old.clone(), record("other").build()];

    for wanted in [old.code.to_string(), old.id.to_string(), "c-1".to_string()] {
        assert_eq!(resumption(&all, &wanted).unwrap().id, old.id, "{wanted}");
    }
    assert_eq!(resumption(&all, "nobody").unwrap_err().code, Code::NotFound);
}

#[test]
fn a_session_that_runs_a_conversation_is_not_resumed_a_second_time() {
    let running = record("running").conversation("c-1").build();
    let ended = ended_with("ended", "c-1");

    let by_code = resumption(std::slice::from_ref(&running), running.code.as_str()).unwrap_err();
    let by_conversation = resumption(&[ended.clone(), running], "c-1").unwrap_err();
    let none = resumption(&[record("none").ended().build()], "none").unwrap_err();

    assert_eq!(by_code.code, Code::Refused);
    assert!(by_code.message.contains("runs"), "{}", by_code.message);
    assert_eq!(by_conversation.code, Code::Refused);
    assert_eq!(none.code, Code::NotFound);
}

#[test]
fn a_session_ended_without_a_conversation_cannot_be_resumed() {
    let old = record("old").ended().build();

    let refused = resumption(std::slice::from_ref(&old), old.code.as_str()).unwrap_err();

    assert_eq!(refused.code, Code::Refused);
    assert!(
        refused.message.contains("conversation"),
        "{}",
        refused.message
    );
}

#[test]
fn a_resumed_session_runs_where_the_old_one_ran_as_the_old_one_was_started() {
    let mut old = ended_with("old", "c-1");
    old.agent = tsumugi_model::Agent::Codex;
    old.profile = tsumugi_model::profile::ProfileId::builtin(tsumugi_model::Agent::Codex);
    old.home = Some("/login".into());
    old.cwd = "/repo/wt".into();
    old.model = Some("m".into());
    old.effort = Some("low".into());
    old.name_given = true;

    let request = resumed_request(&old, "old-2".into());

    assert_eq!(request.resume.as_deref(), Some("c-1"));
    assert_eq!(request.agent, old.agent);
    assert_eq!(request.profile.as_ref(), Some(&old.profile));
    assert_eq!(request.home, old.home);
    assert_eq!(request.cwd, old.cwd);
    assert_eq!(request.model, old.model);
    assert_eq!(request.effort, old.effort);
    assert_eq!(request.name, "old-2");
    assert!(request.name_given);
    assert!(request.code.is_none());

    old.started_in = Some("/repo".into());
    let moved = resumed_request(&old, "old-3".into());
    assert_eq!(moved.cwd, std::path::Path::new("/repo"), "where it started");
}

#[tokio::test]
async fn a_resume_names_no_place_of_its_own_and_one_that_cannot_be_found_leaves_nothing() {
    let (_state, context, caller, _) = conversation_watch("lead");
    let request = |value: Value| serde_json::from_value::<protocol::Start>(value).unwrap();

    for (field, value) in [
        ("dir", json!("/repo")),
        ("worktree", json!(true)),
        ("agent", json!("codex")),
        ("profile", json!("claude")),
    ] {
        let mut asked = json!({"resume": "zzzz"});
        asked[field] = value;
        let refused = start(&context, &caller, request(asked)).await.unwrap_err();
        assert_eq!(refused.code, Code::Invalid, "{field}");
    }
    let missing = start(&context, &caller, request(json!({"resume": "zzzz"})))
        .await
        .unwrap_err();

    assert_eq!(missing.code, Code::NotFound);
    assert_eq!(context.call(|s| s.sessions()).await.unwrap().len(), 1);
}

#[test]
fn an_issue_is_worked_from_its_own_text_followed_by_what_the_opener_adds() {
    let issue = tsumugi_model::LocalIssue {
        times: Default::default(),
        hidden: false,
        number: 0,
        members: Vec::new(),
        project: None,
        id: "a".into(),
        dir: "/repo".into(),
        title: "Fix login".into(),
        body: "It fails.".into(),
        state: tsumugi_model::LocalIssueState::Open,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
        requester: None,
    };

    let alone = issue_prompt(41, &issue, "");
    let added = issue_prompt(41, &issue, "Start with the tests.");

    assert!(alone.contains("#41"), "{alone}");
    assert!(alone.contains("Fix login") && alone.contains("It fails."));
    assert!(added.starts_with(&alone), "{added}");
    assert!(added.ends_with("Start with the tests."), "{added}");
}

#[tokio::test]
async fn an_issue_that_does_not_exist_or_cannot_be_worked_on_refuses_the_start_and_leaves_nothing()
{
    let (dir, context, caller, _) = conversation_watch("lead");
    let id = saved(&context, &caller, "later", dir.path()).await;
    context
        .call(move |store| store.close_local_issue(&id))
        .await
        .unwrap();
    let request = |issue: &str| {
        serde_json::from_value::<protocol::Start>(json!({"issue": issue, "background": true}))
            .unwrap()
    };

    let missing = start(&context, &caller, request("99")).await.unwrap_err();
    let closed = start(&context, &caller, request("1")).await.unwrap_err();

    assert_eq!(missing.code, Code::NotFound);
    assert_eq!(closed.code, Code::Refused);
    assert_eq!(context.call(|s| s.sessions()).await.unwrap().len(), 1);
}

#[tokio::test]
async fn attempts_need_an_issue_and_leave_where_and_as_what_to_each_attempt() {
    let (dir, context, caller, _) = conversation_watch("lead");
    saved(&context, &caller, "compare", dir.path()).await;
    let request =
        |asked: serde_json::Value| serde_json::from_value::<protocol::Start>(asked).unwrap();
    let attempts = json!([{"profile": "claude"}, {"profile": "codex"}]);

    let no_issue = start(
        &context,
        &caller,
        request(json!({"prompt": "go", "attempts": attempts})),
    )
    .await
    .unwrap_err();
    assert_eq!(no_issue.code, Code::Invalid);
    for (field, value) in [
        ("dir", json!("/repo")),
        ("worktree", json!(true)),
        ("base", json!("main")),
        ("agent", json!("codex")),
        ("profile", json!("claude")),
        ("model", json!("opus")),
        ("tier", json!("light")),
    ] {
        let mut asked = json!({"issue": "1", "attempts": attempts});
        asked[field] = value;
        let refused = start(&context, &caller, request(asked)).await.unwrap_err();
        assert_eq!(refused.code, Code::Invalid, "{field}");
    }
    let outside_git = start(
        &context,
        &caller,
        request(json!({"issue": "1", "attempts": attempts})),
    )
    .await
    .unwrap_err();

    assert_eq!(outside_git.code, Code::Refused, "{}", outside_git.message);
    assert_eq!(context.call(|s| s.sessions()).await.unwrap().len(), 1);
    let (_, issue) = context.call(|s| s.local_issue_named("1")).await.unwrap();
    assert_eq!(issue.state, tsumugi_model::LocalIssueState::Open);
}

/// A terminal host with one agent session of Claude Code running in `dir`,
/// and the private folder its socket is in.
async fn serving_an_agent(dir: &Path) -> (Daemon, tempfile::TempDir) {
    let sockets = tempfile::Builder::new()
        .prefix("tsumugi-")
        .tempdir_in(tsumugi_sys::local::temp_dir())
        .unwrap();
    tsumugi_sys::fs::set_mode(sockets.path(), 0o700).unwrap();
    let socket = sockets.path().join("agents.sock");
    crate::testing::serve_terminal(socket.clone());
    let daemon = Daemon::new(socket);
    for _ in 0..100 {
        if daemon.sessions().await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let mut tags = crate::sessions::agent_tags(
        Agent::Claude,
        "busy",
        dir,
        "",
        &tsumugi_model::AgentPermissions::Default,
        1,
    );
    tags.extend(crate::environment::tags());
    daemon
        .spawn(tsumugi_term::Spawn {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "read answer".into()],
            cwd: dir.into(),
            env: Vec::new(),
            tags,
            cols: 80,
            rows: 24,
        })
        .await
        .unwrap();
    (daemon, sockets)
}

fn plain_start(dir: &Path) -> protocol::Start {
    serde_json::from_value(serde_json::json!({
        "prompt": "review the change",
        "dir": dir,
    }))
    .unwrap()
}

#[tokio::test]
#[cfg_attr(windows, ignore = "runs its terminal's program with /bin/sh")]
async fn a_start_beyond_the_most_sessions_is_refused_with_how_many_run_and_leaves_nothing() {
    let (dir, mut context, caller, _) = conversation_watch("review");
    let (daemon, _sockets) = serving_an_agent(dir.path()).await;
    context.daemon = daemon;
    context.settings = Arc::new(|| {
        Ok(Settings::parse("[governor]\nmax_sessions = 1\nwait_seconds = 0\n").unwrap())
    });
    let work = dir.path().join("repo");
    std::fs::create_dir(&work).unwrap();

    let refused = start(&context, &caller, plain_start(&work))
        .await
        .unwrap_err();

    assert_eq!(refused.code, Code::Refused);
    assert!(refused.message.contains("1 of 1"), "{}", refused.message);
    let sessions = context.call(|store| store.sessions()).await.unwrap();
    assert_eq!(sessions.len(), 1);
}

#[tokio::test]
#[cfg_attr(windows, ignore = "runs its terminal's program with /bin/sh")]
async fn with_no_limit_set_the_same_start_is_not_held_by_the_running_session() {
    let (dir, mut context, caller, _) = conversation_watch("review");
    let environment = crate::environment::Environment::at("test", dir.path()).unwrap();
    let (daemon, _sockets) =
        crate::environment::run(Some(environment.clone()), serving_an_agent(dir.path())).await;
    context.daemon = daemon;
    context.settings = Arc::new(|| {
        let mut settings = Settings::parse("[governor]\nwait_seconds = 0\n").unwrap();
        let launch = &mut settings.profile_of_mut(Agent::Claude).launch;
        launch.command = vec!["/bin/sh".into(), "-c".into(), "read answer".into()];
        launch.via_shell = false;
        Ok(settings)
    });
    let work = dir.path().join("repo");
    std::fs::create_dir(&work).unwrap();

    let result = crate::environment::run(Some(environment), async {
        let listed = context.daemon.sessions().await.unwrap();
        assert_eq!(crate::governor::running(&listed), 1);
        start(&context, &caller, plain_start(&work)).await
    })
    .await
    .unwrap();
    let started: protocol::Started = serde_json::from_value(result).unwrap();
    let session = context
        .call(move |store| store.known(started.id))
        .await
        .unwrap();
    assert!(session.terminal.is_some());
    assert_eq!(
        session.generation,
        Some(context.daemon.generation().unwrap())
    );
}

#[tokio::test]
async fn a_gate_is_asked_only_where_the_user_set_a_command_for_the_repository() {
    let (dir, context, caller, _) = conversation_watch("review");

    let refused = request_gate(&context, &caller, protocol::RequestGate::default())
        .await
        .unwrap_err();

    // The directory is no repository, or has no gate command: either way no
    // command of the repository's own is run.
    assert!(matches!(refused.code, Code::Invalid | Code::Refused));
    assert!(dir.path().exists());
}

#[tokio::test]
async fn a_gate_for_a_repository_without_a_command_says_where_the_user_sets_one() {
    let (dir, context, caller, _) = conversation_watch("review");
    let primary = dir.path().join("api");
    std::fs::create_dir(&primary).unwrap();
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q", "-b", "main"])
            .current_dir(&primary)
            .status()
            .unwrap()
            .success()
    );

    let refused = request_gate(
        &context,
        &caller,
        protocol::RequestGate {
            dir: Some(primary),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();

    assert_eq!(refused.code, Code::Refused);
    assert!(
        refused.message.contains("[[gate.repositories]]"),
        "{}",
        refused.message
    );
}

#[test]
fn asking_for_the_gate_and_for_a_cleanup_act_for_the_session() {
    assert!(Command::RequestGate(Default::default()).acts());
    assert!(Command::CleanupWorktrees(Default::default()).acts());
    assert!(Command::MergeWorktree(Default::default()).acts());
}

fn lifecycle_of(event: &str, notification: Option<&str>) -> protocol::Lifecycle {
    protocol::Lifecycle {
        event: event.into(),
        notification: notification.map(str::to_owned),
        stop_hook_active: false,
        permission: None,
    }
}

#[tokio::test]
async fn a_hook_that_tells_a_stop_is_noted_for_its_session_and_the_next_prompt_or_tool_forgets_it()
{
    let (_dir, context, mut caller, _) = conversation_watch("stopped");
    caller.terminal = Some(0x5a11);
    let session = tsumugi_model::daemon::hex(0x5a11);
    let working = tsumugi_model::State::Working;
    let stop = lifecycle_of("Stop", None);

    assert_eq!(
        lifecycle(&context, &caller, &stop).await.unwrap(),
        Value::Null
    );
    let told = crate::hooked::peek(&session, &working, None).expect("the stop is noted");
    assert_eq!(told.state, tsumugi_model::State::Done);

    goes_on(&caller);
    assert!(crate::hooked::peek(&session, &working, None).is_none());
}

#[tokio::test]
async fn only_claude_codes_permission_request_is_kept_and_a_prompt_typed_lets_it_go() {
    let (_dir, context, mut caller, _) = conversation_watch("asks");
    caller.terminal = Some(0x5a21);
    caller.agent = Agent::Claude;
    let session = tsumugi_model::daemon::hex(0x5a21);
    let asked = protocol::Lifecycle {
        permission: Some(protocol::PermissionHook {
            tool: "Bash".into(),
            input: json!({"command": "ls"}),
        }),
        ..lifecycle_of("PermissionRequest", None)
    };
    let waiting = tsumugi_model::State::Waiting(tsumugi_model::Wait::Permission);

    // Codex's dialog is not driven from a phone.
    let mut codex = caller.clone();
    codex.agent = Agent::Codex;
    lifecycle(&context, &codex, &asked).await.unwrap();
    assert!(crate::permissions::live(&session, &waiting, false).is_none());

    // A notification alone tells nothing of what is asked.
    let notified = lifecycle_of("Notification", Some("permission_prompt"));
    lifecycle(&context, &caller, &notified).await.unwrap();
    assert!(crate::permissions::live(&session, &waiting, false).is_none());

    lifecycle(&context, &caller, &asked).await.unwrap();
    assert!(crate::permissions::live(&session, &waiting, false).is_some());

    prompted(&context, &caller, false).await.unwrap();
    assert!(crate::permissions::live(&session, &waiting, false).is_none());
}

#[tokio::test]
async fn a_hook_that_tells_nothing_of_how_the_agent_stands_is_left_unnoted() {
    let (_dir, context, mut caller, _) = conversation_watch("quiet");
    caller.terminal = Some(0x5a12);
    let session = tsumugi_model::daemon::hex(0x5a12);
    for (event, notification) in [("Notification", Some("auth_success")), ("Stop2", None)] {
        lifecycle(&context, &caller, &lifecycle_of(event, notification))
            .await
            .unwrap();
    }
    assert!(crate::hooked::peek(&session, &tsumugi_model::State::Working, None).is_none());
}

#[tokio::test]
async fn a_session_with_no_terminal_is_told_of_nothing() {
    let (_dir, context, caller, _) = conversation_watch("none");
    assert_eq!(caller.terminal, None);
    let stop = lifecycle_of("Stop", None);
    assert_eq!(
        lifecycle(&context, &caller, &stop).await.unwrap(),
        Value::Null
    );
}

#[tokio::test]
async fn a_stop_hook_with_a_message_waiting_answers_it_and_tells_no_turn_ended() {
    let (dir, context, mut caller, _) = conversation_watch("held");
    caller.terminal = Some(0x5a13);
    let session = tsumugi_model::daemon::hex(0x5a13);
    {
        let mut store = context.store.lock().unwrap();
        let sender = crate::delegation::service::fixtures::register(
            &mut store,
            Agent::Claude,
            "boss",
            dir.path(),
        );
        store.send(sender, caller.id, "one more thing").unwrap();
    }
    let stop = lifecycle_of("Stop", None);

    let held = lifecycle(&context, &caller, &stop).await.unwrap();

    let note = serde_json::from_value::<protocol::Note>(held)
        .unwrap()
        .note
        .unwrap();
    assert!(note.starts_with("[message] from boss"), "{note}");
    assert!(note.ends_with("one more thing"), "{note}");
    assert!(
        crate::hooked::peek(&session, &tsumugi_model::State::Working, None).is_none(),
        "the turn goes on"
    );

    // Handed over once; the turn it kept going then ends as any other.
    let again = protocol::Lifecycle {
        stop_hook_active: true,
        ..stop
    };
    assert_eq!(
        lifecycle(&context, &caller, &again).await.unwrap(),
        Value::Null
    );
    assert!(crate::hooked::peek(&session, &tsumugi_model::State::Working, None).is_some());
}

#[test]
fn preset_and_tier_apply_the_same_role_and_reject_duplicates() {
    let settings=Settings::parse("[[presets]]\nname='review'\nprofile='codex'\nmodel='x'\neffort='low'\nskill='audit'\nprompt='Inspect'").unwrap();
    for key in ["preset", "tier"] {
        let mut args = json!({"prompt":"go"});
        args[key] = json!("review");
        let start = with_tier(&settings, serde_json::from_value(args).unwrap()).unwrap();
        assert_eq!(start.profile.unwrap().as_str(), "codex");
        assert_eq!(start.model.as_deref(), Some("x"));
        assert_eq!(start.effort.as_deref(), Some("low"));
        assert_eq!(start.prompt, "Inspect\n\nUse the audit skill.\n\ngo");
    }
    assert!(
        serde_json::from_value::<protocol::Start>(json!({"prompt":"go","preset":"x","tier":"y"}))
            .is_err()
    );
}

#[tokio::test]
async fn models_lists_presets_without_role_instructions() {
    let (_state, mut context, _, _) = conversation_watch("pick");
    with_settings(
        &mut context,
        "[[presets]]\nname='review'\ndescription='Code review'\nprompt='Private role'",
    );
    let id = Settings::default().profile;
    context.models.lock().unwrap().configure(
        vec![tsumugi_model::Asked {
            profile: id.clone(),
            agent: tsumugi_model::Agent::Claude,
            home: None,
            through: "x".into(),
        }],
        id,
    );
    let rows = super::super::serve::models_view(&context).unwrap();
    assert_eq!(
        rows[0]["presets"],
        json!([{"name":"review","description":"Code review"}])
    );
}
fn tiered(tier: &str) -> protocol::Start {
    serde_json::from_value(json!({"prompt": "go", "tier": tier})).unwrap()
}

fn with_settings(context: &mut Context, text: &'static str) {
    context.settings = Arc::new(move || Ok(Settings::parse(text).unwrap()));
}

#[tokio::test]
async fn a_start_by_a_tier_the_user_has_not_defined_fails_and_starts_nothing_else() {
    let (_state, mut context, caller, _) = conversation_watch("lead");
    with_settings(&mut context, "[worker_tiers.light]\nmodel = 'haiku'\n");

    let refused = start(&context, &caller, tiered("heavy")).await.unwrap_err();

    assert_eq!(refused.code, Code::Invalid);
    assert!(
        refused.message.contains("`heavy` is not defined"),
        "{}",
        refused.message
    );
    assert!(
        refused.message.contains("[[presets]]"),
        "{}",
        refused.message
    );
    assert_eq!(context.call(|s| s.sessions()).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_tier_naming_a_profile_that_is_gone_fails_naming_both() {
    let (_state, mut context, caller, _) = conversation_watch("lead");
    with_settings(
        &mut context,
        "[worker_tiers.light]\nprofile = 'gone'\nmodel = 'haiku'\n",
    );

    let refused = start(&context, &caller, tiered("light")).await.unwrap_err();

    assert_eq!(refused.code, Code::Invalid);
    assert!(refused.message.contains("`light`"), "{}", refused.message);
    assert!(refused.message.contains("`gone`"), "{}", refused.message);
    assert_eq!(context.call(|s| s.sessions()).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_tier_whose_model_its_profile_does_not_list_fails_rather_than_starting_another() {
    let (_state, mut context, caller, _) = conversation_watch("lead");
    with_settings(
        &mut context,
        "[worker_tiers.light]\nprofile = 'claude'\nmodel = 'gpt-5'\n",
    );
    {
        let mut models = context.models.lock().unwrap();
        let claude = tsumugi_model::profile::ProfileId::builtin(tsumugi_model::Agent::Claude);
        models.configure(
            vec![tsumugi_model::Asked {
                profile: claude.clone(),
                agent: tsumugi_model::Agent::Claude,
                home: None,
                through: "x".into(),
            }],
            claude,
        );
        let generation = models.to_ask()[0].1;
        models.learn(
            generation,
            vec![tsumugi_model::ProviderModel {
                id: "haiku".into(),
                resolved: None,
                name: "Haiku".into(),
                description: String::new(),
                ..Default::default()
            }],
        );
    }

    let refused = start(&context, &caller, tiered("light")).await.unwrap_err();

    assert_eq!(refused.code, Code::Invalid);
    assert!(
        refused.message.contains("preset `light`"),
        "{}",
        refused.message
    );
    assert!(refused.message.contains("`gpt-5`"), "{}", refused.message);
    assert!(refused.message.contains("haiku"), "{}", refused.message);
    assert_eq!(context.call(|s| s.sessions()).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_tier_stands_in_for_the_agent_profile_and_model_and_for_a_resume() {
    let (_state, mut context, caller, _) = conversation_watch("lead");
    with_settings(&mut context, "[worker_tiers.light]\nmodel = 'haiku'\n");

    for (field, value) in [
        ("agent", json!("codex")),
        ("profile", json!("claude")),
        ("model", json!("opus")),
        ("resume", json!("zzzz")),
    ] {
        let mut asked = json!({"prompt": "go", "tier": "light"});
        asked[field] = value;
        let refused = start(&context, &caller, serde_json::from_value(asked).unwrap())
            .await
            .unwrap_err();
        assert_eq!(refused.code, Code::Invalid, "{field}");
        assert!(
            refused.message.contains("preset"),
            "{field}: {}",
            refused.message
        );
    }
}

#[test]
fn a_tier_is_started_by_the_profile_and_model_the_settings_give_it() {
    let settings = Settings::parse(
        "[worker_tiers.light]\nmodel = 'haiku'\n[worker_tiers.heavy]\nprofile = 'codex'\nmodel = 'gpt-5'\n",
    )
    .unwrap();

    let light = with_tier(&settings, tiered("light")).unwrap();
    assert_eq!(light.profile, None);
    assert_eq!(light.model.as_deref(), Some("haiku"));
    let heavy = with_tier(&settings, tiered("heavy")).unwrap();
    assert_eq!(heavy.profile.map(|p| p.to_string()), Some("codex".into()));
    assert_eq!(heavy.model.as_deref(), Some("gpt-5"));
    let plain = with_tier(&settings, plain_start(Path::new("/r"))).unwrap();
    assert_eq!((plain.profile, plain.model), (None, None));
}

#[test]
fn a_tier_starts_at_its_effort_unless_the_start_names_one() {
    let settings = Settings::parse(
        "[worker_tiers.light]\nmodel = 'haiku'\neffort = 'low'\n[worker_tiers.heavy]\nmodel = 'opus'\n",
    )
    .unwrap();
    assert_eq!(
        with_tier(&settings, tiered("light"))
            .unwrap()
            .effort
            .as_deref(),
        Some("low")
    );
    assert_eq!(with_tier(&settings, tiered("heavy")).unwrap().effort, None);
    let mut named = tiered("light");
    named.effort = Some("max".into());
    assert_eq!(
        with_tier(&settings, named).unwrap().effort.as_deref(),
        Some("max")
    );
}

#[test]
fn a_tier_with_no_model_starts_its_profile_s_own_default_model() {
    let settings = Settings::parse("[worker_tiers.standard]\nprofile = 'codex'\n").unwrap();
    let standard = with_tier(&settings, tiered("standard")).unwrap();
    assert_eq!(standard.model, None);
}

/// A project `p1` with one task whose folder is `tasks/task` under `dir`,
/// and the caller moved into a worktree of that folder.
pub(in crate::delegation::service) fn in_a_task(
    context: &Context,
    caller: &Session,
    dir: &Path,
) -> Session {
    let folder = dir.join("tasks").join("task");
    let worktree = folder.join("repo");
    std::fs::create_dir_all(&worktree).unwrap();
    let mut store = context.store.lock().unwrap();
    store.create_project("p1", "EC", "").unwrap();
    store
        .add_local_issue(tsumugi_model::NewLocalIssue {
            project: Some("p1".into()),
            id: tsumugi_model::SessionId::new().to_string(),
            dir: tsumugi_sys::fs::canonicalize(&folder).unwrap(),
            title: "Checkout".into(),
            body: String::new(),
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
        })
        .unwrap();
    Session {
        cwd: worktree,
        ..caller.clone()
    }
}

#[tokio::test]
async fn an_open_or_queued_task_reserves_its_folder_and_worktrees() {
    let (dir, context, caller, _) = conversation_watch("reserved");
    let worker = in_a_task(&context, &caller, dir.path());
    for worktree in [false, true] {
        let asked = serde_json::from_value(json!({
            "prompt": "review", "dir": worker.cwd, "worktree": worktree
        }))
        .unwrap();
        let error = start(&context, &caller, asked).await.unwrap_err();
        assert_eq!(error.code, Code::Refused, "{error}");
        assert!(error.message.contains("local issue #1"), "{error}");
        assert!(error.message.contains(r#"issue: "1""#));
        if !worktree {
            context
                .store
                .lock()
                .unwrap()
                .act_on_local_issue("1", LocalIssueAction::Start)
                .unwrap();
        }
    }
}

fn filed(title: &str, dir: Option<&Path>, project: Option<&str>) -> protocol::CreateLocalIssue {
    protocol::CreateLocalIssue {
        title: title.into(),
        body: "Found while working".into(),
        dir: dir.map(Into::into),
        priority: None,
        after: Vec::new(),
        project: project.map(Into::into),
        bot: None,
    }
}

async fn file_in(
    root: &Path,
    context: &Context,
    caller: &Session,
    issue: protocol::CreateLocalIssue,
) -> Result<Value> {
    let environment = crate::environment::Environment::at("test", root).unwrap();
    crate::environment::run(
        Some(environment),
        create_local_issue(context, caller, issue),
    )
    .await
}

#[tokio::test]
async fn an_agent_queues_an_open_project_task_by_number_or_id_prefix_with_its_launch_choices() {
    use tsumugi_model::{LocalIssueState, TryAs};

    let (dir, context, caller, _) = conversation_watch("queue");
    in_a_task(&context, &caller, dir.path());
    let id = context
        .store
        .lock()
        .unwrap()
        .local_issue_named("1")
        .unwrap()
        .1
        .id;
    for issue in ["1", &id[..12]] {
        let queued = start_local_issue(
            &context,
            &caller,
            serde_json::from_value(json!({
                "issue": issue,
                "launch": {"profile": "codex", "model": "gpt-5"},
                "worker": {"profile": "claude", "model": "opus"}
            }))
            .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(queued["issue"]["state"], "queued");
        assert_eq!(queued["issue"]["project"], "p1");
        assert_eq!(queued["issue"]["session"], Value::Null);
        let mut store = context.store.lock().unwrap();
        let task = store.local_issue_named(issue).unwrap().1;
        assert_eq!(task.state, LocalIssueState::Queued);
        assert_eq!(
            store.local_issue_launch(&task.id).unwrap(),
            TryAs::parse("codex:gpt-5").unwrap(),
        );
        store.begin_local_issue(&task.id).unwrap();
        store.attach_local_issue(&task.id, caller.id).unwrap();
        assert_eq!(
            store.task_worker_launch(caller.id).unwrap(),
            Some((task.dir, TryAs::parse("claude:opus").unwrap())),
        );
        store.fail_local_issue(&task.id, "test").unwrap();
        store.reopen_local_issue(&task.id).unwrap();
    }
}

#[tokio::test]
async fn an_agent_saves_and_queues_a_new_task_in_the_projects_own_folder() {
    let (dir, context, caller, _) = conversation_watch("queue");
    in_a_task(&context, &caller, dir.path());
    {
        context
            .store
            .lock()
            .unwrap()
            .create_bot("b1", "p1", "Reviewer", "", None, None)
            .unwrap();
    }
    let environment = crate::environment::Environment::at("task", dir.path()).unwrap();
    let queued = crate::environment::run(
        Some(environment),
        start_task(
            &context,
            &caller,
            serde_json::from_value(json!({
                "project": "EC", "title": "Review the cart", "body": "Check the total",
                "priority": "high", "after": ["1"], "bot": "Reviewer"
            }))
            .unwrap(),
        ),
    )
    .await
    .unwrap();
    assert_eq!(queued["issue"]["state"], "queued");
    assert_eq!(queued["issue"]["waiting_on"], json!([1]));
    assert!(
        timeline_at_prompt(&context, &caller)
            .await
            .unwrap()
            .is_none()
    );
    let mut store = context.store.lock().unwrap();
    let task = store
        .local_issue_named(queued["issue"]["id"].as_str().unwrap())
        .unwrap()
        .1;
    assert!(task.dir.ends_with(Path::new("p1/tasks").join(&task.id)));
    assert!(task.dir.is_dir());
    assert_eq!(task.bot.as_deref(), Some("b1"));
    assert!(store.claim_local_issues().unwrap().is_empty());
}

#[tokio::test]
async fn task_starts_refuse_directory_issues_and_invalid_launches_before_changing_the_queue() {
    let (dir, context, caller, _) = conversation_watch("queue");
    in_a_task(&context, &caller, dir.path());
    create_local_issue(&context, &caller, filed("Directory issue", None, None))
        .await
        .unwrap();
    for asked in [
        json!({"issue": "2"}),
        json!({"issue": "1", "launch": {"profile": "missing"}}),
        json!({"issue": "1", "worker": {"model": " "}}),
    ] {
        assert!(
            start_local_issue(&context, &caller, serde_json::from_value(asked).unwrap())
                .await
                .is_err()
        );
    }
    let refused = start_task(
        &context,
        &caller,
        serde_json::from_value(json!({
            "project": "EC", "title": "Review", "body": "", "worker": {"profile": "missing"}
        }))
        .unwrap(),
    )
    .await;
    assert!(refused.is_err());
    let issues = context.store.lock().unwrap().local_issues().unwrap();
    assert_eq!(issues.len(), 2);
    assert!(
        issues
            .iter()
            .all(|issue| issue.state == tsumugi_model::LocalIssueState::Open)
    );
}

#[tokio::test]
async fn a_saved_task_keeps_its_bot_when_a_task_start_omits_it() {
    let (dir, context, caller, _) = conversation_watch("queue");
    in_a_task(&context, &caller, dir.path());
    {
        let mut store = context.store.lock().unwrap();
        store
            .create_bot("b1", "p1", "Reviewer", "", None, None)
            .unwrap();
        let id = store.local_issue_named("1").unwrap().1.id;
        store
            .start_local_issue_as(
                &id,
                false,
                Default::default(),
                Default::default(),
                tsumugi_model::Set::To("b1"),
                None,
            )
            .unwrap();
        store.cancel_local_issue(&id).unwrap();
        store.reopen_local_issue(&id).unwrap();
    }
    let queued = start_local_issue(
        &context,
        &caller,
        serde_json::from_value(json!({"issue": "1"})).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(queued["issue"]["bot"], "b1");
}

#[tokio::test]
async fn a_refused_task_start_leaves_its_bot_unchanged() {
    let (dir, context, caller, _) = conversation_watch("queue");
    in_a_task(&context, &caller, dir.path());
    {
        let mut store = context.store.lock().unwrap();
        store.create_project("p2", "Ops", "").unwrap();
        store
            .create_bot("b1", "p1", "Reviewer", "", None, None)
            .unwrap();
        store
            .create_bot("b2", "p2", "Releaser", "", None, None)
            .unwrap();
        store
            .create_bot("b3", "p1", "Another reviewer", "", None, None)
            .unwrap();
    }
    let lead = |bot: &str| serde_json::from_value(json!({"issue": "1", "bot": bot})).unwrap();
    assert!(
        start_local_issue(&context, &caller, lead("b2"))
            .await
            .is_err()
    );
    start_local_issue(&context, &caller, lead("Reviewer"))
        .await
        .unwrap();
    assert!(
        start_local_issue(&context, &caller, lead("Another reviewer"))
            .await
            .is_err()
    );
    let task = context
        .store
        .lock()
        .unwrap()
        .local_issue_named("1")
        .unwrap()
        .1;
    assert_eq!(task.bot.as_deref(), Some("b1"));
}

#[tokio::test]
async fn an_issue_an_agent_saves_from_a_projects_task_is_a_task_of_that_project_in_a_folder_of_its_own()
 {
    let (dir, context, caller, _) = conversation_watch("task");
    let worker = in_a_task(&context, &caller, dir.path());
    let saved: tsumugi_model::LocalIssue = serde_json::from_value(
        file_in(
            dir.path(),
            &context,
            &worker,
            filed("Fix the cart", None, None),
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(saved.project.as_deref(), Some("p1"));
    assert!(saved.dir.ends_with(Path::new("p1/tasks").join(&saved.id)));
    assert!(saved.dir.is_dir());
}

#[tokio::test]
async fn an_agent_saves_a_projects_task_led_as_a_bot_of_that_project_alone() {
    let (dir, context, caller, _) = conversation_watch("task");
    let worker = in_a_task(&context, &caller, dir.path());
    {
        let mut store = context.store.lock().unwrap();
        store.create_project("p2", "Ops", "").unwrap();
        store
            .create_bot("b1", "p1", "Reviewer", "", None, None)
            .unwrap();
        store
            .create_bot("b2", "p2", "Releaser", "", None, None)
            .unwrap();
    }
    let led = |bot: &str| protocol::CreateLocalIssue {
        bot: Some(bot.into()),
        ..filed("Review the cart", None, None)
    };
    let saved: tsumugi_model::LocalIssue = serde_json::from_value(
        file_in(dir.path(), &context, &worker, led("reviewer"))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(saved.bot.as_deref(), Some("b1"));
    let refused = create_local_issue(&context, &worker, led("Releaser"))
        .await
        .unwrap_err();
    assert_eq!(refused.code, Code::NotFound);
    let outside = create_local_issue(
        &context,
        &caller,
        protocol::CreateLocalIssue {
            dir: Some(dir.path().into()),
            ..led("b1")
        },
    )
    .await
    .unwrap_err();
    assert_eq!(outside.code, Code::Invalid);
}

#[tokio::test]
async fn a_start_as_a_bot_is_refused_beside_a_resume() {
    let (_dir, context, caller, _) = conversation_watch("lead");
    let asked: protocol::Start =
        serde_json::from_value(json!({"resume": "abc", "bot": "Reviewer"})).unwrap();
    let refused = start(&context, &caller, asked).await.unwrap_err();
    assert_eq!(refused.code, Code::Invalid);
    assert!(refused.message.contains("bot"), "{}", refused.message);
}

#[tokio::test]
async fn an_issue_an_agent_saves_for_a_project_it_names_is_a_task_of_that_project() {
    let (dir, context, caller, _) = conversation_watch("named");
    context
        .store
        .lock()
        .unwrap()
        .create_project("p2", "Shop", "")
        .unwrap();
    let saved: tsumugi_model::LocalIssue = serde_json::from_value(
        file_in(
            dir.path(),
            &context,
            &caller,
            filed("Fix the cart", Some(dir.path()), Some("Shop")),
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(saved.project.as_deref(), Some("p2"));
    assert!(saved.dir.ends_with(Path::new("p2/tasks").join(&saved.id)));
}

#[tokio::test]
async fn an_issue_an_agent_saves_from_a_task_for_a_directory_outside_its_folder_stays_an_issue_of_that_directory()
 {
    let (dir, context, caller, _) = conversation_watch("outside");
    let worker = in_a_task(&context, &caller, dir.path());
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let saved: tsumugi_model::LocalIssue = serde_json::from_value(
        create_local_issue(
            &context,
            &worker,
            filed("Fix the cart", Some(&elsewhere), None),
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(saved.project, None);
    assert_eq!(
        saved.dir,
        tsumugi_sys::fs::canonicalize(&elsewhere).unwrap()
    );
}

#[tokio::test]
async fn an_agents_issue_for_a_project_with_a_title_too_long_for_a_task_is_refused_with_the_rule() {
    let (dir, context, caller, _) = conversation_watch("long");
    let worker = in_a_task(&context, &caller, dir.path());
    let refused = file_in(
        dir.path(),
        &context,
        &worker,
        filed("Fix the cart when the coupon expires", None, None),
    )
    .await
    .unwrap_err();
    assert_eq!(refused.code, Code::Invalid);
    assert!(
        refused.message.contains("25 characters"),
        "{}",
        refused.message
    );
    assert!(
        context
            .store
            .lock()
            .unwrap()
            .local_issues()
            .unwrap()
            .iter()
            .all(|issue| issue.title == "Checkout")
    );
}

#[tokio::test]
async fn an_agent_lists_only_a_projects_issues_when_it_names_the_project() {
    let (dir, context, caller, _) = conversation_watch("project list");
    let worker = in_a_task(&context, &caller, dir.path());
    saved(&context, &caller, "Of the directory", dir.path()).await;
    file_in(
        dir.path(),
        &context,
        &worker,
        filed("Fix the cart", None, None),
    )
    .await
    .unwrap();
    let listed = local_issues(
        &context,
        &caller,
        protocol::LocalIssues {
            state: None,
            dir: None,
            project: Some("EC".into()),
            hidden: false,
            all_projects: false,
        },
    )
    .await
    .unwrap();
    let titles: Vec<&str> = listed["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Checkout", "Fix the cart"]);
    assert_eq!(listed["issues"][0]["project"], "p1");
}

/// The environment the bots' homes are kept in, and the Home Chat of the bot
/// `b1` of the project `p1` in it, made the caller. The project has a second
/// bot `b3`, and an open task, and a project `p2` has an open task too.
fn in_a_home_chat(
    context: &Context,
    dir: &Path,
) -> (std::sync::Arc<crate::environment::Environment>, Session) {
    let environment = crate::environment::Environment::at("task", dir).unwrap();
    let projects = dir.join("environments").join("task").join("data/projects");
    let mut store = context.store.lock().unwrap();
    for project in ["p1", "p2"] {
        store.create_project(project, project, "").unwrap();
        let folder = projects.join(project).join("tasks").join("open");
        std::fs::create_dir_all(&folder).unwrap();
        store
            .add_local_issue(tsumugi_model::NewLocalIssue {
                project: Some(project.into()),
                id: tsumugi_model::SessionId::new().to_string(),
                dir: tsumugi_sys::fs::canonicalize(&folder).unwrap(),
                title: format!("Task of {project}"),
                body: String::new(),
                priority: Default::default(),
                after: Vec::new(),
                bot: None,
            })
            .unwrap();
    }
    store
        .create_bot("b1", "p1", "Reviewer", "", None, None)
        .unwrap();
    store
        .create_bot("b3", "p1", "Releaser", "", None, None)
        .unwrap();
    let home = tsumugi_model::bot::home(&projects, "p1", "b1");
    let (id, _) = store
        .register(crate::delegation::store::NewSession {
            parent: None,
            agent: tsumugi_model::Agent::Codex,
            profile: tsumugi_model::profile::ProfileId::builtin(tsumugi_model::Agent::Codex),
            home: None,
            name: "Home Chat".into(),
            cwd: home,
            launch: Settings::default(),
            model: None,
            permissions: Default::default(),
            started_ms: 1,
            name_given: false,
            code: None,
        })
        .unwrap();
    (environment, store.known(id).unwrap())
}

async fn queued_by(
    environment: &std::sync::Arc<crate::environment::Environment>,
    context: &Context,
    caller: &Session,
    asked: serde_json::Value,
) -> tsumugi_model::LocalIssue {
    let queued = crate::environment::run(
        Some(environment.clone()),
        start_local_issue(context, caller, serde_json::from_value(asked).unwrap()),
    )
    .await
    .unwrap();
    let id = queued["issue"]["id"].as_str().unwrap().to_owned();
    context
        .store
        .lock()
        .unwrap()
        .local_issue_named(&id)
        .unwrap()
        .1
}

#[tokio::test]
async fn a_task_queued_from_a_bots_home_chat_is_led_by_that_bot_and_names_the_chat_as_its_requester()
 {
    let (dir, context, caller, _) = conversation_watch("queue");
    let (environment, chat) = in_a_home_chat(&context, dir.path());

    let task = queued_by(&environment, &context, &chat, json!({"issue": "1"})).await;

    assert_eq!(task.bot.as_deref(), Some("b1"));
    let requester = task.requester.unwrap();
    assert_eq!(
        (
            requester.session,
            requester.bot.as_deref(),
            requester.name.as_str()
        ),
        (chat.id, Some("b1"), "Reviewer")
    );
    assert_eq!(requester.holder, Some(chat.id));
    {
        let mut store = context.store.lock().unwrap();
        store.cancel_local_issue(&task.id).unwrap();
        store.reopen_local_issue(&task.id).unwrap();
    }
    // The issue as an agent or `tsumugi issue list --json` reads it names
    // the requester.
    let all = context
        .store
        .lock()
        .unwrap()
        .numbered_local_issues()
        .unwrap();
    let (number, listed) = all.iter().find(|(_, i)| i.id == task.id).unwrap();
    let said = crate::local_issues::view(*number, listed, &all);
    assert_eq!(said["requester"]["name"], "Reviewer");
    assert_eq!(said["requester"]["bot"], "b1");
    // A session that is no bot's Home Chat is a requester too, with no bot.
    let other = queued_by(&environment, &context, &caller, json!({"issue": "1"}));
    assert!(other.await.requester.is_some_and(|r| r.bot.is_none()));
}

#[tokio::test]
async fn a_task_queued_from_a_home_chat_names_another_bot_or_none_as_asked() {
    let (dir, context, _, _) = conversation_watch("queue");
    let (environment, chat) = in_a_home_chat(&context, dir.path());

    let other = queued_by(
        &environment,
        &context,
        &chat,
        json!({"issue": "1", "bot": "Releaser"}),
    )
    .await;
    assert_eq!(other.bot.as_deref(), Some("b3"));
    assert_eq!(other.requester.unwrap().bot.as_deref(), Some("b1"));
    context
        .store
        .lock()
        .unwrap()
        .cancel_local_issue(&other.id)
        .unwrap();
    context
        .store
        .lock()
        .unwrap()
        .reopen_local_issue(&other.id)
        .unwrap();

    let none = queued_by(
        &environment,
        &context,
        &chat,
        json!({"issue": "1", "bot": "none"}),
    )
    .await;
    assert_eq!(none.bot, None);
    assert!(none.requester.is_some());
}

#[tokio::test]
async fn a_home_chat_reads_other_projects_only_explicitly() {
    let (dir, context, _, _) = conversation_watch("queue");
    let (environment, chat) = in_a_home_chat(&context, dir.path());
    crate::environment::run(Some(environment), async {
        let own = local_issues(&context, &chat, Default::default())
            .await
            .unwrap();
        assert_eq!(own["issues"].as_array().unwrap().len(), 1);
        assert_eq!(own["issues"][0]["project"], "p1");
        let all = local_issues(
            &context,
            &chat,
            serde_json::from_value(json!({"all_projects":true})).unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(all["issues"][1]["foreign"], true);
        assert_eq!(all["issues"][1]["project_name"], "p2");
        let denied = local_issue(&context, Some(&chat), read_issue("2"))
            .await
            .unwrap_err();
        assert_eq!(denied.code, Code::Refused);
        let explicit = serde_json::from_value(json!({"issue":"2","project":"p2"})).unwrap();
        assert_eq!(
            local_issue(&context, Some(&chat), explicit).await.unwrap()["issue"]["foreign"],
            true
        );
    })
    .await;
}

#[tokio::test]
async fn a_home_chat_cannot_change_another_projects_issues() {
    let (dir, context, _, _) = conversation_watch("queue");
    let (environment, chat) = in_a_home_chat(&context, dir.path());
    crate::environment::run(Some(environment), async {
        let error = start_local_issue(
            &context,
            &chat,
            serde_json::from_value(json!({"issue":"2"})).unwrap(),
        )
        .await
        .unwrap_err();
        assert!(error.message.contains("another project"));
        let new =
            serde_json::from_value(json!({"project":"p2","title":"Other","body":"Check"})).unwrap();
        assert_eq!(start_task(&context, &chat, new).await.unwrap_err(), error);
        let mut launch = plain_start(dir.path());
        launch.issue = Some("2".into());
        assert_eq!(
            start(&context, &chat, launch).await.unwrap_err().code,
            Code::Refused
        );
        for action in [
            LocalIssueAction::Close,
            LocalIssueAction::Done,
            LocalIssueAction::Reopen,
            LocalIssueAction::Cancel,
            LocalIssueAction::Hide,
            LocalIssueAction::Unhide,
        ] {
            assert_eq!(
                change_local_issue(&context, &chat, action, named("2"))
                    .await
                    .unwrap_err(),
                error
            );
        }
        let order = serde_json::from_value(json!({"issue":"2","after":[]})).unwrap();
        assert_eq!(
            order_local_issue(&context, &chat, order).await.unwrap_err(),
            error
        );
        assert_eq!(
            create_local_issue(
                &context,
                &chat,
                filed("Other", Some(dir.path()), Some("p2"))
            )
            .await
            .unwrap_err(),
            error
        );
    })
    .await;
}

#[tokio::test]
async fn a_worker_in_a_task_worktree_sees_the_tasks_project_by_default() {
    let (dir, context, _, _) = conversation_watch("worker");
    let (environment, chat) = in_a_home_chat(&context, dir.path());
    crate::environment::run(Some(environment), async {
        let mut worker = chat.clone();
        worker.cwd = context
            .store
            .lock()
            .unwrap()
            .local_issue_named("2")
            .unwrap()
            .1
            .dir
            .join("worktree");
        let listed = local_issues(&context, &worker, Default::default())
            .await
            .unwrap();
        assert_eq!(listed["issues"][0]["project"], "p2");
    })
    .await;
}

#[tokio::test]
async fn a_bot_saved_with_the_task_is_kept_when_a_home_chat_queues_it() {
    let (dir, context, _, _) = conversation_watch("queue");
    let (environment, chat) = in_a_home_chat(&context, dir.path());
    {
        let mut store = context.store.lock().unwrap();
        let id = store.local_issue_named("1").unwrap().1.id;
        store
            .start_local_issue_as(
                &id,
                false,
                Default::default(),
                Default::default(),
                tsumugi_model::Set::To("b3"),
                None,
            )
            .unwrap();
        store.cancel_local_issue(&id).unwrap();
        store.reopen_local_issue(&id).unwrap();
    }

    let task = queued_by(&environment, &context, &chat, json!({"issue": "1"})).await;

    assert_eq!(task.bot.as_deref(), Some("b3"));
}

#[tokio::test]
async fn a_task_a_home_chat_saves_and_queues_is_led_by_its_bot_and_none_unless_named() {
    let (dir, context, _, _) = conversation_watch("queue");
    let (environment, chat) = in_a_home_chat(&context, dir.path());
    let queue = |extra: serde_json::Value| {
        let mut asked = json!({"project": "p1", "title": "Review", "body": "Check it"});
        asked
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let environment = environment.clone();
        let (context, chat) = (&context, &chat);
        async move {
            let queued = crate::environment::run(
                Some(environment),
                start_task(context, chat, serde_json::from_value(asked).unwrap()),
            )
            .await
            .unwrap();
            let id = queued["issue"]["id"].as_str().unwrap().to_owned();
            context
                .store
                .lock()
                .unwrap()
                .local_issue_named(&id)
                .unwrap()
                .1
        }
    };

    let led = queue(json!({})).await;
    assert_eq!(led.bot.as_deref(), Some("b1"));
    assert_eq!(led.requester.as_ref().map(|r| r.session), Some(chat.id));
    assert_eq!(queue(json!({"bot": "none"})).await.bot, None);
    assert_eq!(
        queue(json!({"bot": "Releaser"})).await.bot.as_deref(),
        Some("b3")
    );
}

#[tokio::test]
async fn a_task_the_user_queues_keeps_the_bot_they_chose_and_has_no_requester() {
    let (dir, context, _, _) = conversation_watch("queue");
    let (environment, chat) = in_a_home_chat(&context, dir.path());
    let asked = queued_by(&environment, &context, &chat, json!({"issue": "1"})).await;
    assert!(asked.requester.is_some());
    {
        let mut store = context.store.lock().unwrap();
        store.cancel_local_issue(&asked.id).unwrap();
        store.reopen_local_issue(&asked.id).unwrap();
    }

    // The command line or the phone starts the saved task: no session's tool.
    let queue = IssueQueue::new(&context.watched, context.root.clone(), Settings::default());
    let (_, started) = crate::environment::run(
        Some(environment),
        queue.start_saved_task("1".into(), TaskLaunch::default()),
    )
    .await
    .unwrap();

    assert_eq!(started.requester, None);
    assert_eq!(started.bot, asked.bot);
}

fn supervised_start(extra: Value) -> protocol::Start {
    let mut start = json!({"prompt": "p", "supervised": true});
    start
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    serde_json::from_value(start).unwrap()
}

#[test]
fn a_worker_naming_no_launch_gets_the_task_s_worker_launch() {
    let mut start = supervised_start(json!({}));
    let worker = tsumugi_model::TryAs::parse("claude:opus").unwrap();
    with_task_worker(&mut start, "/task".into(), &worker).unwrap();
    assert_eq!(start.dir, Some("/task".into()));
    assert_eq!(start.profile, Some("claude".parse().unwrap()));
    assert_eq!(start.model.as_deref(), Some("opus"));
    assert_eq!(start.agent, None);
    assert!(start.preset.is_none());
}

#[test]
fn a_worker_runs_at_the_task_s_worker_effort_unless_it_names_one() {
    let worker = tsumugi_model::TryAs {
        effort: Some("xhigh".into()),
        ..tsumugi_model::TryAs::parse("claude:opus").unwrap()
    };
    let mut start = supervised_start(json!({}));
    with_task_worker(&mut start, "/task".into(), &worker).unwrap();
    assert_eq!(start.effort.as_deref(), Some("xhigh"));
    let mut start = supervised_start(json!({"effort": "low"}));
    with_task_worker(&mut start, "/task".into(), &worker).unwrap();
    assert_eq!(start.effort.as_deref(), Some("low"));
}

#[test]
fn a_worker_s_explicit_agent_profile_model_or_tier_win_over_the_task_s_worker_launch() {
    let worker = tsumugi_model::TryAs::parse("claude:opus").unwrap();
    for named in [
        json!({"agent": "antigravity"}),
        json!({"profile": "antigravity"}),
        json!({"model": "gemini-4"}),
        json!({"tier": "light"}),
    ] {
        let mut start = supervised_start(named.clone());
        let asked = start.clone();
        with_task_worker(&mut start, "/task".into(), &worker).unwrap();
        assert_eq!(start.dir, Some("/task".into()), "{named}");
        assert_eq!(
            (&start.agent, &start.profile, &start.model, &start.preset),
            (&asked.agent, &asked.profile, &asked.model, &asked.preset),
            "{named}"
        );
    }
}

#[test]
fn a_blocking_wait_is_as_long_as_asked_up_to_an_hour() {
    use std::time::Duration;
    let seconds = Duration::from_secs;
    assert_eq!(waiting_limit(None), seconds(300));
    assert_eq!(waiting_limit(Some(150)), seconds(150));
    assert_eq!(waiting_limit(Some(100_000)), seconds(3600));
}

#[tokio::test]
async fn stopping_a_turn_saves_its_worktree_for_details() {
    let (dir, context, mut caller, _) = conversation_watch("snapshots");
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo)
            .status()
            .unwrap()
            .success()
    );
    caller.cwd = repo.clone();
    caller.terminal = Some(0x5a31);
    crate::turn_snapshots::prepare(&context.root, caller.id, &repo)
        .await
        .unwrap();
    std::fs::write(repo.join("made"), "completed turn\n").unwrap();

    lifecycle(&context, &caller, &lifecycle_of("Stop", None))
        .await
        .unwrap();

    let points = tsumugi_vcs::turn_snapshots::TurnSnapshots::new(&repo, caller.id)
        .list()
        .await
        .unwrap();
    assert_eq!(
        points.iter().map(|point| point.number).collect::<Vec<_>>(),
        [0, 1]
    );
}

fn approval_of(text: &str, timeout_seconds: u64) -> protocol::ConnectorApproval {
    protocol::ConnectorApproval {
        question: tsumugi_protocol::ChoiceQuestion {
            header: "Google Drive".into(),
            text: text.into(),
            options: ["Allow once", "Don't allow"]
                .into_iter()
                .map(|label| tsumugi_protocol::ChoiceOption {
                    label: label.into(),
                    about: String::new(),
                })
                .collect(),
            // Whatever the proxy says, the question takes one listed option.
            multiple: true,
            allows_own: true,
        },
        timeout_seconds,
    }
}

#[tokio::test]
async fn a_connectors_approval_is_held_for_the_callers_session_until_it_is_answered() {
    let (_dir, context, mut caller, _) = conversation_watch("approval");
    caller.terminal = Some(0x5a41);
    let session = tsumugi_model::daemon::hex(0x5a41);
    let asking = {
        let (context, caller) = (context.clone(), caller.clone());
        tokio::spawn(async move {
            connector_approval(&context, &caller, approval_of("Trash report.docx?", 30)).await
        })
    };
    let active = loop {
        if let Some(active) = crate::approvals::active(&session) {
            break active;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    };
    assert_eq!(active.questions.len(), 1);
    assert_eq!(active.questions[0].text, "Trash report.docx?");
    assert!(!active.questions[0].multiple && !active.questions[0].allows_own);
    let crate::questions::Source::ConnectorProxy(id, _) = active.source else {
        panic!("not a proxy's question");
    };

    crate::approvals::answer(&session, &id, 2).unwrap();

    let answered = asking.await.unwrap().unwrap();
    assert_eq!(answered, json!({"picked": 2}));
    assert!(!crate::approvals::holds(&session));
}

#[tokio::test]
async fn an_approval_nobody_answers_ends_when_its_time_is_up_and_leaves_no_question() {
    let (_dir, context, mut caller, _) = conversation_watch("approval");
    caller.terminal = Some(0x5a42);
    let answered = connector_approval(&context, &caller, approval_of("Trash it?", 0))
        .await
        .unwrap();
    assert_eq!(answered, json!({"picked": null}));
    assert!(!crate::approvals::holds(&tsumugi_model::daemon::hex(
        0x5a42
    )));
}

#[tokio::test]
async fn an_approval_with_no_choice_or_from_a_session_outside_a_terminal_is_refused() {
    let (_dir, context, mut caller, _) = conversation_watch("approval");
    let mut none = approval_of("Trash it?", 30);
    none.question.options.clear();
    caller.terminal = Some(0x5a43);
    let error = connector_approval(&context, &caller, none)
        .await
        .unwrap_err();
    assert_eq!(error.code, Code::Invalid);
    caller.terminal = None;
    let error = connector_approval(&context, &caller, approval_of("Trash it?", 30))
        .await
        .unwrap_err();
    assert_eq!(error.code, Code::Refused);
}

#[tokio::test]
async fn a_session_that_is_no_bots_has_no_connectors_for_a_proxy_declared_to_serve_it() {
    let (_dir, context, caller, _) = conversation_watch("scope");
    let scope = connector_scope(&context, &caller).await.unwrap();
    assert_eq!(
        scope,
        json!({"bot": null, "connectors": [], "mcp_servers": []})
    );
}

#[tokio::test]
async fn the_servers_of_the_bot_a_session_runs_as_reach_past_its_home_chat() {
    let (_dir, context, caller, _) = conversation_watch("scope");
    let worker = caller.clone();
    context
        .call(move |store| {
            store.create_project("p", "P", "")?;
            store.create_bot("b", "p", "Scout", "", None, None)?;
            store.set_bot_mcp_server("b", "s1", true)?;
            let mut worker = worker;
            worker.started_as = Some("b".into());
            assert_eq!(
                store.bot_running(&worker)?.map(|bot| bot.mcp_servers),
                Some(vec!["s1".to_owned()])
            );
            worker.started_as = Some("gone".into());
            assert_eq!(store.bot_running(&worker)?, None);
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        connector_scope(&context, &caller).await.unwrap()["mcp_servers"],
        json!([])
    );
}

#[tokio::test]
async fn issue_start_303_force_closes_before_terminal_attachment() {
    let (_state, context, caller, _) = conversation_watch("lead");
    let child = opened_by(&context, &caller, &caller.cwd, None).await;
    let mut asked = target(&child);
    assert!(close(&context, &caller, asked.clone()).await.is_err());
    asked.force = true;
    close(&context, &caller, asked).await.unwrap();
    let id = child.id;
    context
        .call(move |store| {
            assert!(store.known(id)?.ended);
            assert!(store.attach(id, 42, None).is_err());
            Ok(())
        })
        .await
        .unwrap();
}
#[tokio::test]
#[cfg_attr(windows, ignore = "runs its terminal's program with /bin/sh")]
async fn issue_start_303_three_background_worktrees_start_during_reconciliation() {
    let (dir, mut context, caller, _) = conversation_watch("review");
    let environment = crate::environment::Environment::at("test", dir.path()).unwrap();
    let (daemon, _sockets) =
        crate::environment::run(Some(environment.clone()), serving_an_agent(dir.path())).await;
    context.daemon = daemon;
    context.settings = Arc::new(|| {
        let mut settings = Settings::parse("[governor]\nwait_seconds = 0\n").unwrap();
        let launch = &mut settings.profile_of_mut(Agent::Claude).launch;
        launch.command = vec!["/bin/sh".into(), "-c".into(), "read answer".into()];
        launch.via_shell = false;
        Ok(settings)
    });
    let repo = crate::testing::repository(dir.path());
    crate::environment::run(Some(environment), async {
        let launch = async |title: &str| {
            let issue = saved(&context, &caller, title, &repo).await;
            let request = serde_json::from_value(json!({
                "issue": issue, "name": title, "worktree": true,
                "background": true, "agent": "claude"
            }))
            .unwrap();
            let result = start(&context, &caller, request).await.unwrap();
            serde_json::from_value::<protocol::Started>(result).unwrap()
        };
        let starts = async { tokio::join!(launch("one"), launch("two"), launch("three")) };
        let follow = async {
            loop {
                context
                    .call(|store| store.follow_local_issues(&[]))
                    .await
                    .unwrap();
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        };
        let (a, b, c) = tokio::select! {
            results = starts => results,
            () = follow => unreachable!(),
        };
        let mut dirs = std::collections::HashSet::new();
        for started in [a, b, c, launch("one").await] {
            assert!(dirs.insert(started.dir));
            let session = context
                .call(move |store| store.known(started.id))
                .await
                .unwrap();
            assert!(session.terminal.is_some());
        }
    })
    .await;
}

/// Settings whose one Claude account keeps 20% of its Session limit.
fn guarded() -> Settings {
    let mut settings = Settings::parse("[governor]\nwait_seconds = 0\n").unwrap();
    let launch = &mut settings.profile_of_mut(Agent::Claude).launch;
    launch.command = vec!["/bin/sh".into(), "-c".into(), "read answer".into()];
    launch.via_shell = false;
    settings
}

/// Have Claude's account read as `percent` used.
fn read_usage(context: &super::Context, percent: f64) {
    context.watched.usage_readings().settle(
        &tsumugi_protocol::Account {
            agent: Agent::Claude,
            home: None,
        },
        std::time::Instant::now(),
        Some(vec![tsumugi_model::usage::Limit {
            window: tsumugi_model::usage::Window::Session,
            percent,
            resets_ms: Some(crate::delegation::now_ms() + 60_000),
            severity: tsumugi_model::usage::Severity::Normal,
        }]),
    );
}

#[tokio::test]
#[cfg_attr(windows, ignore = "runs its terminal's program with /bin/sh")]
async fn a_worker_is_held_and_its_opener_told_once_it_started() {
    let (dir, mut context, caller, _) = conversation_watch("review");
    let environment = crate::environment::Environment::at("test", dir.path()).unwrap();
    let (daemon, _sockets) =
        crate::environment::run(Some(environment.clone()), serving_an_agent(dir.path())).await;
    context.daemon = daemon;
    context.settings = Arc::new(|| Ok(guarded()));
    let work = dir.path().join("repo");
    std::fs::create_dir(&work).unwrap();
    read_usage(&context, 86.0);

    crate::environment::run(Some(environment), async {
        let answered = start(&context, &caller, plain_start(&work)).await.unwrap();
        let held: protocol::StartHeld = serde_json::from_value(answered).unwrap();
        assert!(held.held);
        assert!(held.note.contains("14%"), "{}", held.note);
        let sessions = context.call(|store| store.sessions()).await.unwrap();
        assert_eq!(sessions.len(), 1);

        // Still short, it stays held.
        release_held(&context).await.unwrap();
        assert_eq!(context.watched.host().work().tree().held_starts.len(), 1);

        read_usage(&context, 10.0);
        release_held(&context).await.unwrap();
        assert!(context.watched.host().work().tree().held_starts.is_empty());
        let opener = caller.id;
        let told = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let messages = context
                    .call(move |store| store.messages_of(opener))
                    .await
                    .unwrap();
                if let Some(message) = messages.into_iter().next() {
                    return message.body;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert!(told.starts_with("held_start_started"), "{told}");
        let sessions = context.call(|store| store.sessions()).await.unwrap();
        assert_eq!(sessions.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_worker_of_an_opener_that_ended_is_dropped() {
    let (dir, mut context, caller, _) = conversation_watch("review");
    context.settings = Arc::new(|| Ok(guarded()));
    read_usage(&context, 86.0);
    let mut asked = plain_start(dir.path());
    asked.agent = Some(Agent::Claude);
    start(&context, &caller, asked).await.unwrap();
    let opener = caller.id;
    context.call(move |store| store.end(opener)).await.unwrap();

    release_held(&context).await.unwrap();

    assert!(
        context
            .call(|store| store.held_starts())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(context.watched.host().work().tree().held_starts.is_empty());
}

#[tokio::test]
async fn home_handoff_only_the_successor_can_close_and_direct_inherited_work() {
    let (dir, context, peer, _) = conversation_watch("peer");
    let (environment, old) = in_a_home_chat(&context, dir.path());
    crate::environment::run(Some(environment), async {
        let child = opened_by(&context, &old, dir.path(), None).await;
        let other = registered(
            &context,
            None,
            &tsumugi_model::bot::home(&crate::projects::projects_root(), "p1", "b3"),
            None,
        )
        .await;
        context.store.lock().unwrap().end(old.id).unwrap();
        let current = registered(&context, None, &old.cwd, None).await;
        let forced = protocol::CloseSession {
            force: true,
            ..target(&child)
        };
        for stranger in [&peer, &other] {
            assert!(close(&context, stranger, forced.clone()).await.is_err());
        }
        assert!(
            !super::super::stopping::needs_plan(&context.store.lock().unwrap(), current.id, &[])
                .unwrap()
        );
        context
            .store
            .lock()
            .unwrap()
            .send(current.id, child.id, "wrap up")
            .unwrap();
        let message = super::super::stopping::waiting(&context, &child)
            .await
            .unwrap()
            .unwrap();
        assert!(message.contains("opener"), "{message}");
        assert!(
            close(&context, &current, target(&child))
                .await
                .unwrap_err()
                .message
                .contains("terminal")
        );
        close(&context, &current, forced).await.unwrap();
    })
    .await;
}

#[tokio::test]
async fn closing_a_live_leader_after_its_work_completes_the_task() {
    let (dir, context, _, _) = conversation_watch("peer");
    let (environment, owner) = in_a_home_chat(&context, dir.path());
    let task = queued_by(&environment, &context, &owner, json!({"issue":"1"})).await;
    crate::environment::run(Some(environment), async {
        let leader = registered(&context, None, &task.dir, None).await;
        {
            let mut store = context.store.lock().unwrap();
            store.begin_local_issue(&task.id).unwrap();
            store.attach_local_issue(&task.id, leader.id).unwrap();
            store
                .follow_local_issues(&[tsumugi_model::testing::session("leader")
                    .delegation(leader.id)
                    .state(tsumugi_model::State::Working)
                    .build()])
                .unwrap();
        }
        close(
            &context,
            &owner,
            protocol::CloseSession {
                force: true,
                ..target(&leader)
            },
        )
        .await
        .unwrap();
        let mut store = context.store.lock().unwrap();
        store.follow_local_issues(&[]).unwrap();
        assert_eq!(
            store.local_issue_named(&task.id).unwrap().1.state,
            tsumugi_model::LocalIssueState::Done
        );
    })
    .await;
}

#[tokio::test]
async fn home_handoff_requesters_put_away_exited_leaders_without_completing_their_tasks() {
    for (switch, screen) in [(false, false), (false, true), (true, true)] {
        let (dir, context, peer, _) = conversation_watch("peer");
        let (environment, old) = in_a_home_chat(&context, dir.path());
        let task = queued_by(&environment, &context, &old, json!({"issue":"1"})).await;
        crate::environment::run(Some(environment), async {
            let work = tempfile::tempdir().unwrap();
            let repo = crate::testing::repository(work.path());
            std::fs::write(repo.join("draft"), "changes").unwrap();
            let leader = registered(&context, None, &repo, None).await;
            {
                let mut store = context.store.lock().unwrap();
                store.begin_local_issue(&task.id).unwrap();
                store.attach_local_issue(&task.id, leader.id).unwrap();
                let mut shown = tsumugi_model::testing::session("leader")
                    .state(tsumugi_model::State::Working)
                    .build();
                shown.delegation = Some(leader.id);
                store.follow_local_issues(&[shown]).unwrap();
                if switch {
                    store.end(old.id).unwrap();
                }
            }
            let owner = if switch {
                registered(&context, None, &old.cwd, None).await
            } else {
                old.clone()
            };
            context
                .store
                .lock()
                .unwrap()
                .send(owner.id, leader.id, "wrap up")
                .unwrap();
            let message = super::super::stopping::waiting(&context, &leader)
                .await
                .unwrap()
                .unwrap();
            assert!(message.contains("requester"), "{message}");
            let exit = screen.then(|| tsumugi_model::Exit {
                at_ms: 2,
                tail: "lost connection".into(),
            });
            context.store.lock().unwrap().exit(leader.id, exit).unwrap();
            if switch {
                context
                    .store
                    .lock()
                    .unwrap()
                    .follow_local_issues(&[])
                    .unwrap();
            }
            assert!(
                close(
                    &context,
                    &peer,
                    protocol::CloseSession {
                        force: true,
                        ..target(&leader)
                    }
                )
                .await
                .is_err()
            );
            assert!(
                close(&context, &owner, target(&leader))
                    .await
                    .unwrap_err()
                    .message
                    .contains("uncommitted")
            );
            drop(work);
            close(&context, &owner, target(&leader)).await.unwrap();
            assert!(
                close(&context, &owner, target(&leader))
                    .await
                    .unwrap_err()
                    .message
                    .contains("ended already")
            );
            let mut store = context.store.lock().unwrap();
            store.follow_local_issues(&[]).unwrap();
            let failed = store.local_issue_named(&task.id).unwrap().1;
            assert_eq!(failed.state, tsumugi_model::LocalIssueState::Failed);
            if screen {
                assert!(failed.error.unwrap().contains("lost connection"));
            }
            store.done_local_issue(&task.id).unwrap();
            assert_eq!(
                store.local_issue_named(&task.id).unwrap().1.state,
                tsumugi_model::LocalIssueState::Done
            );
        })
        .await;
    }
}

#[tokio::test]
async fn project_secrets_require_the_callers_own_unambiguous_project() {
    use tsumugi_protocol::{TreeChange, testing::listed};
    let (dir, context, mut caller, _) = conversation_watch("secrets");
    caller.terminal = Some(354);
    let session = tsumugi_model::testing::session("354")
        .cwd(dir.path())
        .delegation(caller.id)
        .build();
    context.watched.record([TreeChange::Listed {
        listed: Box::new(listed().repo(dir.path()).session(session).build()),
    }]);
    assert!(
        project_secrets(&context, &caller, None)
            .await
            .unwrap_err()
            .message
            .contains("no project")
    );
    for project in ["354-primary", "354-secondary"] {
        let path = dir.path().to_owned();
        context
            .call(move |db| {
                db.create_project(project, project, "")?;
                db.add_project_repository(project, "repo", &path, None)?;
                Ok(())
            })
            .await
            .unwrap();
        let result = project_secrets(&context, &caller, None).await;
        if project == "354-primary" {
            assert_eq!(result.unwrap(), json!([]));
        } else {
            assert_eq!(result.unwrap_err().code, Code::Refused);
        }
    }
}

#[tokio::test]
async fn moving_to_another_projects_repository_grants_neither_secret_tool() {
    use tsumugi_protocol::{TreeChange, testing::listed};
    let (dir, context, mut caller, _) = conversation_watch("moved");
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    for (project, path) in [("354-a", a.clone()), ("354-b", b.clone())] {
        std::fs::create_dir(&path).unwrap();
        context
            .call(move |db| {
                db.create_project(project, project, "")?;
                db.add_project_repository(project, "repo", &path, None)?;
                Ok(())
            })
            .await
            .unwrap();
    }
    caller.terminal = Some(354);
    caller.started_in = Some(a.clone());
    caller.cwd = b.clone();
    let session = tsumugi_model::testing::session("354")
        .started_in(a)
        .cwd(&b)
        .delegation(caller.id)
        .build();
    context.watched.record([TreeChange::Listed {
        listed: Box::new(listed().repo(b).session(session).build()),
    }]);
    let run = protocol::RunWithSecrets {
        program: "true".into(),
        args: vec![],
        secrets: vec!["TOKEN".into()],
        cwd: None,
        timeout_seconds: None,
    };
    for args in [None, Some(run)] {
        let err = project_secrets(&context, &caller, args).await.unwrap_err();
        assert_eq!(err.code, Code::Refused);
        assert!(err.message.contains("started"));
    }
}
