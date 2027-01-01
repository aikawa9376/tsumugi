use super::tests::{new, store};
use super::*;
use tsumugi_model::catch_up::{EventKind, PullFreshness};
use tsumugi_model::github::{LinkedPull, PullKey, PullStage};
use tsumugi_model::testing::{session, tree};
use tsumugi_model::{LocalIssueState, NewLocalIssue, State, TryAs, Wait};
use tsumugi_protocol::{Listed, TreeWork};

fn add(store: &mut Store, title: &str, project: Option<&str>, queue: bool) -> String {
    let id = SessionId::new().to_string();
    let issue = NewLocalIssue {
        id: id.clone(),
        dir: "/repo".into(),
        title: title.into(),
        body: "body".into(),
        project: project.map(str::to_owned),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
    };
    if queue {
        store
            .add_project_task(issue, TryAs::default(), TryAs::default(), None)
            .unwrap();
    } else {
        store.add_local_issue(issue).unwrap();
    }
    id
}

fn project(store: &Store, id: &str) {
    store
        .connection
        .execute(
            "INSERT INTO projects (id, name) VALUES (?1, 'Same name')",
            [id],
        )
        .unwrap();
}

fn events(
    read: &tsumugi_model::catch_up::Snapshot,
) -> impl Iterator<Item = &tsumugi_model::catch_up::Event> {
    read.projects.iter().flat_map(|p| &p.events)
}

fn work() -> TreeWork {
    TreeWork {
        listed: Some(Box::default()),
        ..Default::default()
    }
}

#[test]
fn catch_up_acknowledges_the_snapshot_boundary_across_restarts_and_keeps_later_events() {
    let (dir, mut store) = store();
    let path = dir.path().join("delegation/state.sqlite3");
    let empty = store.read_catch_up(&work()).unwrap();
    assert_eq!((empty.checkpoint, empty.through), (0, 0));
    assert_eq!(events(&empty).count(), 0);
    add(&mut store, "First", None, false);
    let shown = store.read_catch_up(&work()).unwrap();
    let mut another_client = Store::open(&path).unwrap();
    add(&mut another_client, "Second", None, false);
    store
        .connection
        .execute("UPDATE catch_up_events SET at_ms = 100", [])
        .unwrap();
    let both = store.read_catch_up(&work()).unwrap();
    assert_eq!(
        events(&both)
            .map(|e| (e.sequence, e.at_ms))
            .collect::<Vec<_>>(),
        [(2, 100), (1, 100)]
    );
    assert!(store.ack_catch_up(both.through + 1).is_err());
    let ack = another_client.ack_catch_up(shown.through).unwrap();
    assert_eq!((ack.checkpoint, ack.through), (1, 2));
    drop((store, another_client));

    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.ack_catch_up(shown.through).unwrap(), ack);
    assert_eq!(
        events(&store.read_catch_up(&work()).unwrap())
            .next()
            .unwrap()
            .sequence,
        2
    );
    store.ack_catch_up(2).unwrap();
    assert_eq!(store.ack_catch_up(1).unwrap().checkpoint, 2);
}

#[test]
fn catch_up_keeps_failed_and_completed_task_facts_with_latest_status_and_stable_destinations() {
    let (_, mut store) = store();
    project(&store, "one");
    project(&store, "two");
    let ordinary = add(&mut store, "An issue", None, false);
    let task = add(&mut store, "One task", Some("one"), true);
    add(&mut store, "A saved task", Some("two"), false);
    store.fail_local_issue(&task, "Failed once").unwrap();
    store
        .fail_local_issue(&task, "Duplicate attempt update")
        .unwrap();
    store.retry_local_issue(&task).unwrap();
    store.finish_merged_local_issue(&task).unwrap();
    store.finish_merged_local_issue(&task).unwrap();
    store.done_local_issue(&ordinary).unwrap();

    let read = store.read_catch_up(&work()).unwrap();
    assert_eq!(read.projects.len(), 3);
    let mut all = events(&read).collect::<Vec<_>>();
    all.sort_by_key(|event| event.sequence);
    assert_eq!(all.len(), 5);
    for (event, expected_kind, expected_state) in [
        (all[0], EventKind::IssueCreated, LocalIssueState::Open),
        (all[1], EventKind::IssueCreated, LocalIssueState::Queued),
        (all[2], EventKind::IssueCreated, LocalIssueState::Open),
        (all[3], EventKind::TaskFailed, LocalIssueState::Failed),
        (all[4], EventKind::TaskCompleted, LocalIssueState::Done),
    ] {
        let detail = event.issue.as_ref().unwrap();
        assert_eq!(event.kind, expected_kind);
        assert_eq!(detail.state_at_event, expected_state);
        assert!(detail.number > 0);
        if matches!(event.sequence, 2 | 4 | 5) {
            assert_eq!(detail.id, task);
            assert_eq!(detail.current_state, Some(LocalIssueState::Done));
        }
    }
    store.delete_local_issue(&ordinary).unwrap();
    assert!(events(&store.read_catch_up(&work()).unwrap()).any(|event| {
        let detail = event.issue.as_ref().unwrap();
        detail.id == ordinary && detail.current_state.is_none()
    }));
}

