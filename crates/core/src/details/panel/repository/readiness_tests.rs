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
        (GateStatus::Queued, CheckTone::Pending, None),
        (GateStatus::Running, CheckTone::Pending, None),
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
        (2, 0, 1, Some(CheckTone::Pending)),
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
                author: String::new(),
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

mod report {
    use super::*;
    use crate::details::{
        CheckKind, NO_GATE, NO_PULL_REQUEST, NOT_A_TASK, ReadinessInput, Reading, SourceState,
        gate_reading, readiness_report,
    };
    use tsumugi_protocol::GateRead;

    fn clear() -> ReadinessInput<'static> {
        ReadinessInput {
            files: Reading::Read(&[]),
            branch: Reading::unread(),
            gate: Reading::NotConfigured(NO_GATE),
            github_checks: Reading::NotApplicable(NO_PULL_REQUEST),
            local_comments: Reading::Read(0),
            github_threads: Reading::NotApplicable(NO_PULL_REQUEST),
            task: Reading::NotApplicable(NOT_A_TASK),
            overlaps: &[],
        }
    }

    fn tone(report: &crate::details::ReadinessReport, kind: CheckKind) -> Option<CheckTone> {
        report
            .checks
            .iter()
            .find(|check| check.kind == kind)
            .unwrap()
            .tone
    }

    fn source(report: &crate::details::ReadinessReport, kind: CheckKind) -> SourceState {
        report
            .checks
            .iter()
            .find(|check| check.kind == kind)
            .unwrap()
            .source
            .clone()
    }

    #[test]
    fn a_repository_with_no_gate_and_a_branch_with_no_pull_request_have_no_verdict_to_count() {
        let report = readiness_report(clear());
        assert_eq!(source(&report, CheckKind::Gate), SourceState::NotConfigured);
        assert_eq!(tone(&report, CheckKind::Gate), None);
        for kind in [CheckKind::GithubChecks, CheckKind::GithubReview] {
            assert_eq!(source(&report, kind), SourceState::NotApplicable);
            assert_eq!(tone(&report, kind), None);
        }
        assert_eq!(
            source(&report, CheckKind::TaskWorktrees),
            SourceState::NotApplicable
        );
        assert_eq!((report.blockers(), report.warnings()), (0, 0));
        let gate = report
            .checks
            .iter()
            .find(|c| c.kind == CheckKind::Gate)
            .unwrap();
        assert_eq!(gate.text, NO_GATE);
    }

    #[test]
    fn a_failed_read_is_unavailable_with_its_reason_and_never_okay() {
        let report = readiness_report(ReadinessInput {
            github_checks: Reading::Unavailable("gh is not logged in".into()),
            github_threads: Reading::Unavailable("gh is not logged in".into()),
            local_comments: Reading::Unavailable("review file unreadable".into()),
            files: Reading::Unavailable("not a git repository".into()),
            ..clear()
        });
        for kind in [
            CheckKind::GithubChecks,
            CheckKind::GithubReview,
            CheckKind::LocalReview,
            CheckKind::WorkingCopy,
            CheckKind::Conflicts,
        ] {
            assert!(
                matches!(source(&report, kind), SourceState::Unavailable(_)),
                "{kind:?}"
            );
            assert_eq!(tone(&report, kind), None, "{kind:?}");
        }
        assert_eq!(
            source(&report, CheckKind::GithubChecks),
            SourceState::Unavailable("gh is not logged in".into())
        );
        // Nothing read counts, and what was not read is not a clean bill.
        assert_eq!(report.summary(), None);
    }

    #[test]
    fn github_checks_failed_pending_and_passed_read_as_the_window_says_them() {
        for (passed, failed, pending, text, tone) in [
            (2, 1, 1, "1 failed", CheckTone::Blocker),
            (2, 0, 3, "3 pending", CheckTone::Pending),
            (2, 0, 0, "2 passed", CheckTone::Okay),
        ] {
            let checks = Checks {
                passed,
                failed,
                pending,
                failing: vec!["test".into()],
            };
            let report = readiness_report(ReadinessInput {
                github_checks: Reading::Read(&checks),
                ..clear()
            });
            let row = report
                .checks
                .iter()
                .find(|check| check.kind == CheckKind::GithubChecks)
                .unwrap();
            assert_eq!((row.text.as_str(), row.tone), (text, Some(tone)));
        }
        let none = Checks::default();
        let report = readiness_report(ReadinessInput {
            github_checks: Reading::Read(&none),
            ..clear()
        });
        assert_eq!(
            source(&report, CheckKind::GithubChecks),
            SourceState::NotApplicable
        );
    }

    #[test]
    fn each_gate_state_reads_as_the_window_says_it() {
        for (gate, text, tone) in [
            (
                GateStatus::NeverRun,
                "Never run on HEAD",
                CheckTone::Warning,
            ),
            (GateStatus::Queued, "Queued", CheckTone::Pending),
            (GateStatus::Running, "Running", CheckTone::Pending),
            (GateStatus::Passed, "Passed", CheckTone::Okay),
            (
                GateStatus::Failed { terminal: None },
                "Failed",
                CheckTone::Blocker,
            ),
        ] {
            let report = readiness_report(ReadinessInput {
                gate: Reading::Read(&gate),
                ..clear()
            });
            let row = report
                .checks
                .iter()
                .find(|c| c.kind == CheckKind::Gate)
                .unwrap();
            assert_eq!((row.text.as_str(), row.tone), (text, Some(tone)));
        }
    }

    #[test]
    fn a_gate_verdict_for_another_commit_or_an_unknown_head_is_never_current() {
        let passed = GateRead {
            commit: "old".into(),
            status: GateStatus::Passed,
        };
        for head in [Some("new"), None] {
            let gate = gate_reading(Reading::Read(&passed), head);
            assert!(matches!(gate, Reading::Unavailable(_)), "{head:?}");
            let report = readiness_report(ReadinessInput { gate, ..clear() });
            assert_eq!(tone(&report, CheckKind::Gate), None);
            assert!(matches!(
                source(&report, CheckKind::Gate),
                SourceState::Unavailable(_)
            ));
        }
        let gate = gate_reading(Reading::Read(&passed), Some("old"));
        assert_eq!(gate, Reading::Read(&GateStatus::Passed));
        assert_eq!(
            gate_reading(Reading::NotConfigured(NO_GATE), Some("old")),
            Reading::NotConfigured(NO_GATE)
        );
    }

    #[test]
    fn the_report_of_a_worktree_is_the_window_report_of_the_same_facts() {
        use tsumugi_model::repository::{Listing as Git, Revision};
        use tsumugi_protocol::{LocalReview, RepositoryRead};
        let path = PathBuf::from("/r/topic");
        let details = Details {
            shown: Shown {
                worktree: Some(path.clone()),
                ..Shown::default()
            },
            ..Details::default()
        };
        let files = vec![change(" M"), change("??"), change("UU")];
        let branch = branch(Some(Operation::Rebase), Compared::Ready, 4);
        let mut work = WorkSnapshot::default();
        work.details.repositories.insert(
            path,
            vec![
                RepositoryRead {
                    spot: Spot::Files(Rev::WorkingCopy),
                    listing: Ok(Git::Files(files.clone())),
                    revision: Some(Revision {
                        author: String::new(),
                        id: "current".into(),
                        short: "cur".into(),
                        description: String::new(),
                    }),
                },
                RepositoryRead {
                    spot: Spot::Branch,
                    listing: Ok(Git::Branch(Box::new(branch.clone()))),
                    revision: None,
                },
            ],
        );
        let worktrees = [
            UnmergedWorktree {
                path: "/tasks/t/api".into(),
                repository: "/repo/api".into(),
            },
            UnmergedWorktree {
                path: "/tasks/t/web".into(),
                repository: "/repo/web".into(),
            },
        ];
        for (gate_commit, gate) in [
            ("current", GateStatus::Failed { terminal: None }),
            ("current", GateStatus::Running),
            ("current", GateStatus::Queued),
            ("current", GateStatus::NeverRun),
            ("previous", GateStatus::Passed),
        ] {
            let read = ReadinessRead {
                gate: Some(GateRead {
                    commit: gate_commit.into(),
                    status: gate,
                }),
                local_review: Some(LocalReview {
                    open: 2,
                    first: None,
                }),
                unmerged_worktrees: Some(worktrees.to_vec()),
                ..ReadinessRead::default()
            };
            let window = readiness(&details, Some(Work::whole(&work)), &read, Some(3));
            let shared = readiness_report(ReadinessInput {
                files: Reading::Read(&files),
                branch: Reading::Read(&branch),
                gate: gate_reading(Reading::Read(read.gate.as_ref().unwrap()), Some("current")),
                github_checks: Reading::NotApplicable(NO_PULL_REQUEST),
                local_comments: Reading::Read(2),
                github_threads: Reading::Read(3),
                task: Reading::Read(&worktrees),
                overlaps: &[],
            });
            let window_rows: Vec<_> = window
                .rows
                .iter()
                .map(|row| (row.label, row.text.clone(), row.tone))
                .collect();
            let shared_rows: Vec<_> = read_rows(&shared);
            assert_eq!(window_rows, shared_rows, "{gate_commit}");
            assert_eq!(window.summary(), shared.summary());
        }
    }

    fn read_rows(
        report: &crate::details::ReadinessReport,
    ) -> Vec<(&'static str, String, CheckTone)> {
        report
            .checks
            .iter()
            .filter_map(|check| Some((check.label, check.text.clone(), check.tone?)))
            .collect()
    }

    #[test]
    fn open_comments_threads_and_unmerged_worktrees_warn_and_conflicts_block() {
        let worktrees = [
            UnmergedWorktree {
                path: "/t/a".into(),
                repository: "/r/a".into(),
            },
            UnmergedWorktree {
                path: "/t/b".into(),
                repository: "/r/b".into(),
            },
        ];
        let report = readiness_report(ReadinessInput {
            local_comments: Reading::Read(2),
            github_threads: Reading::Read(1),
            task: Reading::Read(&worktrees),
            files: Reading::Read(&[change("UU")]),
            branch: Reading::Read(&branch(Some(Operation::Merge), Compared::Ready, 0)),
            ..clear()
        });
        assert_eq!(
            read_rows(&report),
            [
                (
                    "Working copy",
                    "No other changes".to_string(),
                    CheckTone::Okay
                ),
                (
                    "Conflicts",
                    "merge in progress, 1 conflicting file".to_string(),
                    CheckTone::Blocker
                ),
                ("Base", "0 commits behind".to_string(), CheckTone::Okay),
                (
                    "Local review",
                    "2 comments open".to_string(),
                    CheckTone::Warning
                ),
                (
                    "GitHub review",
                    "1 thread unresolved".to_string(),
                    CheckTone::Warning
                ),
                (
                    "Task worktrees",
                    "2 worktrees unmerged".to_string(),
                    CheckTone::Warning
                ),
            ]
        );
        assert_eq!((report.blockers(), report.warnings()), (1, 3));
        assert_eq!(
            report.summary(),
            Some((CheckTone::Blocker, "1 blocker, 3 warnings".into()))
        );
    }

    #[test]
    fn task_overlaps_are_warnings_in_the_report_and_count_as_the_window_counts_them() {
        use tsumugi_protocol::{TaskOverlap, TaskOverlapLevel, TaskOverlapReason, TaskOverlapSide};
        let side = |number| TaskOverlapSide {
            number,
            worktree: "/t".into(),
            rev: Rev::WorkingCopy,
            change: change(" M"),
        };
        let overlaps = [TaskOverlap {
            path: "src/lib.rs".into(),
            level: TaskOverlapLevel::Lines,
            reason: TaskOverlapReason::TouchingLines,
            sides: [side(1), side(2)],
        }];
        let report = readiness_report(ReadinessInput {
            task: Reading::Read(&[]),
            overlaps: &overlaps,
            ..ReadinessInput::unread()
        });
        let first = &report.checks[0];
        assert_eq!(first.kind, CheckKind::Overlap);
        assert_eq!(first.label, "Shared lines");
        assert_eq!(first.tone, Some(CheckTone::Warning));
        assert_eq!(
            (report.blockers(), report.warnings()),
            (0, 1),
            "the window counts an overlap as one warning beside its rows"
        );
        assert_eq!(
            report.summary(),
            Some((CheckTone::Warning, "1 warning".into()))
        );
    }
}

#[test]
fn a_pending_row_is_not_ready_but_is_no_warning() {
    let running = GateStatus::Running;
    let read = Readiness::from_facts(ReadinessFacts {
        gate: Some(&running),
        ..ReadinessFacts::default()
    });
    assert_eq!(
        read.summary(),
        Some((CheckTone::Pending, "1 pending".into()))
    );
    let never = GateStatus::NeverRun;
    let checks = Checks {
        passed: 0,
        failed: 0,
        pending: 2,
        failing: vec![],
    };
    let both = Readiness::from_facts(ReadinessFacts {
        gate: Some(&never),
        github_checks: Some(&checks),
        ..ReadinessFacts::default()
    });
    assert_eq!(
        both.summary(),
        Some((CheckTone::Warning, "1 warning, 1 pending".into()))
    );
}
