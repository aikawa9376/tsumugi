use super::tests::{bodies, new, register, store};
use super::*;
use tsumugi_model::TerminalProgram;

#[test]
fn a_session_never_registered_is_not_known() {
    let (_dir, store) = store();

    let error = store.known(SessionId::new()).unwrap_err();

    assert_eq!(error, Error::new(Code::NotFound, "the session is unknown"));
}

#[test]
fn watching_ends_only_abandoned_starts_on_reopen_and_after_a_launch_drops() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite3");
    let mut store = Store::open(&path).unwrap();
    let parent = register(&mut store, None, "parent");
    store.attach(parent, 42, None).unwrap();
    let ghost = register(&mut store, Some(parent), "ghost");
    assert!(crate::rollup::has_work(
        parent,
        &store.sessions().unwrap(),
        &[]
    ));
    let interrupted = register(&mut store, None, "interrupted");
    store.interrupt(interrupted).unwrap();
    let rested = register(&mut store, None, "rested");
    store.exit(rested, None).unwrap();
    drop(store);

    let mut store = Store::open(&path).unwrap();
    let records = store.watched_records().unwrap();
    assert!(records.iter().any(|s| s.id == ghost && s.ended));
    assert!(!crate::rollup::has_work(parent, &records, &[]));
    assert!(!store.known(parent).unwrap().ended);
    assert!(store.known(interrupted).unwrap().interrupted);
    assert_eq!(store.known(rested).unwrap().rest, Some(Rest::Exited));

    let (id, token, claim) = store
        .register_launch(
            new(Some(parent), "setup"),
            Limits::default(),
            None,
            None,
            LaunchAttributes::default(),
        )
        .unwrap();
    store.watched_records().unwrap();
    assert_eq!(store.authenticate(&token).unwrap(), id);
    drop(claim);
    store.watched_records().unwrap();
    assert!(store.known(id).unwrap().ended);
    assert!(store.authenticate(&token).is_err());
}

#[test]
fn a_registered_session_is_known() {
    let (_dir, mut store) = store();
    let id = register(&mut store, None, "opened");

    assert_eq!(store.known(id).unwrap().id, id);
}

#[test]
fn a_registered_session_acts_with_its_credential_and_no_other() {
    let (_dir, mut store) = store();
    let (id, token) = store.register(new(None, "opener")).unwrap();

    assert_eq!(store.authenticate(&token).unwrap(), id);
    assert_eq!(
        store.authenticate("forged").unwrap_err().code,
        Code::Refused
    );
}

#[test]
fn a_session_that_has_ended_no_longer_acts() {
    let (_dir, mut store) = store();
    let (id, token) = store.register(new(None, "opener")).unwrap();
    store.end(id).unwrap();

    assert_eq!(store.authenticate(&token).unwrap_err().code, Code::Refused);
}

#[test]
fn a_session_opened_by_another_opens_sessions_too() {
    let (_dir, mut store) = store();
    let first = register(&mut store, None, "first");
    let second = register(&mut store, Some(first), "second");

    let third = register(&mut store, Some(second), "third");

    assert_eq!(store.session(third).unwrap().unwrap().parent, Some(second));
}

#[test]
fn messages_reach_their_recipient_in_the_order_sent() {
    let (_dir, mut store) = store();
    let a = register(&mut store, None, "a");
    let b = register(&mut store, None, "b");
    store.send(a, b, "first").unwrap();
    store.send(a, b, "second").unwrap();

    assert_eq!(bodies(&mut store, b), ["first", "second"]);
    assert_eq!(bodies(&mut store, a), Vec::<String>::new());
}

#[test]
fn two_sessions_that_began_with_a_consult_are_stopped_after_a_bounded_exchange() {
    let (_dir, mut store) = store();
    let a = register(&mut store, None, "a");
    let b = register(&mut store, None, "b");
    store.consult(a, b, "what is the release flow?").unwrap();
    for n in 1..EXCHANGE_LIMIT {
        let (from, to) = if n % 2 == 1 { (b, a) } else { (a, b) };
        store.send(from, to, &format!("turn {n}")).unwrap();
    }
    // The last turn of the exchange is the limit; both ways are refused.
    for (from, to) in [(a, b), (b, a)] {
        assert_eq!(
            store.send(from, to, "again").unwrap_err().code,
            Code::Refused
        );
        assert_eq!(
            store.consult(from, to, "again").unwrap_err().code,
            Code::Refused
        );
    }
}