#[test]
fn catch_up_reports_lost_history_with_its_boundary_and_keeps_the_next_sequence() {
    let (_, mut store) = store();
    let retained = super::catch_up::RETAINED;
    store.connection.execute(
        "WITH RECURSIVE ids(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM ids WHERE i <= ?1)
         INSERT INTO catch_up_events (kind, at_ms, subject, title) SELECT 'session_failed', 500, i, 'fail' FROM ids",
        [retained],
    ).unwrap();
    let read = store.read_catch_up(&work()).unwrap();
    let lost = read.lost_through.unwrap();
    assert_eq!((lost.sequence, lost.at_ms), (1, 500));
    assert_eq!(events(&read).count() as u64, retained as u64);
    store.ack_catch_up(lost.sequence).unwrap();
    assert!(store.read_catch_up(&work()).unwrap().lost_through.is_none());
    add(&mut store, "Later", None, false);
    assert_eq!(
        store.read_catch_up(&work()).unwrap().through,
        retained as u64 + 2
    );
}

#[test]
fn catch_up_upgrade_begins_coverage_without_inventing_old_events() {
    let (dir, mut store) = super::tests::fresh_store();
    let path = dir.path().join("delegation/state.sqlite3");
    project(&store, "old");
    let task = add(&mut store, "Old task", Some("old"), true);
    store.finish_merged_local_issue(&task).unwrap();
    let mut pull = linked("ORG/Repo", PullStage::Open);
    store
        .keep_linked_pull(&task, Path::new("/repo"), "topic", "head", &pull)
        .unwrap();
    store
        .connection
        .execute_batch(
            "DROP TRIGGER catch_up_task_outcome;
         DROP TABLE catch_up_events;
         DROP TABLE catch_up_checkpoint;
         DROP TABLE catch_up_pulls;
         PRAGMA user_version = 39;",
        )
        .unwrap();
    drop(store);

    let mut store = Store::open(&path).unwrap();
    let read = store.read_catch_up(&work()).unwrap();
    assert!(read.coverage_started_at_ms > 0);
    assert_eq!(read.through, 0);
    assert_eq!(events(&read).count(), 0);
    pull.key.repository = "org/repo".into();
    store
        .observe_linked_pull(
            &pull.key,
            Some(&pull),
            std::time::Instant::now(),
            read.coverage_started_at_ms,
        )
        .unwrap();
    assert_eq!(store.read_catch_up(&work()).unwrap().through, 0);
    add(&mut store, "New issue", None, false);
    assert_eq!(store.read_catch_up(&work()).unwrap().through, 1);
}

fn linked(repository: &str, stage: PullStage) -> LinkedPull {
    LinkedPull {
        key: PullKey {
            repository: repository.into(),
            number: 17,
        },
        title: "Review this".into(),
        url: "https://github.com/ORG/Repo/pull/17".into(),
        stage: Some(stage),
        stale: false,
    }
}

