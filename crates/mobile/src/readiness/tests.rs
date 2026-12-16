use super::*;
use tsumugi_protocol::{MobileCounts, MobileSummary};

fn check(kind: MobileCheckKind, source: MobileSource, tone: Option<MobileTone>) -> MobileCheck {
    MobileCheck {
        kind,
        label: format!("{kind:?}"),
        text: "text".into(),
        tone,
        source,
        links: Vec::new(),
        pending: false,
        links_unreadable: None,
        log_on_desktop: false,
    }
}

fn read(path: &str, head: &str, at: u64, checks: Vec<MobileCheck>) -> MobileReadiness {
    let count = |tone| checks.iter().filter(|c| c.tone == Some(tone)).count();
    let counts = MobileCounts {
        blockers: count(MobileTone::Blocker),
        warnings: count(MobileTone::Warning),
    };
    let summary =
        checks
            .iter()
            .any(|c| c.tone.is_some())
            .then(|| match (counts.blockers, counts.warnings) {
                (0, 0) => (MobileTone::Okay, "Ready to merge".to_string()),
                (b, 0) => (MobileTone::Blocker, format!("{b} blockers")),
                (0, w) => (MobileTone::Warning, format!("{w} warnings")),
                (b, w) => (MobileTone::Blocker, format!("{b} blockers, {w} warnings")),
            });
    MobileReadiness {
        path: path.into(),
        target: MobileReadinessTarget::Worktree,
        head: Some(head.into()),
        read_at_ms: at,
        counts,
        summary: summary.map(|(tone, text)| MobileSummary {
            tone,
            pending: false,
            text,
        }),
        checks,
        worktrees: Vec::new(),
        overlaps: Vec::new(),
    }
}

fn green(path: &str, head: &str, at: u64) -> ReadinessSnapshot {
    read(
        path,
        head,
        at,
        vec![
            check(
                MobileCheckKind::Gate,
                MobileSource::Read,
                Some(MobileTone::Okay),
            ),
            check(
                MobileCheckKind::Conflicts,
                MobileSource::Read,
                Some(MobileTone::Okay),
            ),
            check(
                MobileCheckKind::GithubChecks,
                MobileSource::NotApplicable,
                None,
            ),
        ],
    )
    .into()
}

fn red(path: &str, head: &str, at: u64) -> ReadinessSnapshot {
    read(
        path,
        head,
        at,
        vec![
            check(
                MobileCheckKind::Gate,
                MobileSource::Read,
                Some(MobileTone::Blocker),
            ),
            check(
                MobileCheckKind::Base,
                MobileSource::Read,
                Some(MobileTone::Warning),
            ),
        ],
    )
    .into()
}

fn live(generation: &str) -> Option<String> {
    Some(generation.into())
}

/// A model that has read `snapshot` over connection `generation`.
fn read_over(path: &str, generation: &str, snapshot: ReadinessSnapshot) -> ReadinessModel {
    let model = ReadinessModel::new(path.into());
    let ticket = model.begin();
    assert!(model.finish(
        ticket,
        generation.into(),
        ReadinessOutcome::Read { snapshot }
    ));
    model
}

fn line(view: ReadinessView) -> ReadinessLine {
    readiness_line(view)
}

fn no_okay(snapshot: &ReadinessSnapshot) -> bool {
    snapshot
        .checks
        .iter()
        .all(|check| check.tone != Some(ReadinessTone::Okay))
}

#[test]
fn a_reading_over_the_live_connection_is_current_and_says_ready_to_merge() {
    let model = read_over("/w", "g1", green("/w", "a", 10));
    let view = model.view(live("g1"));
    let ReadinessView::Current {
        snapshot,
        refreshing,
    } = &view
    else {
        panic!("{view:?}")
    };
    assert!(!refreshing);
    assert_eq!(snapshot.head.as_deref(), Some("a"));
    assert_eq!(
        line(view),
        ReadinessLine {
            text: "Ready to merge".into(),
            tone: Some(ReadinessTone::Okay),
            confirmed: true,
        }
    );
}

