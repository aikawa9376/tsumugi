use super::*;
use tsumugi_model::github::Checks;
use tsumugi_model::repository::{Compared, Comparison, Head, Operation};
use tsumugi_protocol::GateStatus;

fn branch(operation: Option<Operation>, status: Compared, behind: usize) -> Branch {
    Branch {
        head: Head::Branch("topic".into()),
        operation,
        chosen: None,
        comparison: Comparison {
            status,
            base: Some("main".into()),
            merge_base: None,
            ahead: 2,
            behind,
            added: 0,
            removed: 0,
            files: Vec::new(),
        },
    }
}

fn change(status: &str) -> Change {
    Change {
        status: status.into(),
        path: "file".into(),
        from: None,
    }
}

fn outcomes(rows: &Readiness) -> Vec<CheckTone> {
    rows.rows.iter().map(|row| row.tone).collect()
}

#[test]
fn unread_checks_leave_no_rows_and_a_clear_checklist_says_it_is_ready() {
    let unread = Readiness::from_facts(ReadinessFacts::default());
    assert!(unread.rows.is_empty());
    assert_eq!(unread.summary(), None);

    let clear = Readiness::from_facts(ReadinessFacts {
        files: Some(&[]),
        branch: Some(&branch(None, Compared::Ready, 0)),
        gate: Some(&GateStatus::Passed),
        local_comments: Some(0),
        ..ReadinessFacts::default()
    });
    assert_eq!(outcomes(&clear), [CheckTone::Okay; 5]);
    assert_eq!(
        clear.summary(),
        Some((CheckTone::Okay, "Ready to merge".into()))
    );
}

#[test]
fn tracked_and_untracked_files_warn_an_operation_or_conflicts_block_and_behind_warns() {
    let dirty = Readiness::from_facts(ReadinessFacts {
        files: Some(&[change(" M"), change("??"), change("UU")]),
        branch: Some(&branch(Some(Operation::Rebase), Compared::Ready, 4)),
        ..ReadinessFacts::default()
    });
    assert_eq!(
        outcomes(&dirty),
        [CheckTone::Warning, CheckTone::Blocker, CheckTone::Warning]
    );
    assert!(dirty.rows[0].text.contains("1 changed, 1 untracked"));
    assert!(dirty.rows[1].text.contains("1 conflicting file"));
    assert!(dirty.rows[2].text.contains("4 commits behind"));
    assert!(
        dirty
            .rows
            .iter()
            .all(|row| row.action == Some(ReadinessAction::Changes))
    );
    assert_eq!(
        dirty.summary(),
        Some((CheckTone::Blocker, "1 blocker, 2 warnings".into()))
    );

    let conflict = Readiness::from_facts(ReadinessFacts {
        files: Some(&[change("UU")]),
        ..ReadinessFacts::default()
    });
    assert_eq!(outcomes(&conflict), [CheckTone::Okay, CheckTone::Blocker]);

    let operation = Readiness::from_facts(ReadinessFacts {
        branch: Some(&branch(
            Some(Operation::Merge),
            Compared::NoBase("missing".into()),
            0,
        )),
        ..ReadinessFacts::default()
    });
    assert_eq!(outcomes(&operation), [CheckTone::Blocker]);
}

#[test]
fn gate_statuses_differ_and_only_a_failure_with_a_terminal_offers_to_open_it() {
    let terminal = tsumugi_model::TerminalResourceId::new();
    for (gate, tone, wanted) in [
        (GateStatus::NeverRun, CheckTone::Warning, None),
        (GateStatus::Queued, CheckTone::Warning, None),
        (GateStatus::Running, CheckTone::Warning, None),
        (GateStatus::Passed, CheckTone::Okay, None),
        (
            GateStatus::Failed { terminal: None },
            CheckTone::Blocker,
            None,
        ),
        (
            GateStatus::Failed {
                terminal: Some(terminal),
            },
            CheckTone::Blocker,
            Some(ReadinessAction::Gate(terminal)),
        ),
    ] {
        let read = Readiness::from_facts(ReadinessFacts {
            gate: Some(&gate),
            ..ReadinessFacts::default()
        });
        assert_eq!(outcomes(&read), [tone]);
        assert_eq!(read.rows[0].action, wanted);
    }
}

