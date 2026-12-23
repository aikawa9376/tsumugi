use super::super::tests::{new, store};
use super::*;
use tsumugi_model::catch_up::EventKind;
use tsumugi_model::{LocalIssueState, State};

const MINUTE: u64 = 60_000;
/// Past every rest counted from the epoch.
const NOW: u64 = 1_000 * MINUTE;

fn listed() -> tsumugi_protocol::TreeWork {
    tsumugi_protocol::TreeWork {
        listed: Some(Box::default()),
        ..Default::default()
    }
}

fn with_bot() -> (tempfile::TempDir, Store) {
    let (dir, mut store) = store();
    store.create_project("p1", "Shop", "").unwrap();
    store.create_bot("b1", "p1", "Ops", "", None, None).unwrap();
    (dir, store)
}

fn trigger(source: TriggerSource) -> Trigger {
    Trigger {
        enabled: true,
        ..Trigger::new("p1", source, "b1")
    }
}

fn failed(events: &[&str]) -> Happened {
    Happened {
        source: TriggerSource::GithubCheckFailed,
        subject: subject("O/R", 7),
        url: "https://github.com/o/r/pull/7".into(),
        events: events
            .iter()
            .map(|name| (format!("check:abc:{name}"), name.to_string()))
            .collect(),
        repository: Some("/src/shop".into()),
        base: Some("abc".into()),
    }
}

fn fire(store: &mut Store, happened: &Happened, now_ms: u64) -> Option<String> {
    let (_, events) = store.due_trigger("p1", happened, now_ms).unwrap()?;
    store
        .queue_trigger_run(
            "p1",
            happened,
            &events,
            ("#7 failed check", "body".into()),
            now_ms,
        )
        .unwrap()
}

/// Start the run `issue` with a leader, as the queue does.
fn lead(store: &mut Store, issue: &str) -> SessionId {
    store.claim_local_issues().unwrap();
    let (leader, _) = store.register(new(None, "leader")).unwrap();
    store.attach_local_issue(issue, leader).unwrap();
    let bound = store.run_joined(Some(issue), None, None).unwrap().unwrap();
    store.join_run(leader, &bound, true).unwrap();
    leader
}

fn follow(store: &mut Store, leader: SessionId, state: State) {
    let mut session = tsumugi_model::testing::session("leader").build();
    session.delegation = Some(leader);
    session.state = state;
    store.follow_local_issues(&[session]).unwrap();
}

/// End `leader`, whose task the host then sees over.
fn end(store: &mut Store, leader: SessionId) {
    follow(store, leader, State::Working);
    store.end(leader).unwrap();
    store.follow_local_issues(&[]).unwrap();
}

fn state_of(store: &Store, issue: &str) -> LocalIssueState {
    store.local_issue_named(issue).unwrap().1.state
}

#[test]
fn a_trigger_is_off_until_it_is_turned_on() {
    let (_dir, mut store) = with_bot();
    let off = Trigger::new("p1", TriggerSource::GithubCheckFailed, "b1");
    store.set_trigger(&off).unwrap();
    assert_eq!(store.project("p1").unwrap().triggers, [off]);
    assert_eq!(fire(&mut store, &failed(&["build"]), NOW), None);

    let on = trigger(TriggerSource::GithubCheckFailed);
    store.set_trigger(&on).unwrap();
    assert_eq!(store.projects().unwrap()[0].triggers, [on]);
    let run = fire(&mut store, &failed(&["build"]), NOW).unwrap();
    let (_, task) = store.local_issue_named(&run).unwrap();
    assert_eq!(task.bot.as_deref(), Some("b1"));
    assert_eq!(task.project.as_deref(), Some("p1"));
    assert_eq!(task.state, LocalIssueState::Queued);
    assert_eq!(task.title, "#7 failed check");
}

#[test]
fn a_project_without_a_trigger_starts_nothing() {
    let (_dir, mut store) = with_bot();
    store.create_project("p2", "Other", "").unwrap();
    store
        .set_trigger(&trigger(TriggerSource::GithubReviewComment))
        .unwrap();
    // One for another event of the same project, and one of another project.
    assert!(
        store
            .due_trigger("p1", &failed(&["build"]), NOW)
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .due_trigger("p2", &failed(&["build"]), NOW)
            .unwrap()
            .is_none()
    );
    assert!(store.local_issues().unwrap().is_empty());
    assert!(store.project("p2").unwrap().triggers.is_empty());
}