#[test]
fn an_exchange_that_began_with_no_consult_is_not_bounded() {
    let (_dir, mut store) = store();
    let a = register(&mut store, None, "a");
    let b = register(&mut store, None, "b");
    for _ in 0..(EXCHANGE_LIMIT * 2) {
        store.send(a, b, "progress").unwrap();
    }
}

#[test]
fn an_exchange_of_other_sessions_does_not_count_and_old_turns_age_out() {
    let (_dir, mut store) = store();
    let a = register(&mut store, None, "a");
    let b = register(&mut store, None, "b");
    let c = register(&mut store, None, "c");
    for _ in 0..EXCHANGE_LIMIT {
        store.consult(a, b, "q").unwrap();
    }
    assert!(store.consult(a, b, "q").is_err());
    // a and c are not the pair a and b are.
    store.consult(a, c, "q").unwrap();
    let later = crate::delegation::now_ms() + EXCHANGE_WINDOW_MS + 1;
    assert_eq!(store.exchanged(a, b, later).unwrap(), 0);
}

#[test]
fn a_delivered_message_is_not_handed_over_again() {
    let (_dir, mut store) = store();
    let a = register(&mut store, None, "a");
    let b = register(&mut store, None, "b");
    let id = store.send(a, b, "once").unwrap();
    store.delivered(id).unwrap();

    assert_eq!(store.next_undelivered(b).unwrap(), None);
}

#[test]
fn any_session_can_message_an_unrelated_one() {
    let (_dir, mut store) = store();
    let opener = register(&mut store, None, "opener");
    let opened = register(&mut store, Some(opener), "opened");
    let other = register(&mut store, None, "other");

    store
        .send(opened, other, "I am about to rebase main")
        .unwrap();

    assert_eq!(bodies(&mut store, other), ["I am about to rebase main"]);
}

#[test]
fn a_session_that_has_ended_cannot_be_sent_to() {
    let (_dir, mut store) = store();
    let a = register(&mut store, None, "a");
    let b = register(&mut store, None, "b");
    store.end(b).unwrap();

    assert_eq!(store.send(a, b, "hello").unwrap_err().code, Code::Refused);
}

#[test]
fn a_message_to_no_known_session_is_refused() {
    let (_dir, mut store) = store();
    let a = register(&mut store, None, "a");

    assert_eq!(
        store.send(a, SessionId::new(), "hello").unwrap_err().code,
        Code::NotFound
    );
}

#[test]
fn a_message_without_words_is_refused() {
    let (_dir, mut store) = store();
    let a = register(&mut store, None, "a");
    let b = register(&mut store, None, "b");

    assert_eq!(store.send(a, b, "  ").unwrap_err().code, Code::Invalid);
}

#[test]
fn ending_a_session_leaves_the_sessions_it_opened_running() {
    let (_dir, mut store) = store();
    let opener = register(&mut store, None, "opener");
    let opened = register(&mut store, Some(opener), "opened");

    store.end(opener).unwrap();

    assert!(!store.session(opened).unwrap().unwrap().ended);
}

#[test]
fn the_session_that_opened_another_hears_nothing_of_how_it_starts_or_ends() {
    let (_dir, mut store) = store();
    let opener = register(&mut store, None, "opener");
    let opened = register(&mut store, Some(opener), "opened");

    assert!(store.set_readiness(opened, Readiness::Waiting).unwrap());
    assert!(!store.set_readiness(opened, Readiness::Waiting).unwrap());
    assert!(store.set_readiness(opened, Readiness::Ready).unwrap());
    store.end(opened).unwrap();

    assert!(store.messages_of(opener).unwrap().is_empty());
}