#[test]
fn failed_checks_take_precedence_over_pending_and_a_pr_without_checks_has_no_row() {
    for (passed, failed, pending, wanted) in [
        (0, 0, 0, None),
        (2, 0, 0, Some(CheckTone::Okay)),
        (2, 0, 1, Some(CheckTone::Warning)),
        (2, 1, 1, Some(CheckTone::Blocker)),
    ] {
        let checks = Checks {
            passed,
            failed,
            pending,
            failing: if failed > 0 {
                vec!["test".into()]
            } else {
                vec![]
            },
        };
        let read = Readiness::from_facts(ReadinessFacts {
            github_checks: Some(&checks),
            ..ReadinessFacts::default()
        });
        assert_eq!(outcomes(&read), wanted.into_iter().collect::<Vec<_>>());
        if failed > 0 {
            assert_eq!(
                read.rows[0].action,
                Some(ReadinessAction::GithubChecks(vec!["test".into()]))
            );
        }
    }
}

#[test]
fn unresolved_reviews_and_unmerged_task_worktrees_warn_and_offer_their_destinations() {
    let cleanup = PathBuf::from("/repo/api");
    let worktrees = [
        UnmergedWorktree {
            path: "/tasks/t/frontend".into(),
            repository: "/repo/frontend".into(),
        },
        UnmergedWorktree {
            path: "/tasks/t/api".into(),
            repository: cleanup.clone(),
        },
    ];
    let facts = ReadinessFacts {
        local_comments: Some(2),
        github_threads: Some(1),
        task: Some(&worktrees),
        ..ReadinessFacts::default()
    };
    let read = Readiness::from_facts(facts);
    assert_eq!(outcomes(&read), [CheckTone::Warning; 3]);
    assert_eq!(
        read.summary(),
        Some((CheckTone::Warning, "3 warnings".into()))
    );
    assert_eq!(
        read.rows
            .into_iter()
            .map(|row| row.action)
            .collect::<Vec<_>>(),
        [
            Some(ReadinessAction::LocalReview),
            Some(ReadinessAction::GithubReview),
            Some(ReadinessAction::Cleanup(cleanup)),
        ]
    );
}

#[test]
fn the_gate_row_never_shows_a_verdict_for_a_different_head() {
    use tsumugi_model::repository::{Listing as Git, Revision};
    use tsumugi_protocol::{GateRead, RepositoryRead};

    let path = PathBuf::from("/r/topic");
    let details = Details {
        shown: Shown {
            worktree: Some(path.clone()),
            ..Shown::default()
        },
        ..Details::default()
    };
    let mut work = WorkSnapshot::default();
    work.details.repositories.insert(
        path,
        vec![RepositoryRead {
            spot: Spot::Files(Rev::WorkingCopy),
            listing: Ok(Git::Files(Vec::new())),
            revision: Some(Revision {
                id: "current".into(),
                short: "cur".into(),
                description: String::new(),
            }),
        }],
    );
    for (commit, wanted) in [("previous", false), ("current", true)] {
        let read = ReadinessRead {
            gate: Some(GateRead {
                commit: commit.into(),
                status: GateStatus::Passed,
            }),
            ..ReadinessRead::default()
        };
        let visible = readiness(&details, Some(Work::whole(&work)), &read, None);
        assert_eq!(visible.rows.iter().any(|row| row.label == "Gate"), wanted);
    }
}

#[test]
fn readiness_reads_the_host_of_the_worktree_shown_by_the_tree_cursor() {
    let mut state = crate::state::ViewState::default();
    let remote = crate::testing::there();
    state.details.shown.environment = remote.clone();
    state.details.shown.worktree = Some("/remote/worktree".into());
    state.details.shown.open = true;
    state.details.shown.described = true;
    let own = crate::settle::sight(&state, &crate::testing::here());
    assert!(own.repositories.is_empty());
    let watched = crate::settle::sight(&state, &remote);
    assert_eq!(
        watched.repositories,
        [Spot::Files(Rev::WorkingCopy), Spot::Branch].map(|spot| RepositorySight {
            worktree: "/remote/worktree".into(),
            spot,
        })
    );
}

#[test]
fn a_task_overlap_counts_as_a_warning_when_there_are_no_other_readiness_facts() {
    let empty = super::Readiness::from_facts(super::ReadinessFacts {
        files: None,
        branch: None,
        gate: None,
        github_checks: None,
        local_comments: None,
        github_threads: None,
        task: None,
    });
    assert_eq!(
        empty.summary_with_warnings(1),
        Some((super::CheckTone::Warning, "1 warning".into()))
    );
}