#[test]
fn catch_up_tracks_one_normalized_pull_transition_and_reports_the_last_observation() {
    let (_, mut store) = store();
    let first = add(&mut store, "First", None, false);
    let second = add(&mut store, "Second", None, false);
    let draft = linked("ORG/Repo", PullStage::Draft);
    let ready = linked("org/repo", PullStage::Open);
    store
        .keep_linked_pull(&first, Path::new("/repo"), "topic", "head", &draft)
        .unwrap();
    let now = tsumugi_model::time::now_ms() + 100;
    let started = std::time::Instant::now();
    // Seconds apart: keeping a link stamps the real time, and a busy machine
    // can take more than some milliseconds to get there.
    let attempt = |after| started + Duration::from_secs(after);
    store
        .observe_linked_pull(&ready.key, Some(&ready), attempt(0), now + 1)
        .unwrap();
    store
        .keep_linked_pull(&second, Path::new("/repo"), "topic", "head", &ready)
        .unwrap();
    let request = linked("org/REPO", PullStage::ReviewRequested);
    store
        .observe_linked_pull(&request.key, Some(&request), attempt(10), now + 11)
        .unwrap();
    store
        .observe_linked_pull(&ready.key, None, attempt(20), now + 21)
        .unwrap();
    store
        .observe_linked_pull(&ready.key, Some(&ready), attempt(15), now + 25)
        .unwrap();

    let read = store.read_catch_up(&work()).unwrap();
    let pulls = events(&read)
        .filter(|e| e.kind == EventKind::PullReady)
        .collect::<Vec<_>>();
    assert_eq!(pulls.len(), 1);
    let status = pulls[0].pull.as_ref().unwrap();
    assert_eq!(status.key.repository, "org/repo");
    assert_eq!(status.url, ready.url);
    assert_eq!(status.current_stage, Some(PullStage::ReviewRequested));
    assert_eq!(
        status.freshness,
        PullFreshness::Failed {
            at_ms: now + 21,
            last_success_at_ms: Some(now + 11)
        }
    );

    let merged = linked("org/repo", PullStage::Merged);
    store
        .observe_linked_pull(&merged.key, Some(&merged), attempt(30), now + 31)
        .unwrap();
    let read = store.read_catch_up(&work()).unwrap();
    let pull = events(&read).find_map(|e| e.pull.as_ref()).unwrap();
    assert_eq!(pull.current_stage, Some(PullStage::Merged));
    assert_eq!(pull.freshness, PullFreshness::Observed { at_ms: now + 31 });

    store
        .observe_linked_pull(&ready.key, Some(&ready), attempt(40), now - 50)
        .unwrap();
    let read = store.read_catch_up(&work()).unwrap();
    let ready_again = events(&read)
        .filter(|e| e.kind == EventKind::PullReady)
        .collect::<Vec<_>>();
    assert_eq!(ready_again.len(), 2);
    assert!(ready_again[0].sequence > ready_again[1].sequence);
    assert_eq!(ready_again[0].at_ms, now - 50);
}

#[test]
fn catch_up_uses_live_dialogs_and_authoritative_replies_on_both_sides_of_ack() {
    let (_, mut store) = store();
    add(&mut store, "Earlier issue", None, false);
    let parent = SessionId::new();
    let live = tree()
        .session(
            session("worker dialog")
                .parent(parent)
                .state(State::Waiting(Wait::Input)),
        )
        .session(session("worker done").parent(parent).state(State::Done))
        .session(session("reply").state(State::Done))
        .session(session("report").state(State::Done))
        .session(
            session("rested")
                .state(State::Waiting(Wait::Input))
                .rest(tsumugi_model::Rest::Hibernated),
        )
        .build();
    let mut work = TreeWork {
        replies: Some(["reply".into(), "worker done".into(), "removed".into()].into()),
        listed: Some(Box::new(Listed {
            tree: live,
            ..Default::default()
        })),
        ..Default::default()
    };

    let read = store.read_catch_up(&work).unwrap();
    let questions = |r: &tsumugi_model::catch_up::Snapshot| {
        r.projects
            .iter()
            .flat_map(|p| &p.questions)
            .map(|q| q.session.clone())
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        questions(&read),
        ["reply".into(), "worker dialog".into()].into()
    );
    store.ack_catch_up(read.through).unwrap();
    let next = store.read_catch_up(&work).unwrap();
    assert_eq!(events(&next).count(), 0);
    assert_eq!(questions(&next), questions(&read));
    work.replies = None;
    assert_eq!(
        questions(&store.read_catch_up(&work).unwrap()),
        ["worker dialog".into()].into()
    );
    work.failing = Some("Cannot list sessions".into());
    assert!(store.read_catch_up(&work).is_err());
}