#[test]
fn the_same_event_starts_one_run_across_restarts() {
    let (dir, mut store) = with_bot();
    let at_once = Trigger {
        cooldown_minutes: 0,
        ..trigger(TriggerSource::GithubCheckFailed)
    };
    store.set_trigger(&at_once).unwrap();
    let run = fire(&mut store, &failed(&["build"]), NOW).unwrap();
    let leader = lead(&mut store, &run);
    end(&mut store, leader);
    drop(store);

    let mut store = Store::open(&dir.path().join("delegation/state.sqlite3")).unwrap();
    assert_eq!(fire(&mut store, &failed(&["build"]), NOW + MINUTE), None);
    // Two readings that found it due together queue it once.
    let both = failed(&["build", "lint"]);
    let (_, events) = store
        .due_trigger("p1", &both, NOW + MINUTE)
        .unwrap()
        .unwrap();
    assert_eq!(events, ["check:abc:lint"]);
    let queue = |store: &mut Store| {
        store
            .queue_trigger_run("p1", &both, &events, ("t", "b".into()), NOW + MINUTE)
            .unwrap()
    };
    assert!(queue(&mut store).is_some());
    assert!(queue(&mut store).is_none());
    assert_eq!(store.local_issues().unwrap().len(), 2);
}

#[test]
fn events_wait_while_the_trigger_rests_and_then_start_one_run() {
    let (_dir, mut store) = with_bot();
    store
        .set_trigger(&trigger(TriggerSource::GithubCheckFailed))
        .unwrap();
    let run = fire(&mut store, &failed(&["build"]), NOW).unwrap();
    let leader = lead(&mut store, &run);
    end(&mut store, leader);

    let later = failed(&["build", "lint", "test"]);
    assert_eq!(fire(&mut store, &later, NOW + 29 * MINUTE), None);
    let next = fire(&mut store, &later, NOW + 30 * MINUTE).unwrap();
    assert_eq!(
        store.trigger_run(&next).unwrap().unwrap().items,
        ["lint", "test"]
    );
    assert_eq!(store.local_issues().unwrap().len(), 2);
}

#[test]
fn events_wait_while_a_run_is_unfinished() {
    let (_dir, mut store) = with_bot();
    let at_once = Trigger {
        cooldown_minutes: 0,
        ..trigger(TriggerSource::GithubCheckFailed)
    };
    store.set_trigger(&at_once).unwrap();
    let run = fire(&mut store, &failed(&["build"]), NOW).unwrap();
    let next = failed(&["lint"]);
    assert_eq!(fire(&mut store, &next, NOW + MINUTE), None, "it is queued");
    let leader = lead(&mut store, &run);
    assert_eq!(fire(&mut store, &next, NOW + MINUTE), None, "it runs");
    end(&mut store, leader);
    assert!(fire(&mut store, &next, NOW + MINUTE).is_some());
}

#[test]
fn one_bot_answers_an_event_and_deleting_it_removes_the_trigger() {
    let (_dir, mut store) = with_bot();
    store
        .create_bot("b2", "p1", "Desk", "", None, None)
        .unwrap();
    let source = TriggerSource::GithubCheckFailed;
    store.set_trigger(&trigger(source)).unwrap();
    let moved = Trigger {
        bot: "b2".into(),
        mode: TriggerMode::DraftFix,
        ..trigger(source)
    };
    store.set_trigger(&moved).unwrap();
    assert_eq!(store.triggers("p1").unwrap(), [moved]);
    store.delete_bot("b1").unwrap();
    assert_eq!(store.triggers("p1").unwrap().len(), 1);
    store.delete_bot("b2").unwrap();
    assert!(store.triggers("p1").unwrap().is_empty());
    assert_eq!(fire(&mut store, &failed(&["build"]), NOW), None);

    // A bot of another project cannot be named, nor a rest past the longest.
    store.create_project("p2", "Other", "").unwrap();
    store
        .create_bot("b3", "p2", "Else", "", None, None)
        .unwrap();
    let foreign = Trigger {
        bot: "b3".into(),
        ..trigger(source)
    };
    assert_eq!(store.set_trigger(&foreign).unwrap_err().code, Code::Refused);
}