#[test]
fn a_disconnect_after_a_green_read_keeps_the_data_as_last_known_with_no_verdict() {
    let model = read_over("/w", "g1", green("/w", "a", 10));
    let view = model.view(None);
    let ReadinessView::LastKnown {
        snapshot,
        read_at_ms,
        why,
        ..
    } = &view
    else {
        panic!("{view:?}")
    };
    assert_eq!((*read_at_ms, why), (10, &LastKnownWhy::Disconnected));
    assert!(no_okay(snapshot), "no check stays green");
    assert_eq!(snapshot.checks.len(), 3, "the rows are still there");
    let said = line(view);
    assert!(!said.text.contains("Ready to merge"), "{said:?}");
    assert_eq!((said.tone, said.confirmed), (None, false));
}

#[test]
fn the_connection_coming_back_does_not_make_an_old_reading_current() {
    let model = read_over("/w", "g1", green("/w", "a", 10));
    let view = model.view(live("g2"));
    assert!(matches!(
        &view,
        ReadinessView::LastKnown {
            why: LastKnownWhy::Reconnected,
            ..
        }
    ));
    assert!(!line(view).text.contains("Ready to merge"));
    assert!(model.wants_read(live("g2")), "a read is due on the new one");
    assert!(!model.wants_read(live("g1")));
    assert!(!model.wants_read(None));
}

#[test]
fn leaving_the_foreground_makes_the_reading_last_known_until_read_again() {
    let model = read_over("/w", "g1", green("/w", "a", 10));
    model.away();
    assert!(matches!(
        model.view(live("g1")),
        ReadinessView::LastKnown {
            why: LastKnownWhy::Away,
            ..
        }
    ));
    assert!(model.wants_read(live("g1")));
    let ticket = model.begin();
    assert!(model.finish(
        ticket,
        "g1".into(),
        ReadinessOutcome::Read {
            snapshot: green("/w", "a", 20)
        }
    ));
    assert!(matches!(
        model.view(live("g1")),
        ReadinessView::Current { .. }
    ));
}

#[test]
fn a_new_head_replaces_the_reading_whole_and_an_old_gate_pass_is_not_carried() {
    let model = read_over("/w", "g1", green("/w", "a", 10));
    let ticket = model.begin();
    let view = model.view(live("g1"));
    assert!(
        matches!(
            &view,
            ReadinessView::Current {
                refreshing: true,
                ..
            }
        ),
        "{view:?}"
    );
    assert!(
        model.finish(
            ticket,
            "g1".into(),
            ReadinessOutcome::Read {
                // The gate of the new head has not passed, and says so.
                snapshot: read(
                    "/w",
                    "b",
                    20,
                    vec![
                        check(
                            MobileCheckKind::Gate,
                            MobileSource::Unavailable {
                                reason: "no verdict for this commit".into(),
                            },
                            None,
                        ),
                        check(
                            MobileCheckKind::Conflicts,
                            MobileSource::Read,
                            Some(MobileTone::Okay),
                        ),
                    ]
                )
                .into()
            }
        )
    );
    let ReadinessView::Current { snapshot, .. } = model.view(live("g1")) else {
        panic!("current")
    };
    assert_eq!(snapshot.head.as_deref(), Some("b"));
    let gate = &snapshot.checks[0];
    assert_eq!((gate.tone, gate.kind), (None, ReadinessKind::Gate));
    assert!(matches!(gate.source, ReadinessSource::Unavailable { .. }));
}

#[test]
fn another_path_s_reading_never_replaces_this_one() {
    let model = read_over("/w", "g1", red("/w", "a", 10));
    let ticket = model.begin();
    assert!(!model.finish(
        ticket,
        "g1".into(),
        ReadinessOutcome::Read {
            snapshot: green("/other", "x", 99)
        }
    ));
    let ReadinessView::Current { snapshot, .. } = model.view(live("g1")) else {
        panic!("current")
    };
    assert_eq!((snapshot.path.as_str(), snapshot.read_at_ms), ("/w", 10));
    // Nor does one fill a path that has nothing yet.
    let empty = ReadinessModel::new("/w".into());
    let ticket = empty.begin();
    assert!(!empty.finish(
        ticket,
        "g1".into(),
        ReadinessOutcome::Read {
            snapshot: green("/other", "x", 99)
        }
    ));
    assert_eq!(empty.view(live("g1")), ReadinessView::Loading);
}

