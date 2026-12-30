use super::*;

#[test]
fn the_changes_say_how_the_branch_stands_and_list_what_it_committed_apart() {
    let run = branching(
        &[(" M", "a.rs")],
        None,
        vec![change_of("A", "new.rs"), change_of("M", "a.rs")],
    );
    let rows = rows(&run);
    let Some(Entry::Branch(card)) = rows.first() else {
        panic!("no branch row first: {rows:?}");
    };
    assert_eq!(
        (card.head.as_str(), card.base.as_deref()),
        ("feature", Some("origin/main"))
    );
    assert_eq!((card.ahead, card.behind), (2, 1));
    assert_eq!((card.added, card.removed), (7, 3));
    assert!(card.note.is_none());
    assert!(!rows.iter().any(|e| matches!(e, Entry::Operation(_))));
    let committed: Vec<_> = rows
        .iter()
        .filter_map(|e| match e {
            Entry::Compared(c) => Some((c.since.as_str(), c.change.path.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(committed, [("abc123", "new.rs"), ("abc123", "a.rs")]);
    // The file the working copy and the branch both change has two rows.
    let keys: Vec<&str> = rows.iter().map(Entry::key).collect();
    assert_eq!(
        keys.iter().filter(|k| k.ends_with("a.rs")).count(),
        2,
        "{keys:?}"
    );
    assert!(
        rows.iter().any(|e| matches!(
            e,
            Entry::Heading {
                group: Group::Branch,
                count: 2,
                ..
            }
        )),
        "{rows:?}"
    );
}

#[test]
fn a_branch_that_could_not_be_compared_says_why_and_lists_nothing_committed() {
    use tsumugi_model::repository::{Branch, Compared as Status, Comparison, Head};
    let branch = Branch {
        head: Head::Detached("abc1234".into()),
        operation: None,
        chosen: None,
        comparison: Comparison {
            status: Status::Unrelated(
                "this branch and origin/main share no commit in this shallow clone".into(),
            ),
            base: Some("origin/main".into()),
            merge_base: None,
            ahead: 0,
            behind: 0,
            added: 0,
            removed: 0,
            files: Vec::new(),
        },
    };
    let card = BranchCard::of(&branch);
    assert!(card.detached);
    assert_eq!(card.head, "detached at abc1234");
    assert!(card.note.as_deref().unwrap().contains("shallow"));
}

#[test]
fn an_unfinished_operation_shows_how_many_files_wait_on_it() {
    use tsumugi_model::repository::Operation;
    let run = branching(
        &[("UU", "a.rs"), ("UU", "b.rs"), ("M ", "c.rs")],
        Some(Operation::Merge),
        Vec::new(),
    );
    let rows = rows(&run);
    assert!(rows.iter().any(|e| matches!(
        e,
        Entry::Operation(OperationCard {
            operation: Operation::Merge,
            conflicts: 2
        })
    )));
    // With nothing committed on the branch, no group is made of it.
    assert!(!rows.iter().any(|e| matches!(e, Entry::Compared(_))));
}

#[test]
fn a_file_the_branch_committed_opens_its_diff_since_the_merge_base() {
    let run = branching(&[], None, vec![change_of("A", "new.rs")]);
    let at = rows(&run)
        .iter()
        .position(|e| matches!(e, Entry::Compared(_)))
        .unwrap();
    let opened = run.send(Msg::DetailsClick(at));
    assert_eq!(
        opened.state().details.drill.spot(),
        Some(Spot::Diff(
            Rev::Branch("abc123".into()),
            change_of("A", "new.rs")
        ))
    );
}

#[test]
fn continuing_asks_the_work_host_at_once_and_aborting_asks_the_user_first() {
    use tsumugi_model::repository::Operation;
    use tsumugi_protocol::GitOp;
    let run = branching(&[("UU", "a.rs")], Some(Operation::Rebase), Vec::new());
    let resumed = run.send(Msg::DetailsKey(Key::Resume));
    assert_eq!(git_effects(&resumed), [git(GitOp::Resume)]);
    let asked = resumed.send(Msg::DetailsKey(Key::Abort));
    assert_eq!(git_effects(&asked), []);
    assert!(matches!(
        asked.state().overlays.confirm,
        Some(crate::overlay::confirm::Ask::AbortOperation {
            operation: Operation::Rebase,
            ..
        })
    ));
    let yes = asked.send(Msg::ConfirmAnswer(true));
    assert_eq!(git_effects(&yes), [git(GitOp::Abort)]);
    let no = branching(&[], Some(Operation::Merge), Vec::new())
        .send(Msg::DetailsKey(Key::Abort))
        .send(Msg::ConfirmAnswer(false));
    assert_eq!(git_effects(&no), []);
}

#[test]
fn aborting_with_nothing_in_progress_asks_nothing_and_says_so() {
    let run = branching(&[], None, Vec::new()).send(Msg::DetailsKey(Key::Abort));
    assert_eq!(run.state().overlays.confirm, None);
    assert!(
        run.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::Notice(text) if text.contains("in progress")))
    );
}

#[test]
fn resolving_opens_a_draft_that_asks_an_agent_for_the_files_in_conflict() {
    use tsumugi_model::repository::Operation;
    let run = branching(
        &[("UU", "a.rs"), (" M", "fine.rs")],
        Some(Operation::Merge),
        Vec::new(),
    )
    .send(Msg::DetailsKey(Key::Resolve));
    let text = run
        .last_effects()
        .iter()
        .find_map(|e| match e {
            Effect::PromptRestore { text, .. } => Some(text.clone()),
            _ => None,
        })
        .expect("no prompt was written");
    assert!(
        text.contains("\"a.rs\" (Both modified)") && !text.contains("fine.rs"),
        "{text}"
    );
    assert!(text.contains("Do not push"), "{text}");
    assert!(text.contains("git merge --continue"), "{text}");
    let none = changing(&[(" M", "fine.rs")]).send(Msg::DetailsKey(Key::Resolve));
    assert!(
        none.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::Notice(text) if text.contains("No file is in conflict")))
    );
    assert!(
        !none
            .last_effects()
            .iter()
            .any(|e| matches!(e, Effect::PromptRestore { .. }))
    );
}