#[test]
fn an_archived_project_starts_nothing() {
    let (_dir, mut store) = with_bot();
    store
        .set_trigger(&trigger(TriggerSource::GithubCheckFailed))
        .unwrap();
    store.archive_project("p1", true).unwrap();
    assert_eq!(fire(&mut store, &failed(&["build"]), NOW), None);
}

#[test]
fn a_run_binds_its_leader_its_workers_and_a_resumed_session_and_no_other() {
    let (_dir, mut store) = with_bot();
    let drafts = Trigger {
        mode: TriggerMode::DraftFix,
        ..trigger(TriggerSource::GithubCheckFailed)
    };
    store.set_trigger(&drafts).unwrap();
    let run = fire(&mut store, &failed(&["build"]), NOW).unwrap();
    assert_eq!(
        store.trigger_base(&run).unwrap(),
        Some(("/src/shop".into(), "abc".into()))
    );
    let leader = lead(&mut store, &run);
    let bound = store.run_of(leader).unwrap().unwrap();
    assert_eq!(
        (bound.issue.as_str(), bound.mode),
        (run.as_str(), TriggerMode::DraftFix)
    );

    let worker = store.run_joined(None, Some(leader), None).unwrap();
    assert_eq!(worker.as_ref(), Some(&bound));
    store.learn_conversation(leader, "talk").unwrap();
    assert_eq!(
        store.run_joined(None, None, Some("talk")).unwrap(),
        Some(bound)
    );

    let (other, _) = store.register(new(None, "mine")).unwrap();
    assert_eq!(store.run_of(other).unwrap(), None);
    assert_eq!(
        store.run_joined(None, Some(other), Some("else")).unwrap(),
        None
    );

    // Changing the trigger later does not loosen or tighten a run under way.
    store
        .set_trigger(&trigger(TriggerSource::GithubCheckFailed))
        .unwrap();
    assert_eq!(
        store.run_of(leader).unwrap().unwrap().mode,
        TriggerMode::DraftFix
    );
}

#[test]
fn a_run_reports_to_catch_up_with_its_pull_request_and_checks() {
    let (_dir, mut store) = with_bot();
    store
        .set_trigger(&trigger(TriggerSource::GithubCheckFailed))
        .unwrap();
    let run = fire(&mut store, &failed(&["build", "lint"]), NOW).unwrap();
    let leader = lead(&mut store, &run);
    assert!(store.owes_run_report(leader).unwrap());
    let (stranger, _) = store.register(new(None, "mine")).unwrap();
    assert!(!store.report_run(stranger, true, "x", NOW).unwrap());
    assert!(!store.owes_run_report(stranger).unwrap());
    assert!(store.report_run(leader, true, " ", NOW).is_err());
    assert!(
        store
            .report_run(leader, true, "A missing import", NOW)
            .unwrap()
    );
    assert!(!store.owes_run_report(leader).unwrap());
    end(&mut store, leader);
    assert_eq!(state_of(&store, &run), LocalIssueState::Done);

    let read = store.read_catch_up(&listed()).unwrap();
    let events: Vec<_> = read.projects.iter().flat_map(|p| &p.events).collect();
    let ended = events
        .iter()
        .find(|event| event.kind == EventKind::TaskCompleted)
        .unwrap();
    let told = ended.trigger.as_ref().unwrap();
    assert_eq!(told.url, "https://github.com/o/r/pull/7");
    assert_eq!(told.subject, "o/r#7");
    assert_eq!(told.items, ["build", "lint"]);
    assert_eq!(told.report.as_ref().unwrap().summary, "A missing import");
    let queued = events
        .iter()
        .find(|event| event.kind == EventKind::IssueCreated)
        .unwrap();
    assert_eq!(queued.trigger.as_ref().unwrap().report, None);
}