#[test]
fn however_many_sessions_opened_by_sessions_run_one_more_is_recorded() {
    let (_dir, mut store) = store();
    let opener = register(&mut store, None, "opener");
    let other = register(&mut store, None, "in another repository");
    for n in 0..8 {
        register(&mut store, Some(other), &format!("other {n}"));
    }

    assert!(store.register(new(Some(opener), "one more")).is_ok());
}

#[test]
fn what_a_session_sent_and_received_is_listed_newest_first() {
    let (_dir, mut store) = store();
    let a = register(&mut store, None, "a");
    let b = register(&mut store, None, "b");
    let c = register(&mut store, None, "c");
    store.send(a, b, "to b").unwrap();
    store.send(c, a, "to a").unwrap();
    store.send(b, c, "not a's").unwrap();

    let listed: Vec<_> = store
        .messages_of(a)
        .unwrap()
        .into_iter()
        .map(|message| message.body)
        .collect();

    assert_eq!(listed, ["to a", "to b"]);
}

#[test]
fn a_session_keeps_the_settings_it_was_launched_with() {
    let (_dir, mut store) = store();
    let mut launch = Settings::default();
    launch
        .profile_of_mut(Agent::Claude)
        .claude_mut()
        .unwrap()
        .model = "opus".into();
    let (id, _) = store
        .register(NewSession {
            launch,
            ..new(None, "opener")
        })
        .unwrap();

    let kept = store.launch(id).unwrap().unwrap();
    assert_eq!(
        kept.profile_of(Agent::Claude).claude().unwrap().model,
        "opus"
    );
}

#[test]
fn a_retired_scope_is_recovered_from_the_store_for_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("state.sqlite3");
    let git_dir = dir.path().join("repo/.git");
    let session;
    {
        let mut store = Store::open(&db).unwrap();
        session = register(&mut store, None, "review");
        store
            .connection
            .execute_batch("DROP TABLE turn_snapshot_scopes; PRAGMA user_version = 35;")
            .unwrap();
    }
    {
        let mut store = Store::open(&db).unwrap();
        assert_eq!(schema(&store.connection).unwrap(), SCHEMA_VERSION);
        assert!(
            store
                .keep_turn_scope(session, &git_dir, dir.path())
                .unwrap()
        );
        assert!(store.retired_turn_scopes().unwrap().is_empty());
        store.end(session).unwrap();
    }
    let store = Store::open(&db).unwrap();
    assert_eq!(store.retired_turn_scopes().unwrap(), [(session, git_dir)]);
}

#[test]
fn a_task_that_ends_retires_its_turn_snapshots_even_while_its_session_runs() {
    let (_dir, mut store) = store();
    let session = register(&mut store, None, "review");
    let issue_id = SessionId::new().to_string();
    let issue = tsumugi_model::NewLocalIssue {
        id: issue_id.clone(),
        dir: "/repo".into(),
        title: "Task".into(),
        body: "Review the worktree".into(),
        project: None,
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
    };
    store.add_local_issue(issue).unwrap();
    store.begin_local_issue(&issue_id).unwrap();
    store.attach_local_issue(&issue_id, session).unwrap();
    let git_dir = Path::new("/repo/.git");
    assert!(
        store
            .keep_turn_scope(session, git_dir, Path::new("/repo"))
            .unwrap()
    );
    store.fail_local_issue(&issue_id, "Stopped").unwrap();
    assert!(!store.known(session).unwrap().ended);
    assert_eq!(
        store.retired_turn_scopes().unwrap(),
        [(session, git_dir.to_path_buf())]
    );
    store.retired_turn_scope(session, git_dir).unwrap();
    assert!(store.retired_turn_scopes().unwrap().is_empty());
    store.delete_local_issue(&issue_id).unwrap();
    assert!(
        !store
            .keep_turn_scope(session, git_dir, Path::new("/repo"))
            .unwrap()
    );
}