#[test]
fn a_late_answer_of_an_earlier_read_is_not_taken_in() {
    let model = ReadinessModel::new("/w".into());
    let first = model.begin();
    let second = model.begin();
    assert!(model.finish(
        second,
        "g1".into(),
        ReadinessOutcome::Read {
            snapshot: red("/w", "b", 20)
        }
    ));
    assert!(!model.finish(
        first,
        "g1".into(),
        ReadinessOutcome::Read {
            snapshot: green("/w", "a", 10)
        }
    ));
    assert!(!model.finish(
        first,
        "g1".into(),
        ReadinessOutcome::Failed { why: "late".into() }
    ));
    let ReadinessView::Current { snapshot, .. } = model.view(live("g1")) else {
        panic!("current")
    };
    assert_eq!(snapshot.head.as_deref(), Some("b"));
}

#[test]
fn a_read_older_than_the_one_shown_over_the_same_connection_does_not_replace_it() {
    let model = read_over("/w", "g1", red("/w", "b", 20));
    let ticket = model.begin();
    assert!(!model.finish(
        ticket,
        "g1".into(),
        ReadinessOutcome::Read {
            snapshot: green("/w", "a", 10)
        }
    ));
    let ReadinessView::Current { snapshot, .. } = model.view(live("g1")) else {
        panic!("current")
    };
    assert_eq!(snapshot.head.as_deref(), Some("b"));
}

#[test]
fn a_failed_read_keeps_the_last_data_as_last_known_and_is_not_retried_by_itself() {
    let model = read_over("/w", "g1", green("/w", "a", 10));
    let ticket = model.begin();
    assert!(model.finish(
        ticket,
        "g1".into(),
        ReadinessOutcome::Failed {
            why: "the work host stopped answering".into()
        }
    ));
    let view = model.view(live("g1"));
    let ReadinessView::LastKnown { snapshot, why, .. } = &view else {
        panic!("{view:?}")
    };
    assert_eq!(
        why,
        &LastKnownWhy::ReadFailed {
            why: "the work host stopped answering".into()
        }
    );
    assert!(no_okay(snapshot));
    assert!(!line(view).text.contains("Ready to merge"));
    assert!(!model.wants_read(live("g1")), "no loop on a failing read");
    assert!(model.wants_read(live("g2")), "but a new connection reads");
}

#[test]
fn without_data_a_failed_read_is_failed_and_a_disconnection_says_so() {
    let model = ReadinessModel::new("/w".into());
    assert_eq!(
        model.view(None),
        ReadinessView::Failed {
            why: DISCONNECTED.into()
        }
    );
    assert_eq!(model.view(live("g1")), ReadinessView::Loading);
    assert!(model.wants_read(live("g1")));
    let ticket = model.begin();
    assert_eq!(model.view(live("g1")), ReadinessView::Loading);
    assert!(!model.wants_read(live("g1")), "one read at a time");
    model.finish(
        ticket,
        "g1".into(),
        ReadinessOutcome::Failed { why: "nope".into() },
    );
    assert_eq!(
        model.view(live("g1")),
        ReadinessView::Failed { why: "nope".into() }
    );
    // The failure was of another connection: this one reads again.
    assert_eq!(model.view(live("g2")), ReadinessView::Loading);
}

#[test]
fn an_old_host_is_unsupported_and_its_line_tells_to_update() {
    let model = ReadinessModel::new("/w".into());
    let ticket = model.begin();
    model.finish(ticket, "g1".into(), ReadinessOutcome::Unsupported);
    let view = model.view(live("g1"));
    assert_eq!(view, ReadinessView::Unsupported);
    assert_eq!(line(view).text, "Update Tsumugi on the work machine");
    assert!(!model.wants_read(live("g1")));
}