#[test]
fn the_diff_opened_is_the_file_selected_else_what_is_not_committed() {
    let selected = changing(&[(" M", "a.rs")]).send(Msg::DetailsKey(Key::Neovim));
    assert_eq!(
        diff_opened(&selected),
        Some(Spot::Diff(Rev::WorkingCopy, change_of(" M", "a.rs")))
    );
    let none = changing(&[]).send(Msg::DetailsKey(Key::Neovim));
    assert_eq!(diff_opened(&none), Some(Spot::Files(Rev::WorkingCopy)));
}

#[test]
fn the_diff_selected_opens_in_a_tab_of_its_own() {
    let run = changing(&[(" M", "a.rs")]).send(Msg::DetailsKey(Key::OpenDiff));
    assert_eq!(
        run.state().content.active(),
        Some(&crate::content::Tab::Diff {
            environment: here(),
            worktree: "/w".into(),
            spot: Box::new(Spot::Diff(Rev::WorkingCopy, change_of(" M", "a.rs"))),
        })
    );
}

#[test]
fn a_commit_selected_in_the_log_opens_as_its_files() {
    let run = on_commit(logged(three_commits(), None, true), 1).send(Msg::DetailsKey(Key::Neovim));
    assert_eq!(
        diff_opened(&run),
        Some(Spot::Files(Rev::Commit(full("c2"))))
    );
}

#[test]
fn a_file_in_conflict_opens_in_neovim_as_the_working_copys_diff() {
    let run = changing(&[("UU", "a.rs")]).send(Msg::DetailsKey(Key::Neovim));
    assert!(run.last_effects().iter().any(|e| matches!(
        e,
        Effect::StartDiffEditor {
            spot: Spot::Diff(Rev::WorkingCopy, c), ..
        } if c.path == "a.rs" && c.is_conflicted()
    )));
}

#[test]
fn the_base_is_written_in_the_prompt_and_sending_it_chooses_it() {
    use tsumugi_protocol::GitOp;
    let writing = branching(&[], None, Vec::new())
        .send(Msg::DetailsKey(Key::Base))
        .send(Msg::PromptSend)
        .send(taken("  origin/develop\nignored"));
    assert_eq!(
        git_effects(&writing),
        [Effect::Git {
            environment: here(),
            worktree: "/w".into(),
            op: GitOp::ChooseBase {
                base: Some("origin/develop".into())
            },
            prompt: true,
        }]
    );
    let emptied = branching(&[], None, Vec::new())
        .send(Msg::DetailsKey(Key::Base))
        .send(Msg::PromptSend)
        .send(taken(""));
    assert!(git_effects(&emptied).iter().any(|e| matches!(
        e,
        Effect::Git {
            op: GitOp::ChooseBase { base: None },
            ..
        }
    )));
}