#[test]
fn a_session_keeps_the_profile_and_the_folder_it_started_from() {
    let (_dir, mut store) = store();
    let (id, _) = store
        .register(NewSession {
            agent: Agent::Codex,
            profile: "codex-review".parse().unwrap(),
            home: Some("/w".into()),
            ..new(None, "review")
        })
        .unwrap();

    let kept = store.session(id).unwrap().unwrap();
    assert_eq!(
        (kept.profile.as_str(), kept.home.as_deref()),
        ("codex-review", Some(Path::new("/w")))
    );
    assert_eq!(store.sessions().unwrap()[0], kept);
}

#[test]
fn a_session_keeps_the_model_and_the_permissions_it_started_with() {
    let (_dir, mut store) = store();
    let (id, _) = store
        .register(NewSession {
            model: Some("opus".into()),
            permissions: AgentPermissions::ReadOnly,
            ..new(None, "reader")
        })
        .unwrap();

    let kept = store.known(id).unwrap();
    assert_eq!(kept.model.as_deref(), Some("opus"));
    assert_eq!(kept.permissions, AgentPermissions::ReadOnly);
}

#[test]
fn a_session_keeps_whether_a_person_gave_its_name() {
    let (_dir, mut store) = store();
    let (given, _) = store
        .register(NewSession {
            name_given: true,
            ..new(None, "fixer")
        })
        .unwrap();
    let made = register(&mut store, None, "fix-tests");

    assert!(store.known(given).unwrap().name_given);
    assert!(!store.known(made).unwrap().name_given);
}

#[test]
fn a_session_moved_works_in_its_new_worktree_and_keeps_where_it_started() {
    let (_dir, mut store) = store();
    let id = register(&mut store, None, "fix");
    store.move_to(id, Path::new("/repo-wt/fix")).unwrap();
    let moved = store.known(id).unwrap();
    assert_eq!(
        (moved.cwd.as_path(), moved.started_in.as_deref()),
        (Path::new("/repo-wt/fix"), Some(Path::new("/repo")))
    );
    assert_eq!(moved.started_dir(), Path::new("/repo"));
    store.move_to(id, Path::new("/repo")).unwrap();
    let back = store.known(id).unwrap();
    assert_eq!(
        (back.cwd.as_path(), back.started_in),
        (Path::new("/repo"), None)
    );
    let unknown = SessionId::new();
    assert!(store.move_to(unknown, Path::new("/x")).is_err());
}

#[test]
fn a_session_renamed_keeps_its_new_name_and_who_gave_it() {
    let (_dir, mut store) = store();
    let id = register(&mut store, None, "fix-tests");
    store.attach(id, 7, None).unwrap();

    store.rename(id, "テストの修正", false).unwrap();
    let kept = store.known(id).unwrap();
    assert_eq!(
        (kept.name.as_str(), kept.name_given),
        ("テストの修正", false)
    );

    store.rename_terminal(7, "fixer", true).unwrap();
    let kept = store.known(id).unwrap();
    assert_eq!((kept.name.as_str(), kept.name_given), ("fixer", true));
    // A terminal no session is recorded in renames nothing.
    store.rename_terminal(8, "other", true).unwrap();
}

#[test]
fn a_name_handed_back_is_kept_as_one_its_agent_may_change() {
    let (_dir, mut store) = store();
    let id = register(&mut store, None, "fix-tests");
    store.attach(id, 7, None).unwrap();
    store.rename_terminal(7, "fixer", true).unwrap();

    store.hand_back_name(id).unwrap();

    let kept = store.known(id).unwrap();
    assert_eq!((kept.name.as_str(), kept.name_given), ("fixer", false));
}

#[test]
fn a_session_keeps_the_terminal_host_its_terminal_ran_in() {
    let (_dir, mut store) = store();
    let id = register(&mut store, None, "a");
    store.attach(id, 7, Some("gen-1".into())).unwrap();

    let kept = store.known(id).unwrap();
    assert_eq!(kept.terminal, Some(7));
    assert_eq!(kept.generation.as_deref(), Some("gen-1"));
}