#[test]
fn a_host_that_stops_speaking_the_ask_after_a_reading_keeps_it_as_last_known() {
    let model = read_over("/w", "g1", green("/w", "a", 10));
    let ticket = model.begin();
    model.finish(ticket, "g2".into(), ReadinessOutcome::Unsupported);
    let view = model.view(live("g2"));
    assert!(matches!(
        &view,
        ReadinessView::LastKnown {
            why: LastKnownWhy::HostUnsupported,
            ..
        }
    ));
    assert!(!line(view).text.contains("Ready to merge"));
}

#[test]
fn a_check_that_was_not_read_is_never_passed_whatever_the_host_sent() {
    for source in [
        MobileSource::NotConfigured,
        MobileSource::NotApplicable,
        MobileSource::Unavailable {
            reason: "offline".into(),
        },
    ] {
        let shown: ReadinessCheck = check(
            MobileCheckKind::Gate,
            source.clone(),
            Some(MobileTone::Okay),
        )
        .into();
        assert_eq!(shown.tone, None, "{source:?}");
    }
    let read: ReadinessCheck = check(
        MobileCheckKind::Gate,
        MobileSource::Read,
        Some(MobileTone::Okay),
    )
    .into();
    assert_eq!(read.tone, Some(ReadinessTone::Okay));
}

#[test]
fn an_unavailable_source_never_reads_as_ready_to_merge() {
    let snapshot: ReadinessSnapshot = read(
        "/w",
        "a",
        10,
        vec![
            check(
                MobileCheckKind::Conflicts,
                MobileSource::Read,
                Some(MobileTone::Okay),
            ),
            check(
                MobileCheckKind::GithubChecks,
                MobileSource::Unavailable {
                    reason: "offline".into(),
                },
                None,
            ),
        ],
    )
    .into();
    let model = read_over("/w", "g1", snapshot);
    let said = line(model.view(live("g1")));
    assert_eq!(said.text, "Some checks could not be read");
    assert_eq!((said.tone, said.confirmed), (None, true));
}

#[test]
fn nothing_read_is_not_a_verdict() {
    let snapshot: ReadinessSnapshot = read(
        "/w",
        "a",
        10,
        vec![check(
            MobileCheckKind::Gate,
            MobileSource::NotConfigured,
            None,
        )],
    )
    .into();
    let model = read_over("/w", "g1", snapshot);
    let said = line(model.view(live("g1")));
    assert_eq!(said.text, "No check could be read");
    assert_eq!(said.tone, None);
}

#[test]
fn the_counts_line_follows_the_hosts_counts_and_marks_a_stale_one() {
    let model = read_over("/w", "g1", red("/w", "a", 10));
    assert_eq!(
        line(model.view(live("g1"))),
        ReadinessLine {
            text: "1 blockers, 1 warnings".into(),
            tone: Some(ReadinessTone::Blocker),
            confirmed: true,
        }
    );
    assert_eq!(
        line(model.view(None)),
        ReadinessLine {
            text: "1 blockers, 1 warnings when last read".into(),
            tone: Some(ReadinessTone::Blocker),
            confirmed: false,
        }
    );
    let warned: ReadinessSnapshot = read(
        "/w",
        "a",
        10,
        vec![check(
            MobileCheckKind::Base,
            MobileSource::Read,
            Some(MobileTone::Warning),
        )],
    )
    .into();
    let said = line(ReadinessView::Current {
        snapshot: warned,
        refreshing: false,
    });
    assert_eq!(
        (said.tone, said.confirmed),
        (Some(ReadinessTone::Warning), true)
    );
}

#[test]
fn the_line_words_the_counts_itself_when_the_host_sent_no_summary() {
    let mut snapshot = red("/w", "a", 10);
    snapshot.attention = None;
    snapshot.blockers = 1;
    snapshot.warnings = 2;
    let said = line(ReadinessView::Current {
        snapshot: snapshot.clone(),
        refreshing: false,
    });
    assert_eq!(said.text, "1 blocker, 2 warnings");
    snapshot.blockers = 0;
    snapshot.warnings = 1;
    let said = line(ReadinessView::Current {
        snapshot,
        refreshing: false,
    });
    assert_eq!(said.text, "1 warning");
}

#[test]
fn a_reading_carries_no_ready_wording_of_its_own() {
    let snapshot = green("/w", "a", 10);
    assert_eq!(snapshot.attention, None);
    assert!(
        !format!("{snapshot:?}").contains("Ready to merge"),
        "only the line says it, and only of a current reading"
    );
}