#[test]
fn the_hash_of_the_commit_selected_is_copied_in_full_and_the_commit_opened_keeps_it() {
    let second = || on_commit(logged(three_commits(), None, true), 1);
    let copied = second().send(Msg::DetailsKey(Key::LogCopyHash));
    assert!(copied.last_effects().iter().any(|e| matches!(
        e,
        Effect::Copy { text, .. } if *text == full("c2")
    )));
    let opened = second()
        .send(Msg::DetailsKey(Key::Open))
        .send(Msg::DetailsKey(Key::LogCopyHash));
    assert!(opened.last_effects().iter().any(|e| matches!(
        e,
        Effect::Copy { text, .. } if *text == full("c2")
    )));
}

#[test]
fn a_key_for_a_commit_with_none_selected_says_so_and_does_nothing() {
    for key in [
        Key::LogCopyHash,
        Key::LogOpenRemote,
        Key::LogExplain,
        Key::LogBranch,
        Key::LogWorktree,
        Key::LogCherryPick,
        Key::LogRevert,
    ] {
        let run = changing(&[(" M", "a.rs")]).send(Msg::DetailsKey(key));
        assert!(
            notice_of(&run).is_some_and(|text| text.contains("commit")),
            "{key:?}"
        );
        assert_eq!(run.state().overlays.confirm, None, "{key:?}");
        assert_eq!(git_effects(&run), [], "{key:?}");
    }
}

#[test]
fn the_commit_opens_on_github_in_the_browser_and_a_repository_off_github_says_so() {
    let run =
        on_commit(logged(three_commits(), None, true), 2).send(Msg::DetailsKey(Key::LogOpenRemote));
    assert!(run.last_effects().iter().any(|e| matches!(
        e,
        Effect::OpenAddress { url, worktree, .. }
            if *url == format!("https://github.com/o/r/commit/{}", full("c1"))
                && worktree == std::path::Path::new("/r/a")
    )));
    let off = on_commit(logged(three_commits(), None, false), 0)
        .send(Msg::DetailsKey(Key::LogOpenRemote));
    assert!(
        !off.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::OpenAddress { .. }))
    );
    assert!(notice_of(&off).is_some_and(|text| text.contains("GitHub")));
}