#[test]
fn an_interrupted_session_has_ended_and_waits_to_be_brought_back() {
    let (_dir, mut store) = store();
    let (id, token) = store.register(new(None, "a")).unwrap();
    let other = register(&mut store, None, "b");
    store.interrupt(id).unwrap();
    store.end(other).unwrap();

    let kept = store.known(id).unwrap();
    assert!(kept.ended && kept.interrupted);
    assert_eq!(store.authenticate(&token).unwrap_err().code, Code::Refused);
    let waiting: Vec<_> = store
        .interrupted()
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(waiting, [id]);
}

#[test]
fn a_session_that_already_ended_is_not_interrupted_after() {
    let (_dir, mut store) = store();
    let id = register(&mut store, None, "a");
    store.end(id).unwrap();
    store.interrupt(id).unwrap();

    assert!(!store.known(id).unwrap().interrupted);
}

#[test]
fn an_interrupted_session_brought_back_or_let_go_waits_no_more() {
    let (_dir, mut store) = store();
    let back = register(&mut store, None, "back");
    let gone = register(&mut store, None, "gone");
    store.interrupt(back).unwrap();
    store.interrupt(gone).unwrap();
    let by = register(&mut store, None, "back");

    store.brought_back(back, by).unwrap();
    store.let_go(gone).unwrap();

    assert!(store.interrupted().unwrap().is_empty());
    assert_eq!(store.known(back).unwrap().brought_back_by, Some(by));
    assert!(store.known(gone).unwrap().ended);
}

#[test]
fn a_session_whose_program_exited_has_ended_and_stays_to_be_restarted() {
    let (_dir, mut store) = store();
    let (id, token) = store.register(new(None, "a")).unwrap();
    let ended = register(&mut store, None, "b");
    store.end(ended).unwrap();
    store.exit(id, None).unwrap();
    store.exit(ended, None).unwrap();

    let kept = store.known(id).unwrap();
    assert!(kept.ended && !kept.interrupted);
    assert_eq!(kept.rest, Some(Rest::Exited));
    assert_eq!(store.authenticate(&token).unwrap_err().code, Code::Refused);
    assert_eq!(
        store
            .rested()
            .unwrap()
            .into_iter()
            .map(|s| s.id)
            .collect::<Vec<_>>(),
        [id],
        "one ended by Tsumugi stays ended"
    );
}

#[test]
fn how_a_program_left_is_kept_with_the_session_until_it_is_restarted() {
    let (_dir, mut store) = store();
    let (back, closed, plain) = (
        register(&mut store, None, "back"),
        register(&mut store, None, "closed"),
        register(&mut store, None, "plain"),
    );
    let exit = tsumugi_model::Exit {
        at_ms: 9,
        tail: "gemini: boom".into(),
    };
    store.exit(back, Some(exit.clone())).unwrap();
    store.exit(closed, Some(exit.clone())).unwrap();
    store.exit(plain, None).unwrap();

    assert_eq!(store.known(back).unwrap().exit, Some(exit.clone()));
    assert_eq!(store.known(plain).unwrap().exit, None);
    let by = register(&mut store, None, "back");
    store.brought_back(back, by).unwrap();
    store.let_go(closed).unwrap();
    assert_eq!(store.known(back).unwrap().exit, None);
    let closed = store.known(closed).unwrap();
    assert_eq!((closed.rest, closed.exit), (None, Some(exit)));
}

#[test]
fn a_session_stopped_to_sleep_has_ended_and_stays_listed_as_hibernated() {
    let (_dir, mut store) = store();
    let id = register(&mut store, None, "a");

    store.hibernate(id).unwrap();

    let kept = store.known(id).unwrap();
    assert!(kept.ended && !kept.interrupted);
    assert_eq!(kept.rest, Some(Rest::Hibernated));
    assert_eq!(store.rested().unwrap().len(), 1);
    let sender = register(&mut store, None, "b");
    assert_eq!(
        store.send(sender, id, "hello").unwrap_err().code,
        Code::Refused,
        "a message is sent to what woke it, not to the record that slept"
    );
}