#[test]
fn catch_up_observes_standalone_failures_once_and_ignores_worker_and_leader_failures() {
    let (_, mut store) = store();
    project(&store, "one");
    let issue = add(&mut store, "Leader task", Some("one"), true);
    store.begin_local_issue(&issue).unwrap();
    let (leader, _) = store.register(new(None, "Leader")).unwrap();
    store.attach_local_issue(&issue, leader).unwrap();
    let build = |state| {
        tree()
            .session(session("leader").delegation(leader).state(State::Failed))
            .session(session("worker").parent(leader).state(State::Failed))
            .session(session("standalone").state(state))
            .build()
    };
    let mut observed = crate::catch_up::Failures::default();
    for (at, state) in [
        (1, State::Failed),
        (2, State::Working),
        (3, State::Failed),
        (4, State::Failed),
    ] {
        observed.look(&build(state), at);
    }
    store.record_catch_up_failures(observed.pending()).unwrap();
    let read = store.read_catch_up(&work()).unwrap();
    let failures = events(&read)
        .filter(|e| e.kind == EventKind::SessionFailed)
        .collect::<Vec<_>>();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].at_ms, 3);
    assert_eq!(failures[0].session.as_ref().unwrap().id, "standalone");
}

#[test]
fn catch_up_names_a_failed_session_by_the_code_it_keeps_once_it_ended() {
    let (_dir, mut store) = store();
    let record = store.register(new(None, "Fix")).unwrap().0;
    store.attach(record, 7, None).unwrap();
    store.end(record).unwrap();
    for subject in [crate::sessions::hex(7), "unknown".into()] {
        store
            .connection
            .execute(
                "INSERT INTO catch_up_events (kind, at_ms, subject, title) VALUES ('session_failed', 500, ?1, 'Fix')",
                [subject],
            )
            .unwrap();
    }

    let read = store.read_catch_up(&work()).unwrap();

    let codes: Vec<_> = events(&read)
        .map(|e| e.session.as_ref().unwrap())
        .map(|s| (s.current_state.clone(), s.code.clone()))
        .collect();
    let code = store.known(record).unwrap().code;
    assert_eq!(codes, [(None, None), (None, Some(code))]);
}

#[test]
fn catch_up_journal_and_source_changes_roll_back_together() {
    let (_, mut store) = store();
    project(&store, "one");
    let issue = add(&mut store, "Task", Some("one"), true);
    let draft = linked("org/repo", PullStage::Draft);
    store
        .keep_linked_pull(&issue, Path::new("/repo"), "topic", "head", &draft)
        .unwrap();
    store
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER broken_journal BEFORE INSERT ON catch_up_events BEGIN
             SELECT RAISE(ABORT, 'journal unavailable');
         END;",
        )
        .unwrap();

    let another = NewLocalIssue {
        id: SessionId::new().to_string(),
        dir: "/other".into(),
        title: "Another issue".into(),
        body: String::new(),
        project: None,
        priority: Default::default(),
        after: vec![],
        bot: None,
    };
    let id = another.id.clone();
    assert!(store.add_local_issue(another).is_err());
    assert!(store.local_issue_named(&id).is_err());
    assert!(store.fail_local_issue(&issue, "Task failed").is_err());
    assert_eq!(
        store.local_issue_named(&issue).unwrap().1.state,
        LocalIssueState::Queued
    );

    let ready = linked("org/repo", PullStage::Open);
    assert!(
        store
            .observe_linked_pull(
                &ready.key,
                Some(&ready),
                std::time::Instant::now(),
                tsumugi_model::time::now_ms()
            )
            .is_err()
    );
    assert_eq!(store.linked_pulls().unwrap()[&issue], [draft]);
    assert_eq!(store.read_catch_up(&work()).unwrap().through, 1);
}