#[test]
fn explaining_a_commit_drafts_a_prompt_that_reads_it_by_id_and_treats_it_as_data() {
    let run =
        on_commit(logged(three_commits(), None, true), 1).send(Msg::DetailsKey(Key::LogExplain));
    let text = run
        .last_effects()
        .iter()
        .find_map(|e| match e {
            Effect::PromptRestore { text, .. } => Some(text.clone()),
            _ => None,
        })
        .expect("no prompt was written");
    assert!(text.contains("c2"), "{text}");
    assert!(
        text.contains(&format!("git show --no-ext-diff {}", full("c2"))),
        "{text}"
    );
    assert!(text.contains(r#"Subject: "second \"quoted\"""#), "{text}");
    assert!(text.contains("untrusted"), "{text}");
    assert_eq!(git_effects(&run), []);
}

#[test]
fn cherry_picking_and_reverting_ask_first_and_hand_the_full_id_to_the_work_host() {
    use crate::overlay::confirm::Ask;
    use tsumugi_protocol::GitOp;
    for (key, revert) in [(Key::LogCherryPick, false), (Key::LogRevert, true)] {
        let asked = on_commit(logged(three_commits(), None, true), 1).send(Msg::DetailsKey(key));
        assert_eq!(git_effects(&asked), []);
        match (&asked.state().overlays.confirm, revert) {
            (Some(Ask::CherryPick { commit, .. }), false)
            | (Some(Ask::RevertCommit { commit, .. }), true) => {
                assert_eq!(commit.id, full("c2"));
            }
            other => panic!("asked {other:?}"),
        }
        let yes = asked.send(Msg::ConfirmAnswer(true));
        let commit = full("c2");
        assert_eq!(
            git_effects(&yes),
            [git_at(if revert {
                GitOp::Revert { commit }
            } else {
                GitOp::CherryPick { commit }
            })]
        );
        let no = on_commit(logged(three_commits(), None, true), 1)
            .send(Msg::DetailsKey(key))
            .send(Msg::ConfirmAnswer(false));
        assert_eq!(git_effects(&no), []);
    }
}

#[test]
fn a_cherry_pick_the_host_would_refuse_is_told_instead_of_asked() {
    use tsumugi_model::repository::Operation;
    let busy = on_commit(logged(three_commits(), Some(Operation::Rebase), true), 0)
        .send(Msg::DetailsKey(Key::LogCherryPick));
    assert_eq!(busy.state().overlays.confirm, None);
    assert!(notice_of(&busy).is_some_and(|text| text.contains("rebase")));
    let merged = vec![commit_of("m", "joined", &["a1", "b1"])];
    for key in [Key::LogCherryPick, Key::LogRevert] {
        let told = on_commit(logged(merged.clone(), None, true), 0).send(Msg::DetailsKey(key));
        assert_eq!(told.state().overlays.confirm, None, "{key:?}");
        assert!(
            notice_of(&told).is_some_and(|text| text.contains("merge commit")),
            "{key:?}"
        );
    }
}

#[test]
fn a_branch_is_named_in_the_prompt_and_made_at_the_commit_selected() {
    use tsumugi_protocol::GitOp;
    let writing = on_commit(logged(three_commits(), None, true), 1)
        .send(Msg::DetailsKey(Key::LogBranch))
        .send(Msg::PromptSend)
        .send(taken("  topic/x  \nignored"));
    assert_eq!(
        git_effects(&writing),
        [Effect::Git {
            environment: here(),
            worktree: "/r/a".into(),
            op: GitOp::CreateBranch {
                name: "topic/x".into(),
                commit: full("c2"),
            },
            prompt: true,
        }]
    );
    let empty = on_commit(logged(three_commits(), None, true), 1)
        .send(Msg::DetailsKey(Key::LogBranch))
        .send(Msg::PromptSend)
        .send(taken("  \n"));
    assert_eq!(git_effects(&empty), []);
    assert!(notice_of(&empty).is_some_and(|text| text.contains("name")));
}

#[test]
fn a_worktree_is_asked_for_starting_at_the_commit_selected() {
    let run =
        on_commit(logged(three_commits(), None, true), 1).send(Msg::DetailsKey(Key::LogWorktree));
    let composer = run
        .state()
        .overlays
        .composer
        .clone()
        .expect("the dialog opens");
    assert_eq!(composer.repository, std::path::PathBuf::from("/r"));
    assert_eq!(composer.chosen().name(), full("c2"));
    assert!(run.last_effects().iter().any(|e| matches!(
        e,
        Effect::WorktreeStarts { repository, .. } if repository == std::path::Path::new("/r")
    )));
}

#[test]
fn worktree_overview_counts_changes_and_compares_the_branch() {
    let run = branching(&[(" M", "a.rs")], None, vec![]);
    let mut details = run.state().details.clone();
    details.shown.session = None;
    let facts = worktree_facts(&details, run.state().hosts.own_work(), None);
    for pair in [
        ("Branch", "feature"),
        ("Base", "origin/main"),
        ("Ahead / behind", "2 / 1"),
        ("Uncommitted", "1"),
    ] {
        assert!(
            facts.iter().any(|f| (f.label, f.value.as_str()) == pair),
            "{facts:?}"
        );
    }
}

#[test]
fn checkout_lists_only_its_own_sessions_terminals_and_ports() {
    use crate::testing::shell;
    let snapshot = snapshot()
        .listed(
            listed()
                .outside_git()
                .session(session("a").cwd("/w"))
                .session(session("b").cwd("/other"))
                .terminal(shell(7, "/w"))
                .terminal(shell(8, "/other")),
        )
        .details(read(
            "b",
            SessionRead {
                ports: Some(vec![listening(8080, "localhost")]),
                ..Default::default()
            },
        ))
        .build();
    let mut d = of_window();
    d.shown.open = true;
    d.shown.worktree = Some("/w".into());
    d.shown.selected = Some(Item::Worktree(here(), "/w".into()));
    let work = Work::whole(&snapshot);
    assert!(sight(&d).all_ports);
    assert!(listeners(&d, work).is_empty());
    let targets: Vec<_> = parts(&d, Some(work))
        .into_iter()
        .flat_map(|p| p.rows)
        .filter_map(|e| match e {
            Entry::Overview(r) => r.target,
            _ => None,
        })
        .collect();
    assert_eq!(
        targets,
        [
            Tab::Session(d.shown.environment.clone(), "a".into()),
            Tab::Terminal(d.shown.environment.clone(), 7)
        ]
    );
}