#[test]
fn a_session_whose_program_could_not_be_stopped_to_sleep_runs_on() {
    let (_dir, mut store) = store();
    let id = register(&mut store, None, "a");
    store.hibernate(id).unwrap();

    store.stay_awake(id).unwrap();

    let kept = store.known(id).unwrap();
    assert!(!kept.ended);
    assert_eq!(kept.rest, None);
    let gone = register(&mut store, None, "b");
    store.exit(gone, None).unwrap();
    store.stay_awake(gone).unwrap();
    assert!(store.known(gone).unwrap().ended, "one that exited stays so");
}

#[test]
fn a_session_that_exited_and_was_restarted_or_closed_rests_no_more() {
    let (_dir, mut store) = store();
    let back = register(&mut store, None, "back");
    let closed = register(&mut store, None, "closed");
    store.exit(back, None).unwrap();
    store.exit(closed, None).unwrap();
    let by = register(&mut store, None, "back");

    store.brought_back(back, by).unwrap();
    store.let_go(closed).unwrap();

    assert!(store.rested().unwrap().is_empty());
    assert_eq!(store.known(back).unwrap().brought_back_by, Some(by));
    assert_eq!(store.known(back).unwrap().rest, None);
}

#[test]
fn a_terminal_is_kept_until_it_ends_and_one_interrupted_waits() {
    let (_dir, mut store) = store();
    let shell = TerminalSession {
        id: 1,
        name: "shell".into(),
        cwd: "/repo".into(),
        ..Default::default()
    };
    let nvim = TerminalSession {
        id: 2,
        name: "nvim".into(),
        cwd: "/repo".into(),
        program: TerminalProgram::Neovim,
        file: Some("/repo/a.rs".into()),
        ..Default::default()
    };
    let gone = TerminalSession {
        id: 3,
        ..shell.clone()
    };
    for terminal in [&shell, &nvim, &gone] {
        store
            .open_terminal(terminal, Some("gen-1".into()), 1)
            .unwrap();
    }

    store.interrupt_terminal(2).unwrap();
    store.end_terminal(3).unwrap();

    let running: Vec<_> = store
        .terminals()
        .unwrap()
        .into_iter()
        .map(|t| t.terminal.id)
        .collect();
    assert_eq!(running, [1]);
    let waiting = store.interrupted_terminals().unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].terminal, nvim);
    assert_eq!(waiting[0].generation.as_deref(), Some("gen-1"));
    store.reopened_terminal(2).unwrap();
    assert!(store.interrupted_terminals().unwrap().is_empty());
}

#[test]
fn every_session_is_given_a_code_no_other_session_has() {
    let (_dir, mut store) = store();
    let ids: Vec<_> = (0..200)
        .map(|n| register(&mut store, None, &n.to_string()))
        .collect();

    let codes: std::collections::HashSet<_> = ids
        .iter()
        .map(|id| store.known(*id).unwrap().code)
        .collect();
    assert_eq!(codes.len(), ids.len());
}

#[test]
fn a_session_keeps_its_code_through_renaming_and_ending() {
    let (_dir, mut store) = store();
    let id = register(&mut store, None, "first");
    let code = store.known(id).unwrap().code;

    store.rename(id, "second", true).unwrap();
    store.end(id).unwrap();

    assert_eq!(store.known(id).unwrap().code, code);
}

#[test]
fn a_session_recorded_with_a_code_it_had_keeps_that_code() {
    let (_dir, mut store) = store();
    let old = register(&mut store, None, "old");
    let code = store.known(old).unwrap().code;
    store.interrupt(old).unwrap();

    let (by, _) = store
        .register(NewSession {
            code: Some(code.clone()),
            ..new(None, "old")
        })
        .unwrap();

    assert_eq!(store.known(by).unwrap().code, code);
}

#[test]
fn a_code_is_never_drawn_again_once_given() {
    let (_dir, mut store) = store();
    let taken: SessionCode = "k7f3".parse().unwrap();
    let first = store
        .register(NewSession {
            code: Some(taken.clone()),
            ..new(None, "first")
        })
        .unwrap()
        .0;
    store.end(first).unwrap();

    let drawn = store.draw_code(|| taken.clone()).unwrap_err();

    assert_eq!(drawn.code, Code::Storage);
}

