use super::tests::{new, store};
use super::*;
use crate::delegation::budget::Limits;
use tsumugi_model::{ConversationStats, Tokens};

fn saw(turns: u64, tokens: Option<u64>, model: &str) -> ConversationStats {
    ConversationStats {
        user_turns: turns,
        tokens: tokens.map(|input| Tokens {
            input,
            output: input,
            ..Tokens::default()
        }),
        model: Some(model.into()),
        ..ConversationStats::default()
    }
}

#[test]
fn a_database_predating_budgets_leaves_existing_sessions_unrestricted() {
    let (dir, mut store) = super::tests::fresh_store();
    let (id, _) = store.register(new(None, "existing")).unwrap();
    store
        .connection
        .execute_batch("DROP TABLE usage_budgets; PRAGMA user_version = 36;")
        .unwrap();
    drop(store);
    let reopened = Store::open(&dir.path().join("delegation/state.sqlite3")).unwrap();
    assert_eq!(schema(&reopened.connection).unwrap(), SCHEMA_VERSION);
    assert!(!reopened.has_budget(id).unwrap());
}

#[test]
fn a_supervised_worker_finishes_its_last_allowed_turn_and_waits_for_its_opener() {
    let (_dir, mut store) = store();
    let (opener, _) = store.register(new(None, "opener")).unwrap();
    let (peer, _) = store.register(new(None, "peer")).unwrap();
    let worker = new(Some(opener), "worker");
    let limits = Limits {
        turns: Some(1),
        ..Limits::default()
    };
    let (id, _) = store.register_with_limits(worker, limits).unwrap();
    store.supervise(id).unwrap();

    let first = &saw(1, Some(10), "claude-opus-4-7");
    assert!(
        store
            .observe_budget(id, "chat", first, false)
            .unwrap()
            .is_none()
    );
    let stop = store
        .observe_budget(id, "chat", first, true)
        .unwrap()
        .unwrap();
    assert!(stop.contains("1 / 1 turns"), "{stop}");
    assert!(
        store
            .observe_budget(id, "chat", first, true)
            .unwrap()
            .is_none()
    );

    let (notice, _) = store.take_next(opener).unwrap().unwrap();
    assert_eq!(notice.sender, Some(id));
    assert!(
        notice.body.contains("event: usage_limit"),
        "{}",
        notice.body
    );
    assert!(store.take_next(opener).unwrap().is_none());

    store.send(peer, id, "Wait for this").unwrap();
    assert!(store.next_undelivered(id).unwrap().is_none());
    assert!(store.take_next(id).unwrap().is_none());
    let resume = store.send(opener, id, "Continue").unwrap();
    assert!(store.budget_stop(id).unwrap().is_none());
    // The last turn can still be listed after the supervisor has renewed
    // the budget, before its continuation reaches the agent.
    let mut shown = tsumugi_model::testing::session("worker")
        .state(tsumugi_model::State::Done)
        .build();
    shown.delegation = Some(id);
    store.follow_workers(&[shown], &Default::default()).unwrap();
    assert!(store.take_next(opener).unwrap().is_none());
    assert_eq!(store.take_next(id).unwrap().unwrap().0.id, resume);
    assert!(store.take_next(id).unwrap().is_none());
    assert!(
        store
            .observe_budget(id, "chat", first, false)
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .observe_budget(id, "chat", first, true)
            .unwrap()
            .is_some()
    );
}

#[test]
fn a_prompt_typed_to_a_stopped_session_grants_an_equal_budget() {
    let (_dir, mut store) = store();
    let worker = new(None, "leader");
    let limits = Limits {
        turns: Some(2),
        ..Limits::default()
    };
    let (id, _) = store.register_with_limits(worker, limits).unwrap();
    assert!(
        store
            .observe_budget(id, "chat", &saw(2, None, ""), true)
            .unwrap()
            .is_some()
    );
    assert!(
        store
            .observe_budget(id, "chat", &saw(3, None, ""), true)
            .unwrap()
            .is_none()
    );
    assert!(store.budget_stop(id).unwrap().is_none());
    assert!(
        store
            .observe_budget(id, "chat", &saw(4, None, ""), true)
            .unwrap()
            .is_some()
    );
}