#[test]
fn a_run_reported_as_failed_fails_its_task_once_and_starts_over_without_the_report() {
    let (_dir, mut store) = with_bot();
    store
        .set_trigger(&trigger(TriggerSource::GithubCheckFailed))
        .unwrap();
    let run = fire(&mut store, &failed(&["build"]), NOW).unwrap();
    let leader = lead(&mut store, &run);
    store.report_run(leader, false, "No access", NOW).unwrap();
    end(&mut store, leader);
    assert_eq!(state_of(&store, &run), LocalIssueState::Failed);
    let read = store.read_catch_up(&listed()).unwrap();
    let kinds: Vec<_> = read
        .projects
        .iter()
        .flat_map(|p| &p.events)
        .map(|event| event.kind)
        .collect();
    assert_eq!(kinds, [EventKind::TaskFailed, EventKind::IssueCreated]);

    store.retry_local_issue(&run).unwrap();
    let again = lead(&mut store, &run);
    assert!(store.owes_run_report(again).unwrap());
    let active = store.active_runs().unwrap();
    assert_eq!((active[0].leader, active[0].reported_ms), (again, None));
}

#[test]
fn an_ordinary_task_carries_no_trigger() {
    let (_dir, mut store) = with_bot();
    let id = SessionId::new().to_string();
    store
        .add_local_issue(NewLocalIssue {
            id: id.clone(),
            dir: "/repo".into(),
            title: "Mine".into(),
            body: "body".into(),
            project: Some("p1".into()),
            priority: Default::default(),
            after: Vec::new(),
            bot: Some("b1".into()),
        })
        .unwrap();
    assert_eq!(store.trigger_run(&id).unwrap(), None);
    assert_eq!(store.run_joined(Some(&id), None, None).unwrap(), None);
    let read = store.read_catch_up(&listed()).unwrap();
    assert!(
        read.projects
            .iter()
            .flat_map(|p| &p.events)
            .all(|e| e.trigger.is_none())
    );
}

#[test]
fn what_stood_before_a_trigger_was_turned_on_starts_nothing() {
    let (_dir, mut store) = with_bot();
    let failing = |names: &[&str]| {
        let mut inbox = Inbox::default();
        inbox.refresh(tsumugi_vcs::github::PullComments {
            failures: names
                .iter()
                .map(|name| tsumugi_vcs::github::FailedCheck {
                    id: name.to_string(),
                    name: name.to_string(),
                    url: "https://github.com/o/r/runs/1".into(),
                    summary: String::new(),
                })
                .collect(),
            head: tsumugi_vcs::github::PullCommentHead {
                pull: tsumugi_model::github::LinkedPull {
                    key: tsumugi_model::github::PullKey {
                        repository: "o/r".into(),
                        number: 7,
                    },
                    title: "Change".into(),
                    url: "https://github.com/o/r/pull/7".into(),
                    stage: None,
                    stale: false,
                },
                state: tsumugi_model::PullState::Open,
                head_repository: None,
                head_branch: "work".into(),
                base_branch: "main".into(),
                head_commit: "abc".into(),
            },
            viewer: None,
            threads: Vec::new(),
            reviews: Vec::new(),
            comments: Vec::new(),
        });
        inbox
    };
    let key = tsumugi_model::github::PullKey {
        repository: "o/r".into(),
        number: 7,
    };
    store
        .keep_pull_request_inbox(&key, &failing(&["build"]))
        .unwrap();
    let on = trigger(TriggerSource::GithubCheckFailed);
    store.set_trigger(&on).unwrap();
    assert_eq!(fire(&mut store, &failed(&["build"]), NOW), None);

    // Changing a trigger that is on forgets nothing that came since.
    store
        .keep_pull_request_inbox(&key, &failing(&["build", "lint"]))
        .unwrap();
    store
        .set_trigger(&Trigger {
            mode: TriggerMode::DraftFix,
            ..on
        })
        .unwrap();
    let run = fire(&mut store, &failed(&["build", "lint"]), NOW).unwrap();
    assert_eq!(store.trigger_run(&run).unwrap().unwrap().items, ["lint"]);
}