#[test]
fn the_code_of_a_conversation_is_that_of_the_session_that_last_held_it() {
    let (_dir, mut store) = store();
    let older = register(&mut store, None, "older");
    store.learn_conversation(older, "conv").unwrap();
    let newer = register(&mut store, None, "newer");
    store.learn_conversation(newer, "conv").unwrap();

    assert_eq!(
        store.code_of_conversation("conv").unwrap(),
        Some(store.known(newer).unwrap().code)
    );
    assert_eq!(store.code_of_conversation("other").unwrap(), None);
}

#[test]
fn a_session_is_found_by_its_code_as_the_record_that_stands_for_it_now() {
    let (_dir, mut store) = store();
    let old = register(&mut store, None, "old");
    let code = store.known(old).unwrap().code;
    store.interrupt(old).unwrap();
    let (by, _) = store
        .register(NewSession {
            code: Some(code.clone()),
            ..new(None, "old")
        })
        .unwrap();
    store.brought_back(old, by).unwrap();

    assert_eq!(store.by_code(&code).unwrap().map(|s| s.id), Some(by));
    assert_eq!(store.by_code(&"zzzz".parse().unwrap()).unwrap(), None);
}

fn entry(at_ms: u64, id: &str) -> Entry {
    Entry {
        order: None,
        at_ms,
        ops: vec![tsumugi_model::timeline::Op::Remove { id: id.into() }],
    }
}

#[test]
fn a_session_s_timeline_keeps_every_call_in_the_order_made() {
    let (_dir, mut store) = store();
    let one = register(&mut store, None, "one");
    let one = store.known(one).unwrap().code;
    let two = register(&mut store, None, "two");
    let two = store.known(two).unwrap().code;

    store.record_timeline(&one, &entry(2, "b")).unwrap();
    store.record_timeline(&two, &entry(1, "x")).unwrap();
    store.record_timeline(&one, &entry(1, "a")).unwrap();

    assert_eq!(
        store.timeline_of(&one).unwrap(),
        [entry(2, "b"), entry(1, "a")]
    );
    assert_eq!(store.timeline_of(&two).unwrap(), [entry(1, "x")]);
}

#[test]
fn a_session_brought_back_goes_on_with_the_timeline_of_the_one_it_stands_for() {
    let (_dir, mut store) = store();
    let old = register(&mut store, None, "old");
    let code = store.known(old).unwrap().code;
    store.record_timeline(&code, &entry(1, "a")).unwrap();
    store.interrupt(old).unwrap();

    let (by, _) = store
        .register(NewSession {
            code: Some(code.clone()),
            ..new(None, "old")
        })
        .unwrap();
    store.brought_back(old, by).unwrap();

    let code = store.known(by).unwrap().code;
    assert_eq!(store.timeline_of(&code).unwrap(), [entry(1, "a")]);
}

#[test]
fn waking_transfers_only_unread_mail_with_the_worker_in_one_transaction() {
    let (_dir, mut store) = store();
    let opener = register(&mut store, None, "opener");
    let old = register(&mut store, Some(opener), "worker");
    store.supervise(old).unwrap();
    let read = store.send(opener, old, "before").unwrap();
    store.delivered(read).unwrap();
    let unread = store.send(opener, old, "just before sleep").unwrap();
    store.hibernate(old).unwrap();
    let new = register(&mut store, Some(opener), "awake");
    store
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER stop_wake BEFORE UPDATE OF recipient ON messages
         BEGIN SELECT RAISE(ABORT, 'wake failed'); END;",
        )
        .unwrap();
    assert!(store.brought_back(old, new).is_err());
    assert!(store.owes_report(old).unwrap());
    assert!(!store.owes_report(new).unwrap());
    assert_eq!(store.known(old).unwrap().rest, Some(Rest::Hibernated));
    store
        .connection
        .execute_batch("DROP TRIGGER stop_wake")
        .unwrap();

    store.brought_back(old, new).unwrap();
    assert!(store.owes_report(new).unwrap());
    assert_eq!(store.take_next(new).unwrap().unwrap().0.id, unread);
    assert!(store.take_next(new).unwrap().is_none());
    let history = store.messages_of(old).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, read);
}