#[test]
fn tokens_and_priced_cost_reach_their_own_limits() {
    for (limits, observed, expected) in [
        (
            Limits {
                tokens: Some(8),
                ..Limits::default()
            },
            saw(1, Some(4), "unpriced"),
            "8 / 8 tokens",
        ),
        (
            Limits {
                cost_usd: Some(30.0),
                ..Limits::default()
            },
            saw(1, Some(1_000_000), "claude-opus-4-7"),
            "$30 / $30 estimated",
        ),
    ] {
        let (_dir, mut store) = store();
        let worker = new(None, "leader");
        let (id, _) = store.register_with_limits(worker, limits).unwrap();
        let stop = store
            .observe_budget(id, "chat", &observed, false)
            .unwrap()
            .unwrap();
        assert!(stop.contains(expected), "{stop}");
    }
}

#[test]
fn missing_tokens_and_unpriced_models_do_not_reach_a_cost_limit() {
    let (_dir, mut store) = store();
    let worker = new(None, "leader");
    let limits = Limits {
        cost_usd: Some(1.0),
        ..Limits::default()
    };
    let (id, _) = store.register_with_limits(worker, limits).unwrap();
    let mixed = ConversationStats {
        token_pricing: Some(tsumugi_model::TokenPricing::Unattributed),
        ..saw(4, Some(2_000_000), "claude-opus-4-7")
    };
    for stats in [
        saw(1, None, "claude-opus-4-7"),
        saw(2, Some(1_000_000), "unpriced"),
        saw(3, Some(1_001_000), "claude-opus-4-7"),
        mixed,
    ] {
        assert!(
            store
                .observe_budget(id, "chat", &stats, true)
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn the_limit_and_blocked_delivery_survive_a_work_host_restart() {
    let (dir, mut store) = store();
    let opener = store.register(new(None, "opener")).unwrap().0;
    let id = store
        .register_with_limits(
            new(Some(opener), "worker"),
            Limits {
                tokens: Some(2),
                ..Limits::default()
            },
        )
        .unwrap()
        .0;
    store.supervise(id).unwrap();
    let stats = &saw(1, Some(1), "unpriced");
    assert!(
        store
            .observe_budget(id, "chat", stats, true)
            .unwrap()
            .is_some()
    );
    drop(store);

    let mut store = Store::open(&dir.path().join("delegation/state.sqlite3")).unwrap();
    assert!(store.budget_stop(id).unwrap().is_some());
    assert!(
        store
            .observe_budget(id, "chat", stats, true)
            .unwrap()
            .is_none()
    );
    assert!(store.take_next(opener).unwrap().is_some());
    assert!(store.take_next(opener).unwrap().is_none());
    store.send(opener, id, "Go on").unwrap();
    assert!(store.take_next(id).unwrap().is_some());
}

#[test]
fn per_launch_limits_inherit_when_omitted_and_zero_disables_one() {
    let defaults = tsumugi_core::settings::DelegationSettings {
        worker_max_turns: Some(7),
        worker_max_tokens: Some(1_000),
        worker_max_cost_usd: Some(0.5),
        ..Default::default()
    };
    let limits = Limits {
        turns: None,
        tokens: Some(0),
        cost_usd: Some(1.0),
    }
    .resolve(&defaults);
    assert_eq!(
        limits,
        Limits {
            turns: Some(7),
            tokens: None,
            cost_usd: Some(1.0)
        }
    );
}

#[test]
fn a_task_leader_waits_at_its_limit_and_its_requester_can_continue_it() {
    let (dir, mut store) = store();
    store.create_project("p1", "Test project", "").unwrap();
    let requester = store.register(new(None, "requester")).unwrap().0;
    let task = tsumugi_model::NewLocalIssue {
        id: SessionId::new().to_string(),
        dir: dir.path().to_path_buf(),
        title: "Lead the task".into(),
        body: "Watch the workers".into(),
        project: Some("p1".into()),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
    };
    let id = task.id.clone();
    store
        .add_project_task(
            task,
            Default::default(),
            Default::default(),
            Some(&Asker {
                session: requester,
                bot: None,
            }),
        )
        .unwrap();
    store.claim_local_issues().unwrap();
    let leader = store
        .register_with_limits(
            new(None, "leader"),
            Limits {
                turns: Some(1),
                ..Limits::default()
            },
        )
        .unwrap()
        .0;
    store.attach_local_issue(&id, leader).unwrap();

    let stats = &saw(1, None, "");
    assert!(
        store
            .observe_budget(leader, "chat", stats, true)
            .unwrap()
            .is_some()
    );
    let notice = store.take_next(requester).unwrap().unwrap().0;
    assert_eq!(notice.sender, Some(leader));
    assert!(
        notice.body.contains("event: usage_limit"),
        "{}",
        notice.body
    );
    let mut shown = tsumugi_model::testing::session("leader")
        .state(tsumugi_model::State::Done)
        .build();
    shown.delegation = Some(leader);
    store
        .follow_local_issues_judging(&[shown], Some(&Default::default()))
        .unwrap();
    assert_eq!(
        store.local_issues().unwrap()[0].state,
        tsumugi_model::LocalIssueState::Waiting
    );

    store.send(requester, leader, "Continue").unwrap();
    assert!(store.budget_stop(leader).unwrap().is_none());
    assert!(store.take_next(leader).unwrap().is_some());
}

#[test]
fn home_handoff_routes_usage_notices_and_renewals_for_both_kinds_of_work() {
    let (dir, mut store) = store();
    store.create_project("p1", "Project", "").unwrap();
    store
        .create_bot("b1", "p1", "Reviewer", "", None, None)
        .unwrap();
    let chat = |name| {
        let mut chat = new(None, name);
        chat.cwd = tsumugi_model::bot::home(&crate::projects::projects_root(), "p1", "b1");
        chat
    };
    let old = store.register(chat("old")).unwrap().0;
    let issue = requesters::tests::queue(
        &dir,
        &mut store,
        Some(&Asker {
            session: old,
            bot: Some("b1".into()),
        }),
    );
    store.begin_local_issue(&issue).unwrap();
    let limits = || Limits {
        turns: Some(1),
        ..Default::default()
    };
    let worker = store
        .register_with_limits(new(Some(old), "worker"), limits())
        .unwrap()
        .0;
    store.supervise(worker).unwrap();
    let leader = store
        .register_with_limits(new(None, "leader"), limits())
        .unwrap()
        .0;
    store.attach_local_issue(&issue, leader).unwrap();
    let delayed = store
        .register_with_limits(new(Some(old), "delayed"), limits())
        .unwrap()
        .0;
    store.supervise(delayed).unwrap();
    store.end(old).unwrap();
    store
        .observe_budget(delayed, "chat", &saw(1, None, ""), true)
        .unwrap();
    store.follow_workers(&[], &Default::default()).unwrap();
    let current = store.register(chat("current")).unwrap().0;
    for _ in 0..2 {
        store.follow_workers(&[], &Default::default()).unwrap();
    }
    let pending = store.take_next(current).unwrap().unwrap().0;
    assert_eq!(pending.sender, Some(delayed));
    assert!(pending.body.contains("usage_limit"));
    assert!(store.take_next(current).unwrap().is_none());
    for id in [worker, leader] {
        store
            .observe_budget(id, "chat", &saw(1, None, ""), true)
            .unwrap();
        let notice = store.take_next(current).unwrap().unwrap().0;
        assert_eq!(notice.sender, Some(id));
        assert!(notice.body.contains("usage_limit"));
        store.send(current, id, "continue").unwrap();
        assert!(store.budget_stop(id).unwrap().is_none());
    }
}