#[test]
fn catch_up_dates_the_review_period_without_rewriting_it_for_an_older_acknowledgment() {
    let (_dir, mut store) = store();
    add(&mut store, "first", None, false);
    let first = store.read_catch_up(&work()).unwrap();
    assert_eq!(first.acknowledged_at_ms, None);
    assert!(first.snapshot_at_ms.unwrap() >= first.coverage_started_at_ms);
    store.ack_catch_up(first.through).unwrap();
    store
        .connection
        .execute("UPDATE catch_up_checkpoint SET acknowledged_at_ms = 5", [])
        .unwrap();
    store.ack_catch_up(first.through - 1).unwrap();
    let after = store.read_catch_up(&work()).unwrap();
    assert_eq!(after.acknowledged_at_ms, Some(5));
    assert!(after.snapshot_at_ms.unwrap() >= first.snapshot_at_ms.unwrap());
}

#[test]
fn catch_up_migrates_an_existing_checkpoint_without_inventing_its_confirmation_time() {
    let (dir, mut store) = super::tests::fresh_store();
    add(&mut store, "First", None, false);
    store.ack_catch_up(1).unwrap();
    store
        .connection
        .execute_batch(
            "ALTER TABLE catch_up_checkpoint DROP COLUMN acknowledged_at_ms;
         PRAGMA user_version = 40;",
        )
        .unwrap();
    drop(store);
    let restored = Store::open(&dir.path().join("delegation/state.sqlite3"))
        .unwrap()
        .read_catch_up(&work())
        .unwrap();
    assert_eq!(restored.checkpoint, 1);
    assert_eq!(restored.acknowledged_at_ms, None);
}

#[test]
fn a_held_start_that_asks_is_a_question_of_its_issues_project() {
    let (_dir, mut store) = store();
    add(&mut store, "First", None, false);
    let held = |id: &str, paused| tsumugi_protocol::HeldStart {
        id: tsumugi_protocol::HeldStart::id_of(id),
        name: "First".into(),
        issue: Some("First".into()),
        opener: None,
        profile: "Claude".into(),
        agent: tsumugi_model::Agent::Claude,
        window: tsumugi_model::usage::Window::Session,
        left: 14,
        resets_ms: None,
        paused,
        no_configured_fallbacks: false,
        question: tsumugi_protocol::QuestionRead {
            wait: 1,
            questions: Vec::new(),
            secrets: Vec::new(),
        },
    };
    let work = TreeWork {
        held_starts: vec![held("1", false), held("2", true)],
        ..work()
    };
    let read = store.read_catch_up(&work).unwrap();
    let asked: Vec<_> = read
        .projects
        .iter()
        .flat_map(|group| &group.questions)
        .map(|question| question.session.as_str())
        .collect();
    assert_eq!(asked, ["held-1"]);
}

#[test]
fn catch_up_counts_a_previous_reply_once_and_another_tidy_cannot_restore_it_after_ack() {
    use tsumugi_model::catch_up::PreviousReply;
    let (_dir, mut store) = store();
    project(&store, "p");
    let mut reply = PreviousReply {
        bot: "Reviewer".into(),
        at_ms: 10,
        text: "Done".into(),
        tidy: true,
        code: SessionCode::random(),
    };
    let read = |store: &mut Store, reply: &PreviousReply| {
        store
            .read_with_replies(&work(), vec![("p".into(), reply.clone())])
            .unwrap()
    };
    let first = read(&mut store, &reply);
    assert_eq!(first.projects[0].previous_replies, [reply.clone()]);
    assert_eq!(first.projects[0].project.as_ref().unwrap().id, "p");
    assert!(first.through > first.checkpoint);
    assert_eq!(read(&mut store, &reply).through, first.through);
    assert!(store.read_catch_up(&work()).unwrap().projects.is_empty());
    store.ack_catch_up(first.through).unwrap();
    reply.code = SessionCode::random();
    assert!(read(&mut store, &reply).projects.is_empty());
    reply.at_ms = store
        .read_catch_up(&work())
        .unwrap()
        .acknowledged_at_ms
        .unwrap();
    assert!(read(&mut store, &reply).projects.is_empty());
    reply.at_ms += 60_000;
    let ahead = read(&mut store, &reply);
    assert_eq!(ahead.projects[0].previous_replies, [reply.clone()]);
    store.ack_catch_up(ahead.through).unwrap();
    assert!(read(&mut store, &reply).projects.is_empty());
}