#[test]
fn a_home_chat_consults_for_one_sender_per_delivered_turn() {
    use tsumugi_model::{State, testing::session};
    let (_dir, mut store) = store();
    let a = register(&mut store, None, "a");
    let b = register(&mut store, None, "b");
    let (chat, _, _claim) = store
        .register_launch(
            new(None, "chat"),
            Limits::default(),
            None,
            None,
            LaunchAttributes {
                home_chat: Some("bot".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let mut shown = [
        session("a").delegation(a).build(),
        session("b").delegation(b).build(),
        session("chat")
            .delegation(chat)
            .state(State::Working)
            .build(),
    ];
    shown[2].home_chat = Some("bot".into());
    let first = store.consult(a, chat, "first").unwrap();
    store.consult(b, chat, "next").unwrap();
    follow_consults(&mut shown);
    assert_eq!(shown[2].consulting_for, None);
    store.delivered_to(first, chat).unwrap();
    follow_consults(&mut shown);
    assert_eq!(shown[2].consulting_for, Some(a));
    assert!(store.take_next(chat).unwrap().is_none());
    shown[2].state = State::Idle;
    follow_consults(&mut shown);
    assert_eq!(shown[2].consulting_for, None);
    store.take_next(chat).unwrap().unwrap();
    shown[2].state = State::Working;
    follow_consults(&mut shown);
    assert_eq!(shown[2].consulting_for, Some(b));
    shown[2].last_input_ms = Some(u64::MAX);
    follow_consults(&mut shown);
    assert_eq!(shown[2].consulting_for, None);
    shown[2].last_input_ms = None;
    let reply = store.send(a, chat, "reply").unwrap();
    store.delivered(reply).unwrap();
    follow_consults(&mut shown);
    assert_eq!(shown[2].consulting_for, None);
    let short = store.consult(a, chat, "short").unwrap();
    store.delivered(short).unwrap();
    follow_consults(&mut shown);
    shown[2].state = State::Done;
    follow_consults(&mut shown);
    shown[2].state = State::Working;
    follow_consults(&mut shown);
    assert_eq!(shown[2].consulting_for, None);
    let again = store.consult(a, chat, "again").unwrap();
    store.delivered(again).unwrap();
    follow_consults(&mut shown);
    assert_eq!(shown[2].consulting_for, Some(a));
    follow_consults(&mut shown[1..]);
    assert_eq!(shown[2].consulting_for, None);
}

#[test]
fn a_closing_is_noted_though_the_session_was_found_ended_or_exited_first() {
    let (_dir, mut store) = store();
    let opener = register(&mut store, None, "opener");
    let runs = register(&mut store, Some(opener), "runs");
    let ended = register(&mut store, Some(opener), "ended");
    store.end(ended).unwrap();
    let exited = register(&mut store, Some(opener), "exited");
    store.exit(exited, None).unwrap();

    for id in [runs, ended, exited] {
        store.closed(opener, id, "[closed] by opener").unwrap();
        let record = store.known(id).unwrap();
        assert!(record.ended);
        assert_eq!(record.rest, None, "its row is put away");
        let noted = store.messages_of(id).unwrap();
        assert_eq!(noted.len(), 1);
        assert_eq!(noted[0].body, "[closed] by opener");
        assert!(bodies(&mut store, id).is_empty(), "it is not handed over");
    }
}

#[test]
fn a_closing_is_noted_after_a_consult_has_used_up_its_exchange() {
    let (_dir, mut store) = store();
    let opener = register(&mut store, None, "opener");
    let worker = register(&mut store, Some(opener), "worker");
    store.consult(opener, worker, "how far?").unwrap();
    for _ in 1..EXCHANGE_LIMIT {
        store.send(opener, worker, "go on").unwrap();
    }
    assert!(store.send(opener, worker, "again").is_err());

    store.closed(opener, worker, "[closed] by opener").unwrap();

    assert!(store.known(worker).unwrap().ended);
}