#[test]
fn a_last_known_green_reading_says_nothing_to_attend_to_without_a_tone() {
    let model = read_over("/w", "g1", green("/w", "a", 10));
    assert_eq!(
        line(model.view(None)),
        ReadinessLine {
            text: "Nothing to attend to when last read".into(),
            tone: None,
            confirmed: false,
        }
    );
}

#[test]
fn loading_and_failed_lines_carry_no_verdict() {
    for view in [
        ReadinessView::Loading,
        ReadinessView::Unsupported,
        ReadinessView::Failed { why: "x".into() },
    ] {
        let said = line(view);
        assert_eq!((said.tone, said.confirmed), (None, false));
    }
}

#[test]
fn the_conversion_keeps_every_field() {
    let wire = MobileReadiness {
        path: "/repo/task".into(),
        target: MobileReadinessTarget::TaskFolder,
        head: Some("abc".into()),
        read_at_ms: 1_700_000_000_000,
        counts: MobileCounts {
            blockers: 1,
            warnings: 2,
        },
        summary: Some(MobileSummary {
            tone: MobileTone::Blocker,
            pending: false,
            text: "1 blocker, 2 warnings".into(),
        }),
        checks: vec![
            MobileCheck {
                links: vec![
                    MobileLink::PullRequest { url: "u1".into() },
                    MobileLink::CheckLog {
                        name: "test".into(),
                        url: "u2".into(),
                    },
                    MobileLink::ReviewThreads { url: "u3".into() },
                    MobileLink::LocalReview {
                        rev: Some(Rev::Range("a".into(), "b".into())),
                    },
                    MobileLink::LocalReview { rev: None },
                    MobileLink::TaskWorktree {
                        path: "/repo/task/api".into(),
                    },
                ],
                links_unreadable: Some("gh is not logged in".into()),
                log_on_desktop: true,
                label: "Gate".into(),
                text: "failed".into(),
                ..check(
                    MobileCheckKind::Gate,
                    MobileSource::Read,
                    Some(MobileTone::Blocker),
                )
            },
            check(
                MobileCheckKind::GithubReview,
                MobileSource::Unavailable {
                    reason: "offline".into(),
                },
                None,
            ),
        ],
        worktrees: vec![MobileTaskWorktree {
            path: "/repo/task/api".into(),
            repository: "/repo/api".into(),
            repository_name: "api".into(),
            branch: Some("task".into()),
            ahead: Some(2),
            unmerged: true,
        }],
        overlaps: Vec::new(),
    };
    let phone: ReadinessSnapshot = wire.into();
    assert_eq!(
        phone,
        ReadinessSnapshot {
            path: "/repo/task".into(),
            target: ReadinessTarget::TaskFolder,
            head: Some("abc".into()),
            read_at_ms: 1_700_000_000_000,
            blockers: 1,
            warnings: 2,
            attention: Some("1 blocker, 2 warnings".into()),
            attention_pending: false,
            checks: vec![
                ReadinessCheck {
                    kind: ReadinessKind::Gate,
                    label: "Gate".into(),
                    text: "failed".into(),
                    tone: Some(ReadinessTone::Blocker),
                    source: ReadinessSource::Read,
                    links: vec![
                        ReadinessLink::PullRequest { url: "u1".into() },
                        ReadinessLink::CheckLog {
                            name: "test".into(),
                            url: "u2".into()
                        },
                        ReadinessLink::ReviewThreads { url: "u3".into() },
                        ReadinessLink::LocalReview {
                            rev: Some(ReadinessRev::Range {
                                from: "a".into(),
                                to: "b".into()
                            })
                        },
                        ReadinessLink::LocalReview { rev: None },
                        ReadinessLink::TaskWorktree {
                            path: "/repo/task/api".into()
                        },
                    ],
                    links_unreadable: Some("gh is not logged in".into()),
                    log_on_desktop: true,
                },
                ReadinessCheck {
                    kind: ReadinessKind::GithubReview,
                    label: "GithubReview".into(),
                    text: "text".into(),
                    tone: None,
                    source: ReadinessSource::Unavailable {
                        reason: "offline".into()
                    },
                    links: Vec::new(),
                    links_unreadable: None,
                    log_on_desktop: false,
                },
            ],
            worktrees: vec![ReadinessWorktree {
                path: "/repo/task/api".into(),
                repository: "/repo/api".into(),
                repository_name: "api".into(),
                branch: Some("task".into()),
                ahead: Some(2),
                unmerged: true,
            }],
        }
    );
}

#[test]
fn every_kind_rev_and_target_converts() {
    let kinds = [
        (MobileCheckKind::WorkingCopy, ReadinessKind::WorkingCopy),
        (MobileCheckKind::Conflicts, ReadinessKind::Conflicts),
        (MobileCheckKind::Base, ReadinessKind::Base),
        (MobileCheckKind::Gate, ReadinessKind::Gate),
        (MobileCheckKind::GithubChecks, ReadinessKind::GithubChecks),
        (MobileCheckKind::LocalReview, ReadinessKind::LocalReview),
        (MobileCheckKind::GithubReview, ReadinessKind::GithubReview),
        (MobileCheckKind::TaskWorktrees, ReadinessKind::TaskWorktrees),
        (MobileCheckKind::Overlap, ReadinessKind::Overlap),
    ];
    for (wire, phone) in kinds {
        assert_eq!(
            ReadinessCheck::from(check(wire, MobileSource::Read, None)).kind,
            phone
        );
    }
    for (rev, phone) in [
        (Rev::WorkingCopy, ReadinessRev::WorkingCopy),
        (
            Rev::Commit("c".into()),
            ReadinessRev::Commit { id: "c".into() },
        ),
        (
            Rev::Branch("b".into()),
            ReadinessRev::Branch { base: "b".into() },
        ),
        (
            Rev::Base("b".into()),
            ReadinessRev::Base { base: "b".into() },
        ),
    ] {
        assert_eq!(ReadinessRev::from(rev), phone);
    }
    let mut wire = read("/w", "a", 1, Vec::new());
    wire.target = MobileReadinessTarget::Worktree;
    assert_eq!(
        ReadinessSnapshot::from(wire).target,
        ReadinessTarget::Worktree
    );
}

#[test]
fn an_ahead_count_that_could_not_be_read_stays_unknown() {
    let worktree: ReadinessWorktree = MobileTaskWorktree {
        path: "/t/a".into(),
        repository: "/r/a".into(),
        repository_name: "a".into(),
        branch: None,
        ahead: None,
        unmerged: false,
    }
    .into();
    assert_eq!((worktree.ahead, worktree.branch), (None, None));
}

#[test]
fn a_pending_check_and_a_pending_only_line_are_pending_not_warnings() {
    let pending = MobileCheck {
        pending: true,
        ..check(
            MobileCheckKind::Gate,
            MobileSource::Read,
            Some(MobileTone::Warning),
        )
    };
    let mut wire = read("/w", "a", 10, vec![pending]);
    wire.summary = Some(MobileSummary {
        tone: MobileTone::Warning,
        pending: true,
        text: "1 pending".into(),
    });
    let snapshot: ReadinessSnapshot = wire.into();
    assert_eq!(snapshot.checks[0].tone, Some(ReadinessTone::Pending));
    let said = readiness_line(ReadinessView::Current {
        snapshot: snapshot.clone(),
        refreshing: false,
    });
    assert_eq!(
        (said.text.as_str(), said.tone, said.confirmed),
        ("1 pending", Some(ReadinessTone::Pending), true)
    );
    let said = readiness_line(ReadinessView::LastKnown {
        snapshot,
        read_at_ms: 10,
        why: LastKnownWhy::Away,
        refreshing: false,
    });
    assert_eq!(said.tone, Some(ReadinessTone::Pending));
    // A plain warning stays amber.
    let warned: ReadinessSnapshot = read(
        "/w",
        "a",
        10,
        vec![check(
            MobileCheckKind::Base,
            MobileSource::Read,
            Some(MobileTone::Warning),
        )],
    )
    .into();
    assert_eq!(warned.checks[0].tone, Some(ReadinessTone::Warning));
}
