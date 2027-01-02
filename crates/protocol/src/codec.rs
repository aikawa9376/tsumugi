use serde::Serialize;
use serde::de::DeserializeOwned;

/// A line that does not hold the message it was read as.
#[derive(Debug, thiserror::Error)]
#[error("cannot read the message: {0}")]
pub struct DecodeError(#[from] serde_json::Error);

/// `message` as one line of JSON, ending in a newline, as it goes on the
/// wire.
pub fn encode<T: Serialize>(message: &T) -> String {
    let mut line =
        serde_json::to_string(message).expect("a protocol message always serializes to JSON");
    line.push('\n');
    line
}

/// The message one line holds, with or without its newline.
pub fn decode<T: DeserializeOwned>(line: impl AsRef<str>) -> Result<T, DecodeError> {
    Ok(serde_json::from_str(line.as_ref().trim_end_matches('\n'))?)
}

#[cfg(test)]
#[test]
fn task_consumption_and_optional_cache_counts_round_trip() {
    use crate::{DetailsChange, DetailsWork};
    use tsumugi_model::{TaskUsage, Tokens};

    let usage = TaskUsage {
        tokens: Some(Tokens {
            input: 9,
            output: 2,
            cached: None,
            cache_write: Some(0),
        }),
        estimated_cost: Some(0.5),
        without_tokens: 1,
        unpriced: 2,
    };
    let change = DetailsChange::TaskUsage {
        task: "task-a".into(),
        usage: Some(usage.clone()),
    };
    let change = crate::decode::<DetailsChange>(crate::encode(&change)).unwrap();
    let mut work = DetailsWork::default();
    assert!(work.apply(change.clone()));
    assert!(!work.apply(change));
    assert_eq!(work.task_usage.get("task-a"), Some(&usage));
    assert!(work.apply(DetailsChange::TaskUsage {
        task: "task-a".into(),
        usage: None
    }));
    assert!(work.task_usage.is_empty());

    let tokens: Tokens = crate::decode(r#"{"input":9,"output":2,"cached":4}"#).unwrap();
    assert_eq!(tokens.cached, Some(4));
    assert_eq!(tokens.cache_write, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KEEP_FILE, MAX_KEPT_FILE_BYTES, SPOKEN, TURN_SNAPSHOTS};
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    use tsumugi_model::Past;
    use tsumugi_model::files::Entry;
    use tsumugi_model::links::Links;
    use tsumugi_model::repository::Marks;
    use tsumugi_model::repository::{Listing, Rev, Spot};
    use tsumugi_model::testing::{session, shell};
    use tsumugi_model::usage::{Limit, Severity, Window};

    use crate::testing::{listed, patch, snapshot};
    use crate::{
        AgentFacts, AgentsWork, Change, Colours, CommandsRead, CommandsSight, Composed,
        ConfigChange, ConfigFile, ConfigWork, Configured, ConsoleChange, ConsoleWork,
        ConversationRead, DetailsChange, DetailsWork, Dialog, Event, FileText, HistoryRead, Offers,
        PastChange, PastSight, PastWork, PickChange, PickSight, PickWork, PlaceChange, PlaceRead,
        PlaceWork, PromptChange, PromptWork, RepositoryRead, RepositorySight, Request, Seq,
        SessionRead, Sight, SystemUsage, ThemeKind, ThemeListed, ThemeRead, Told, TreeChange,
        TreeSight, Typing, Version, WorkSnapshot,
    };

    #[test]
    fn layout_batches_keep_wide_terminal_ids_and_individual_errors() {
        use crate::{Answer, Ask, LayoutTerminal};
        round_trips(Ask::StartLayout {
            dir: "/p".into(),
            panes: vec![Default::default(); 2],
            cols: 80,
            rows: 24,
        });
        round_trips(Answer::LayoutStarted {
            results: vec![
                Ok(LayoutTerminal(tsumugi_model::TerminalSession {
                    id: u128::MAX,
                    ..Default::default()
                })),
                Err("gone".into()),
            ],
        });
        round_trips(Ask::ReleaseLayout {
            ids: [u128::MAX].into(),
        });
    }

    fn round_trips<T>(message: T)
    where
        T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        let line = encode(&message);
        assert!(line.ends_with('\n'));
        assert_eq!(line.matches('\n').count(), 1, "one line: {line:?}");
        assert_eq!(decode::<T>(&line).unwrap(), message);
    }

    #[test]
    fn linked_pull_requests_and_refresh_demand_round_trip() {
        use tsumugi_model::github::{LinkedPull, PullKey, PullStage};
        let key = PullKey {
            repository: "org/repo".into(),
            number: 13,
        };
        let sight = Sight {
            linked_pulls: crate::LinkedPullSight {
                pulls: [key.clone()].into(),
                overview: true,
            },
            ..Default::default()
        };
        round_trips(Request::Watch(Box::new(sight)));
        let mut work = crate::WorkSnapshot::default();
        let mut link = LinkedPull {
            key,
            title: "Deliver changes".into(),
            url: "https://github.com/org/repo/pull/13".into(),
            stage: Some(PullStage::Draft),
            stale: false,
        };
        work.tree
            .linked_pulls
            .insert("task".into(), vec![link.clone()]);
        work.tree
            .linked_pulls
            .insert("issue".into(), vec![link.clone()]);
        round_trips(Event::Snapshot(Box::new(work.clone())));
        link.stage = Some(PullStage::Merged);
        let change = TreeChange::LinkedPulls {
            issues: [
                ("task".into(), vec![link.clone()]),
                ("issue".into(), vec![link]),
            ]
            .into(),
        };
        round_trips(change.clone());
        let issues = work.tree.local_issues.clone();
        assert!(work.apply(change.into()));
        assert_eq!(work.tree.local_issues, issues);
    }

    #[test]
    fn guides_are_read_kept_deleted_and_generated_over_the_work_protocol() {
        use crate::{Answer, Ask, REVIEW_GUIDE};
        use tsumugi_model::repository::Rev;
        use tsumugi_model::review::{Guide, GuideDraft, GuideFreshness, JudgedGuide};

        let worktree: std::path::PathBuf = "/w/メモ".into();
        let rev = Rev::Base("abc".into());
        let draft = GuideDraft {
            summary: "One.\nTwo.".into(),
            sections: vec![],
        };
        let read = Ask::ReviewGuide {
            worktree: worktree.clone(),
            rev: rev.clone(),
        };
        assert!(!read.mutates());
        for ask in [
            read,
            Ask::KeepReviewGuide {
                worktree: worktree.clone(),
                rev: rev.clone(),
                draft: Box::new(draft.clone()),
            },
            Ask::DeleteReviewGuide {
                worktree: worktree.clone(),
                rev: rev.clone(),
            },
            Ask::GenerateReviewGuide {
                worktree,
                rev: rev.clone(),
                profile: None,
                args: vec![],
                template: "{basePrompt}".into(),
            },
        ] {
            round_trips(Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            });
        }
        round_trips(Event::Answer {
            asked: 1,
            answer: Answer::ReviewGuide {
                guide: Some(Box::new(JudgedGuide {
                    guide: Guide {
                        rev,
                        draft,
                        digests: [("a".into(), "1".into())].into(),
                    },
                    freshness: GuideFreshness::Stale {
                        paths: vec!["a".into()],
                    },
                })),
            },
        });
        assert_eq!(
            crate::agree(SPOKEN, &[Version(37), Version(38)]),
            Some(REVIEW_GUIDE)
        );
    }

    #[test]
    fn mobile_review_reads_and_mutations_round_trip() {
        use crate::{Ask, MobileReviewRead, ReviewScope};
        use tsumugi_model::repository::Rev;

        let scope = ReviewScope {
            worktree: "/w/メモ".into(),
            rev: Rev::Base("abc".into()),
        };
        let read = Ask::ReadMobileReview {
            session: "one".into(),
            read: MobileReviewRead::File {
                scope: scope.clone(),
                path: "src/メモ.rs".into(),
            },
            range: Default::default(),
        };
        let generate = Ask::StartMobileReviewGuide {
            session: "one".into(),
            scope: scope.clone(),
            range: Default::default(),
        };
        let send = Ask::SendMobileReview {
            session: "one".into(),
            scope,
            preview: "Review these changes".into(),
            range: Default::default(),
        };
        assert!(!read.mutates());
        assert!(generate.mutates());
        assert!(send.mutates());
        for ask in [read, generate, send] {
            round_trips(Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            });
        }
    }

    #[test]
    fn a_review_range_is_sent_only_where_it_is_not_the_default() {
        use crate::{
            Answer, Ask, MobileReviewOverview, MobileReviewRead, ReviewRange, ReviewScope,
        };
        use tsumugi_model::repository::Rev;

        let scope = ReviewScope {
            worktree: "/w".into(),
            rev: Rev::WorkingCopy,
        };
        let asks = |range| {
            [
                Ask::ReadMobileReview {
                    session: "one".into(),
                    read: MobileReviewRead::Overview,
                    range,
                },
                Ask::StartMobileReviewGuide {
                    session: "one".into(),
                    scope: scope.clone(),
                    range,
                },
                Ask::SendMobileReview {
                    session: "one".into(),
                    scope: scope.clone(),
                    preview: "p".into(),
                    range,
                },
            ]
        };
        for ask in asks(ReviewRange::Uncommitted) {
            assert_eq!(ask.review_range(), ReviewRange::Uncommitted);
            assert!(
                encode(&Request::Ask {
                    asked: 1,
                    ask: Box::new(ask.clone()),
                })
                .contains(r#""range":"uncommitted""#)
            );
            round_trips(Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            });
        }
        // The default is not written, so a host that predates the range reads
        // the ask exactly as it was, and an ask that omits it is the default.
        for ask in asks(ReviewRange::Worktree) {
            let line = encode(&Request::Ask {
                asked: 1,
                ask: Box::new(ask.clone()),
            });
            assert!(!line.contains("range"), "{line}");
            assert_eq!(ask.review_range(), ReviewRange::Worktree);
            assert_eq!(
                decode::<Request>(&line).unwrap(),
                Request::Ask {
                    asked: 1,
                    ask: Box::new(ask)
                }
            );
        }
        assert_eq!(Ask::ReadCatchUp.review_range(), ReviewRange::Worktree);

        let overview = |range, worktree_base: Option<&str>| MobileReviewOverview {
            scope: scope.clone(),
            files: vec![],
            generation: None,
            range,
            worktree_base: worktree_base.map(str::to_owned),
        };
        for shown in [
            overview(ReviewRange::Worktree, Some("main")),
            overview(ReviewRange::Uncommitted, Some("origin/メイン")),
            overview(ReviewRange::Worktree, None),
        ] {
            round_trips(Event::Answer {
                asked: 1,
                answer: Answer::MobileReviewOverview {
                    overview: Box::new(shown),
                },
            });
        }
        // What a host without version 70 answers is still an overview.
        let old = r#"{"scope":{"worktree":"/w","rev":"WorkingCopy"},"files":[],"generation":null}"#;
        let old: MobileReviewOverview = serde_json::from_str(old).unwrap();
        assert_eq!(old.range, ReviewRange::Worktree);
        assert_eq!(old.worktree_base, None);
        let line = serde_json::to_string(&old).unwrap();
        assert!(
            !line.contains("range") && !line.contains("worktree_base"),
            "{line}"
        );
    }

    #[test]
    fn resuming_a_review_round_trips_and_only_moving_and_confirming_mutate() {
        use crate::{Answer, Ask, MobileReviewRead, ReviewScope};
        use tsumugi_model::repository::{DiffKind, DiffLine, Rev};
        use tsumugi_model::review::{Anchor, Comment, Freshness, Side};
        use tsumugi_model::review_resume::{
            CommentHistory, ResumeState, ReviewPosition, ReviewResume, ReviewSince, SpotNow,
        };

        let scope = ReviewScope {
            worktree: "/w/メモ".into(),
            rev: Rev::Base("abc".into()),
        };
        let position = ReviewPosition {
            section: 1,
            title: "メモ".into(),
            item: Some(0),
            path: Some("src/メモ.rs".into()),
        };
        let reads = [
            Ask::ReadReviewResume {
                scope: scope.clone(),
            },
            Ask::ReadReviewSince {
                scope: scope.clone(),
            },
            Ask::ReadReviewCommentHistory {
                scope: scope.clone(),
            },
        ];
        let writes = [
            Ask::MoveReviewPosition {
                scope: scope.clone(),
                guide: "g".into(),
                based_on: 4,
                position: position.clone(),
            },
            Ask::ConfirmReviewPoint {
                scope,
                token: "t".into(),
            },
        ];
        assert!(reads.iter().all(|ask| !ask.mutates()));
        assert!(writes.iter().all(Ask::mutates));
        for ask in reads.into_iter().chain(writes) {
            round_trips(Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            });
        }
        for read in [
            MobileReviewRead::Resume,
            MobileReviewRead::Since,
            MobileReviewRead::Comments,
        ] {
            let ask = Ask::ReadMobileReview {
                session: "one".into(),
                read,
                range: Default::default(),
            };
            assert!(!ask.mutates());
            round_trips(Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            });
        }
        let resume = ReviewResume {
            revision: 2,
            guide: Some("g".into()),
            state: ResumeState::Continue { position },
        };
        let since = ReviewSince {
            confirmed_at_ms: None,
            token: "t".into(),
            files: vec![],
            unchanged: 0,
        };
        let history = CommentHistory {
            comment: Comment {
                id: 1,
                rev: Rev::WorkingCopy,
                anchor: Anchor {
                    path: "a".into(),
                    side: Side::New,
                    start: 1,
                    end: 1,
                },
                quoted: vec!["x".into()],
                text: "why".into(),
                resolved: false,
                sent: false,
                author: None,
                github: None,
            },
            freshness: Freshness::Outdated,
            first_text: "why".into(),
            before: vec![DiffLine {
                kind: DiffKind::Added,
                text: "+x".into(),
            }],
            now: SpotNow::Gone,
        };
        for answer in [
            Answer::ReviewResume {
                resume: Box::new(resume.clone()),
            },
            Answer::ReviewPositionMoved {
                accepted: false,
                resume: Box::new(resume),
            },
            Answer::ReviewSince {
                since: Box::new(since.clone()),
            },
            Answer::ReviewConfirmed {
                confirmed: true,
                since: Box::new(since),
            },
            Answer::ReviewCommentHistory {
                comments: vec![history],
            },
        ] {
            round_trips(Event::Answer { asked: 1, answer });
        }
    }

    #[test]
    fn readiness_reads_round_trip_without_marking_a_mutation() {
        use crate::{
            Answer, Ask, GateRead, GateStatus, LocalReview, ReadinessRead, UnmergedWorktree,
        };
        let ask = Ask::Readiness {
            worktree: "/task/api".into(),
        };
        assert!(!ask.mutates());
        round_trips(Request::Ask {
            asked: 9,
            ask: Box::new(ask),
        });
        round_trips(Event::Answer {
            asked: 9,
            answer: Answer::Readiness(ReadinessRead {
                gate: Some(GateRead {
                    commit: "abc".into(),
                    status: GateStatus::Failed {
                        terminal: Some(tsumugi_model::TerminalResourceId::new()),
                    },
                }),
                local_review: Some(LocalReview {
                    open: 1,
                    first: Some(Rev::WorkingCopy),
                }),
                ..ReadinessRead::default()
            }),
        });
        round_trips(Event::Answer {
            asked: 10,
            answer: Answer::Readiness(ReadinessRead {
                unmerged_worktrees: Some(vec![UnmergedWorktree {
                    path: "/task/api".into(),
                    repository: "/repo/api".into(),
                }]),
                ..ReadinessRead::default()
            }),
        });
    }

    #[test]
    fn worktree_pin_asks_carry_the_desired_state_and_are_mutations() {
        for pinned in [true, false] {
            let ask = crate::Ask::SetWorktreePinned {
                path: "/w-wt/keep".into(),
                pinned,
            };
            assert!(ask.mutates());
            round_trips(Request::Ask {
                asked: 24,
                ask: Box::new(ask),
            });
        }
    }

    #[test]
    fn an_older_cleanup_row_keeps_its_git_lock_without_a_pin() {
        let standing = crate::decode::<tsumugi_model::WorktreeStanding>(
            r#"{"branch":"keep","changed":0,"unpushed":0,"unmerged":0,"locked":true,"main":false}"#,
        )
        .unwrap();
        assert!(standing.locked && !standing.pinned);
    }

    #[test]
    fn the_waits_are_told_with_or_without_the_replies_among_them() {
        // What a host that does not judge sends, and what an older reader
        // makes of what one that does.
        let old: TreeChange = decode(r#"{"type":"waits","waits":{"a":3}}"#).unwrap();
        assert_eq!(
            old,
            TreeChange::Waits {
                waits: [("a".to_string(), 3)].into(),
                replies: None
            }
        );
        let new = encode(&TreeChange::Waits {
            waits: [("a".to_string(), 3)].into(),
            replies: Some(["a".to_string()].into()),
        });
        let value: serde_json::Value = serde_json::from_str(&new).unwrap();
        assert_eq!(value["waits"], serde_json::json!({"a": 3}));
        assert_eq!(value["replies"], serde_json::json!(["a"]));
        let without = encode(&TreeChange::Waits {
            waits: Default::default(),
            replies: None,
        });
        assert!(!without.contains("replies"), "{without}");
    }

    #[test]
    fn a_new_task_can_be_queued_with_its_leader_and_worker_launches() {
        use crate::Ask;
        let wire = r#"{"type":"start_task","issue":{"id":"task","dir":"","title":"Review","body":"Read it","project":"project"},"launch":{"profile":"review","model":"example-model"},"worker":{"profile":"implement"}}"#;
        let ask: Ask = decode(wire).unwrap();
        assert!(ask.mutates());
        assert_eq!(
            serde_json::to_value(ask).unwrap(),
            serde_json::from_str::<serde_json::Value>(wire).unwrap()
        );
    }

    #[test]
    fn a_conversation_is_previewed_by_asking_and_a_fork_is_a_start_that_says_so() {
        use crate::{Answer, Ask, SessionStart};
        let past = tsumugi_model::Past {
            id: "c1".into(),
            cwd: "/r".into(),
            log: Some("/l/c1.jsonl".into()),
            ..Default::default()
        };
        let ask = Ask::PastPreview {
            past: Box::new(past),
        };
        assert!(!ask.mutates());
        round_trips(ask);
        round_trips(Answer::PastPreview {
            preview: Some(tsumugi_model::Preview {
                first: "hello".into(),
                recent: vec![tsumugi_model::Turn {
                    speaker: tsumugi_model::Speaker::Agent,
                    text: "hi".into(),
                }],
            }),
        });
        let start = SessionStart {
            resume: Some("c1".into()),
            fork: true,
            ..Default::default()
        };
        round_trips(start.clone());
        let plain = encode(&SessionStart::default());
        assert!(!plain.contains("fork"), "{plain}");
        assert!(!SessionStart::default().fork);
    }

    #[test]
    fn a_picture_a_diff_compares_is_asked_by_revision_and_path_and_changes_nothing() {
        use crate::{Answer, Ask};
        let ask = Ask::DiffPicture {
            worktree: "/project with spaces/日本語".into(),
            rev: Some("abc^".into()),
            path: "画像/a b.png".into(),
        };
        assert!(!ask.mutates());
        round_trips(ask);
        round_trips(Ask::DiffPicture {
            worktree: "/w".into(),
            rev: None,
            path: "a.png".into(),
        });
        round_trips(Answer::Picture {
            url: Some("data:image/png;base64,AA==".into()),
        });
        let ask = Ask::DiffFile {
            worktree: "/project with spaces/日本語".into(),
            rev: Some("abc^".into()),
            path: "画像/a b.rs".into(),
        };
        assert!(!ask.mutates());
        round_trips(ask);
        round_trips(Answer::DiffFile {
            text: Some("fn 名前() {}\n".into()),
        });
        round_trips(Answer::DiffFile { text: None });
    }

    #[test]
    fn review_comments_asked_and_changed_round_trip_and_only_changing_them_mutates() {
        use crate::{Answer, Ask};
        use tsumugi_model::repository::Rev;
        use tsumugi_model::review::{Anchor, Change, Comment, Freshness, Judged, NewComment, Side};
        let anchor = Anchor {
            path: "日本語/メモ 1.md".into(),
            side: Side::Old,
            start: 3,
            end: 4,
        };
        let worktree: std::path::PathBuf = "/project with spaces/日本語".into();
        assert!(
            !Ask::Review {
                worktree: worktree.clone()
            }
            .mutates()
        );
        let change = Ask::ChangeReview {
            worktree: worktree.clone(),
            change: Box::new(Change::Add(NewComment {
                rev: Rev::Commit("abc".into()),
                anchor: anchor.clone(),
                quoted: vec!["a\tb".into(), "".into()],
                text: "なぜ?\n理由".into(),
                author: None,
            })),
        };
        assert!(change.mutates());
        round_trips(change);
        round_trips(Ask::Review { worktree });
        round_trips(Answer::Review {
            comments: vec![Judged {
                comment: Comment {
                    id: 7,
                    rev: Rev::WorkingCopy,
                    anchor,
                    quoted: vec!["x".into()],
                    text: "t".into(),
                    resolved: true,
                    sent: true,
                    author: None,
                    github: None,
                },
                freshness: Freshness::Outdated,
            }],
        });
    }

    #[test]
    fn a_branch_s_line_threads_are_asked_without_mutating_and_round_trip() {
        use crate::{Answer, Ask};
        use tsumugi_model::github::{LineRemark, LineThread};
        use tsumugi_model::review::{Anchor, Side};
        let ask = Ask::LineThreads {
            worktree: "/プロジェクト/a b".into(),
        };
        assert!(!ask.mutates());
        round_trips(ask);
        round_trips(Answer::LineThreads {
            threads: vec![LineThread {
                url: "https://github.com/o/r/pull/1#discussion_r1".into(),
                anchor: Anchor {
                    path: "src/メモ.rs".into(),
                    side: Side::New,
                    start: 2,
                    end: 3,
                },
                quoted: vec!["a".into(), "b".into()],
                resolved: false,
                outdated: true,
                remarks: vec![LineRemark {
                    author: "alice".into(),
                    body: "なぜ?".into(),
                }],
            }],
        });
    }

    #[test]
    fn the_lines_agents_wrote_round_trip_and_asking_for_them_does_not_mutate() {
        use crate::{Answer, Ask};
        use tsumugi_model::review::{Written, WrittenRun};
        let ask = Ask::Written {
            worktree: "/project with spaces/日本語".into(),
        };
        assert!(!ask.mutates());
        round_trips(ask);
        round_trips(Answer::Written {
            files: vec![Written {
                path: "日本語/メモ 1.md".into(),
                runs: vec![WrittenRun {
                    start: 2,
                    end: 5,
                    by: "5rsu 名前".into(),
                }],
            }],
        });
    }

    #[test]
    fn schedule_requests_and_listings_round_trip_and_all_change_the_host() {
        use crate::Ask;
        use tsumugi_model::{
            Cadence, NewSchedule, RunOutcome, Schedule, ScheduleEdit, ScheduleRun, ScheduleTarget,
            Weekday,
        };
        let id = tsumugi_model::SessionId::new().to_string();
        let new = NewSchedule {
            id: id.clone(),
            name: "週次の点検".into(),
            prompt: "First line\nSecond line".into(),
            dir: "/project with spaces/日本語".into(),
            profile: Some("work".into()),
            timezone: "Asia/Tokyo".into(),
            cadence: Cadence::Weekly {
                days: vec![Weekday::Mon, Weekday::Thu],
                hour: 9,
                minute: 30,
            },
            target: ScheduleTarget::Session {
                code: "ab12".into(),
            },
            grace_minutes: 720,
        };
        for ask in [
            Ask::SaveSchedule(new.clone()),
            Ask::EditSchedule {
                id: id.clone(),
                edit: ScheduleEdit {
                    profile: Some(None),
                    cadence: Some(Cadence::Hourly { minute: 5 }),
                    ..Default::default()
                },
            },
            Ask::SetScheduleEnabled {
                id: id.clone(),
                enabled: true,
            },
            Ask::RunSchedule { id: id.clone() },
            Ask::DeleteSchedule { id: id.clone() },
        ] {
            assert!(ask.mutates());
            round_trips(ask);
        }
        round_trips(TreeChange::Schedules {
            schedules: vec![Schedule {
                id,
                number: 2,
                name: new.name,
                prompt: new.prompt,
                dir: new.dir,
                profile: None,
                timezone: new.timezone,
                cadence: new.cadence,
                target: ScheduleTarget::Queue,
                enabled: true,
                grace_minutes: 720,
                next_ms: Some(1),
                last: Some(ScheduleRun {
                    due_ms: 0,
                    at_ms: 1,
                    outcome: RunOutcome::Failed,
                    issue: None,
                    note: Some("The directory is gone".into()),
                }),
                held_ms: Some(2),
            }],
            reports: Vec::new(),
        });
    }

    #[test]
    fn an_ended_session_reads_back_as_sent_and_with_only_what_must_be_there() {
        use crate::{Answer, Ask};
        use tsumugi_model::ended::{End, EndedIssue, EndedSession, Resumable, WorkReport};
        let ask = Ask::ReadEndedSession {
            code: "f9vu".parse().unwrap(),
        };
        assert!(!ask.mutates());
        round_trips(ask);
        let full = EndedSession {
            code: "f9vu".parse().unwrap(),
            name: "Fix".into(),
            agent: tsumugi_model::Agent::Claude,
            profile: "Claude Code".into(),
            model: Some("opus".into()),
            effort: Some("high".into()),
            cwd: "/r".into(),
            started_ms: 1,
            ended_ms: Some(2),
            end: End::Completed,
            report: Some(WorkReport {
                succeeded: true,
                summary: "Done".into(),
                files: vec!["a.rs".into()],
                at_ms: 2,
            }),
            timeline: vec![tsumugi_model::timeline::Entry {
                order: None,
                at_ms: 1,
                ops: Vec::new(),
            }],
            exit_tail: Some("boom".into()),
            preview: Some(tsumugi_model::Preview::default()),
            issue: Some(EndedIssue {
                id: "i".into(),
                number: 3,
                title: "Links".into(),
            }),
            resume: Resumable::Ready {
                past: Box::default(),
            },
        };
        round_trips(Answer::EndedSession(Box::new(full)));
        let least = serde_json::json!({"code": "f9vu", "name": "Fix", "agent": "claude",
            "profile": "Claude Code", "cwd": "/r", "started_ms": 1, "end": "ended",
            "resume": {"state": "refused", "why": "Gone"}});
        let read: EndedSession = serde_json::from_value(least.clone()).unwrap();
        assert_eq!(serde_json::to_value(read).unwrap(), least);
        round_trips(DetailsChange::EndedCodes {
            session: "a".into(),
            codes: ["f9vu".parse().unwrap()].into(),
        });
    }

    #[test]
    fn a_summary_of_an_ended_session_is_asked_for_as_sent_and_mutates_nothing() {
        use crate::Ask;
        let ask = Ask::SummarizeEndedSession {
            code: "f9vu".parse().unwrap(),
        };
        assert!(!ask.mutates());
        assert_eq!(
            serde_json::to_value(&ask).unwrap(),
            serde_json::json!({"type": "summarize_ended_session", "code": "f9vu"})
        );
        round_trips(ask);
    }

    #[test]
    fn previous_reply_is_optional_and_leaves_live_speech_empty_for_an_older_widget() {
        #[derive(serde::Deserialize)]
        struct Older {
            reply: Option<String>,
        }
        let mut read: crate::BotLatestReply =
            serde_json::from_str(r#"{"chat":null,"reply":null}"#).unwrap();
        assert_eq!(read.previous, None);
        read.previous = Some(tsumugi_model::catch_up::PreviousReply {
            bot: "Reviewer".into(),
            at_ms: 42,
            text: "Done".into(),
            tidy: true,
            code: "k7f3".parse().unwrap(),
        });
        let older: Older = serde_json::from_value(serde_json::to_value(&read).unwrap()).unwrap();
        assert_eq!(older.reply, None);
        round_trips(crate::Answer::BotLatestReply(Box::new(read)));
    }

    #[test]
    fn a_report_and_what_carries_it_round_trip_and_read_as_none_when_left_out() {
        use crate::{Answer, Ask};
        use tsumugi_model::{Report, ReportRead, catch_up};

        let report = Report {
            id: 4,
            title: "朝のブリーフィング".into(),
            at_ms: 9,
            project: Some("p".into()),
            bot: Some("Planner".into()),
            issue: Some("i".into()),
            session: Some("abcd".into()),
            sequence: 12,
            unread: true,
        };
        let ask = Ask::ReadReport { id: 4 };
        assert!(!ask.mutates());
        round_trips(ask);
        round_trips(Answer::Report(ReportRead {
            report: report.clone(),
            body: "# 今日\n".into(),
        }));
        round_trips(TreeChange::Schedules {
            schedules: Vec::new(),
            reports: vec![report.clone()],
        });
        round_trips(catch_up::Group {
            previous_replies: Vec::new(),
            project: None,
            questions: Vec::new(),
            reports: vec![report],
            lessons: Vec::new(),
            events: Vec::new(),
        });
        let change: TreeChange =
            serde_json::from_str(r#"{"type":"schedules","schedules":[]}"#).unwrap();
        assert_eq!(
            change,
            TreeChange::Schedules {
                schedules: Vec::new(),
                reports: Vec::new(),
            }
        );
        let group: catch_up::Group =
            serde_json::from_str(r#"{"project":null,"questions":[],"events":[]}"#).unwrap();
        assert!(group.reports.is_empty());
        assert!(group.previous_replies.is_empty());
    }

    #[test]
    fn a_lesson_and_the_asks_that_settle_it_round_trip_and_a_group_without_lessons_has_none() {
        use crate::{Answer, Ask};
        use tsumugi_model::{Lesson, LessonDestination, LessonOrigin, catch_up};

        let lesson = Lesson {
            id: 3,
            title: "Run tests through xtask".into(),
            lesson: "Bare cargo test inherits TSUMUGI_* and reaches the live socket.".into(),
            destination: LessonDestination::BotMemory,
            origin: LessonOrigin::GateRecovery,
            at_ms: 9,
            project: Some("p".into()),
            issue: Some("i".into()),
            number: Some(318),
            task: Some("知見".into()),
            bot: Some("b".into()),
            bot_name: Some("Planner".into()),
        };
        let apply = Ask::ApplyLesson {
            id: 3,
            title: "Run tests through xtask".into(),
            lesson: "Use cargo xtask test.".into(),
            destination: LessonDestination::Obsidian,
        };
        let dismiss = Ask::DismissLesson { id: 3 };
        assert!(apply.mutates() && dismiss.mutates());
        round_trips(apply);
        round_trips(dismiss);
        round_trips(Answer::Kept {
            path: "/data/memos/x.memo.md".into(),
        });
        round_trips(catch_up::Group {
            previous_replies: Vec::new(),
            project: None,
            questions: Vec::new(),
            reports: Vec::new(),
            lessons: vec![lesson.clone()],
            events: Vec::new(),
        });
        let json = serde_json::to_value(&lesson).unwrap();
        assert_eq!(json["destination"], "bot_memory");
        assert_eq!(json["origin"], "gate_recovery");
        let bare: Lesson = serde_json::from_str(
            r#"{"id":1,"title":"t","lesson":"l","destination":"obsidian","origin":"task_report","at_ms":0}"#,
        )
        .unwrap();
        assert_eq!(bare.project, None);
        assert_eq!(bare.bot, None);
        let group: catch_up::Group =
            serde_json::from_str(r#"{"project":null,"questions":[],"events":[]}"#).unwrap();
        assert!(group.lessons.is_empty());
    }

    #[test]
    fn bot_drawing_is_read_only_until_an_explicit_action_at_version_99() {
        use crate::{Answer, Ask, BOT_DRAWING, SPOKEN, Version};
        assert_eq!(BOT_DRAWING, Version(99));
        assert!(SPOKEN.contains(&BOT_DRAWING));
        let read = Ask::ReadBotDrawing { id: "b".into() };
        assert!(!read.mutates());
        round_trips(read);
        for ask in [
            Ask::DrawBotPicture {
                id: "b".into(),
                profile: "c".into(),
                hint: "blue".into(),
                previous: None,
            },
            Ask::FinishBotDrawing {
                id: "b".into(),
                run: "r".into(),
                adopt: false,
            },
        ] {
            assert!(ask.mutates());
            round_trips(ask);
        }
        round_trips(Answer::BotDrawing {
            profiles: vec![("c".into(), "Codex".into())],
            run: Some("r".into()),
            png: Some("AA==".into()),
            error: None,
        });
    }

    #[test]
    fn bot_picture_reads_and_changes_round_trip() {
        use crate::{Answer, Ask, BOT_PICTURES, SPOKEN, Version};
        assert_eq!(BOT_PICTURES, Version(97));
        assert!(SPOKEN.contains(&BOT_PICTURES));
        let read = Ask::ReadBotPicture { hash: "abc".into() };
        assert!(!read.mutates());
        round_trips(read);
        for data in [Some("AA==".to_string()), None] {
            let set = Ask::SetBotPicture {
                id: "b".into(),
                data: data.clone(),
            };
            assert!(set.mutates());
            round_trips(set);
            round_trips(Answer::Picture { url: data });
        }
        round_trips(Answer::Done);
    }

    #[test]
    fn bot_schedule_targets_round_trip_at_version_42() {
        use crate::{Ask, BOT_SCHEDULE, REVIEW_MOBILE};
        use tsumugi_model::{BotScheduleMode, Cadence, NewSchedule, ScheduleTarget};

        assert_eq!(crate::agree(SPOKEN, &[REVIEW_MOBILE]), Some(Version(41)));
        assert_eq!(
            crate::agree(SPOKEN, &[REVIEW_MOBILE, BOT_SCHEDULE]),
            Some(Version(42))
        );
        for mode in [BotScheduleMode::Chat, BotScheduleMode::Task] {
            round_trips(Ask::SaveSchedule(NewSchedule {
                id: tsumugi_model::SessionId::new().to_string(),
                name: "Check open issues".into(),
                prompt: "Summarize the issues".into(),
                target: ScheduleTarget::Bot {
                    bot: "reviewer".into(),
                    mode,
                },
                dir: Default::default(),
                profile: None,
                timezone: "UTC".into(),
                cadence: Cadence::Hourly { minute: 0 },
                grace_minutes: 720,
            }));
        }
    }

    #[test]
    fn local_issue_requests_and_progress_round_trip_without_losing_the_request() {
        use crate::Ask;
        use tsumugi_model::{LocalIssue, LocalIssueState, NewLocalIssue};
        let new = NewLocalIssue {
            project: None,
            id: tsumugi_model::SessionId::new().to_string(),
            dir: "/project with spaces/日本語".into(),
            title: "直してほしい".into(),
            body: "First line\nSecond line".into(),
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
        };
        let ask = Ask::QueueLocalIssue(new.clone());
        assert!(ask.mutates());
        round_trips(ask);
        round_trips(Ask::CreateLocalIssue(new.clone()));
        round_trips(Ask::EditLocalIssue {
            id: new.id.clone(),
            title: Some("New".into()),
            body: None,
        });
        round_trips(Ask::OrderLocalIssue {
            id: new.id.clone(),
            priority: Some(tsumugi_model::Priority::High),
            after: Some(vec!["2".into()]),
            expected_after: None,
        });
        round_trips(Ask::OrderLocalIssue {
            id: new.id.clone(),
            priority: None,
            after: Some(Vec::new()),
            expected_after: Some(vec!["a".into(), "b".into()]),
        });
        // An ask written before the field existed still reads, and one
        // without it is written as it was.
        let old: Ask = serde_json::from_str(
            r#"{"type":"order_local_issue","id":"x","priority":null,"after":["2"]}"#,
        )
        .unwrap();
        assert!(matches!(
            old,
            Ask::OrderLocalIssue {
                expected_after: None,
                ..
            }
        ));
        assert!(
            !encode(&Ask::OrderLocalIssue {
                id: "x".into(),
                priority: None,
                after: None,
                expected_after: None,
            })
            .contains("expected_after")
        );
        round_trips(Ask::StartLocalIssue { id: new.id.clone() });
        round_trips(Ask::StartLocalIssueAs {
            id: new.id.clone(),
            retry: true,
            launch: tsumugi_model::TryAs::parse("review:opus").unwrap(),
            worker: tsumugi_model::TryAs::default(),
            bot: None,
        });
        round_trips(Ask::TryLocalIssue {
            id: new.id.clone(),
            tries: vec![
                tsumugi_model::TryAs::parse("claude:opus").unwrap(),
                tsumugi_model::TryAs::default(),
            ],
        });
        round_trips(Ask::StartLeader {
            issues: vec![new.id.clone()],
            max_workers: Some(3),
        });
        round_trips(Ask::CancelLocalIssue { id: new.id.clone() });
        round_trips(Ask::RetryLocalIssue { id: new.id.clone() });
        round_trips(Ask::CloseLocalIssue { id: new.id.clone() });
        round_trips(Ask::DoneLocalIssue { id: new.id.clone() });
        round_trips(Ask::ReopenLocalIssue { id: new.id.clone() });
        round_trips(Ask::DeleteLocalIssue { id: new.id.clone() });
        round_trips(Ask::HideLocalIssue {
            id: new.id.clone(),
            hidden: true,
        });
        let command = tsumugi_model::NewSavedCommand {
            id: new.id.clone(),
            dir: "/project with spaces/日本語".into(),
            label: "Checks".into(),
            command: "cd 'a b'\njust ci".into(),
        };
        let ask = Ask::SaveCommand(command.clone());
        assert!(ask.mutates());
        round_trips(ask);
        let ask = Ask::DeleteSavedCommand { id: new.id.clone() };
        assert!(ask.mutates());
        round_trips(ask);
        let ask = Ask::SetCheckpoint {
            worktree: "/work trees/日本語".into(),
            comment: tsumugi_model::Set::To("waiting on CI".into()),
            status: tsumugi_model::Set::Clear,
        };
        assert!(ask.mutates());
        round_trips(ask);
        round_trips(Ask::SetCheckpoint {
            worktree: "/w".into(),
            comment: tsumugi_model::Set::Keep,
            status: tsumugi_model::Set::To(tsumugi_model::WorktreeStatus::InReview),
        });
        round_trips(TreeChange::Checkpoints {
            checkpoints: vec![tsumugi_model::Checkpoint {
                worktree: "/w".into(),
                comment: "waiting on CI".into(),
                status: Some(tsumugi_model::WorktreeStatus::InReview),
                noted: "read the diff".into(),
                updated_ms: 7,
            }],
        });
        round_trips(TreeChange::SavedCommands {
            commands: vec![tsumugi_model::SavedCommand {
                id: command.id,
                project: command.dir,
                label: command.label,
                command: command.command,
            }],
        });
        round_trips(Ask::KeepResource {
            dir: "/project with spaces/日本語".into(),
            target: "docs/設計.md".into(),
            label: Some("設計".into()),
            note: None,
        });
        round_trips(Ask::KeepMemo {
            dir: "/project".into(),
            title: "リリース手順".into(),
            note: Some("first\nsecond".into()),
        });
        round_trips(Ask::DescribeResource {
            id: "r".into(),
            label: None,
            note: Some("first line\nsecond".into()),
        });
        round_trips(Ask::DropResource { id: "r".into() });
        round_trips(Ask::CreateProject {
            id: "p".into(),
            name: "EC".into(),
            description: String::new(),
        });
        round_trips(Ask::AddProjectRepository {
            id: "p".into(),
            dir: "/src/api".into(),
            alias: Some("api".into()),
            environment: None,
        });
        round_trips(Ask::AddProjectRepository {
            id: "p".into(),
            dir: "/src/api".into(),
            alias: None,
            environment: Some("work-mac".into()),
        });
        round_trips(Ask::CreateBot {
            id: "b1".into(),
            project: "p1".into(),
            name: "Reviewer".into(),
            description: String::new(),
            role: Some("reviewer".into()),
            profile: Some("claude".into()),
            model: None,
            effort: Some("high".into()),
        });
        round_trips(Ask::EditBot {
            was: None,
            id: "b1".into(),
            name: "Reviewer".into(),
            description: String::new(),
            role: None,
            profile: None,
            model: None,
            effort: None,
        });
        round_trips(Ask::SetBotConnector {
            id: "b1".into(),
            connector: "slack".into(),
            on: true,
        });
        let grant = Ask::SetBotMcpServer {
            id: "b1".into(),
            server: "s1".into(),
            on: true,
        };
        assert!(grant.mutates());
        round_trips(grant);
        let reads = Ask::SetBotCrossProjectRead {
            id: "b1".into(),
            on: true,
        };
        assert!(reads.mutates());
        round_trips(reads);
        let trigger = Ask::SetTrigger {
            trigger: tsumugi_model::Trigger {
                enabled: true,
                mode: tsumugi_model::TriggerMode::DraftFix,
                ..tsumugi_model::Trigger::new(
                    "p1",
                    tsumugi_model::TriggerSource::GithubCheckFailed,
                    "b1",
                )
            },
        };
        assert!(trigger.mutates());
        round_trips(trigger);
        let chat = Ask::ReadBotChat { id: "b1".into() };
        assert!(!chat.mutates());
        round_trips(chat);
        round_trips(crate::Answer::BotHomeChat { exists: true });
        let ordinary = Ask::TidyBot {
            id: "b1".into(),
            end_chat: false,
        };
        let mut old = serde_json::to_value(&ordinary).unwrap();
        old.as_object_mut().unwrap().remove("end_chat");
        assert_eq!(serde_json::from_value::<Ask>(old).unwrap(), ordinary);
        round_trips(Ask::TidyBot {
            id: "b1".into(),
            end_chat: true,
        });
        round_trips(Ask::SetBotTidy {
            id: "b1".into(),
            on: false,
        });
        round_trips(Ask::SetBotNewChat {
            id: "b1".into(),
            on: false,
        });
        let connectors = Ask::ReadBotConnectors {
            project: "p1".into(),
            bot: "b1".into(),
        };
        assert!(!connectors.mutates());
        round_trips(connectors);
        round_trips(crate::Answer::BotConnectors {
            connectors: vec![
                crate::BotConnector {
                    id: "google".into(),
                    label: "Google Workspace".into(),
                    enabled: true,
                    client: true,
                    signed_in: false,
                    sign_in: "#!/bin/sh\nexit 0\n".into(),
                },
                crate::BotConnector {
                    id: "slack".into(),
                    label: "Slack".into(),
                    enabled: false,
                    client: false,
                    signed_in: false,
                    sign_in: String::new(),
                },
            ],
        });
        let state = Ask::ReadBotTidy { id: "b1".into() };
        assert!(!state.mutates());
        round_trips(state);
        for (switched_ms, left) in [(None, false), (Some(3), false), (None, true)] {
            round_trips(crate::Answer::BotTidy {
                tidy: crate::BotTidy {
                    nightly: true,
                    new_chat: false,
                    running: false,
                    last: Some(crate::BotTidyLast {
                        started_ms: 1,
                        ended_ms: 2,
                        changed: true,
                        soul_restored: false,
                        chat_switched_ms: switched_ms,
                        chat_ended: false,
                        chat_left: left,
                    }),
                    diff: "- a\n+ b\n".into(),
                },
            });
        }
        round_trips(Ask::OpenBotChat {
            id: "b1".into(),
            fresh: true,
            force: true,
        });
        round_trips(crate::Answer::BotChatReserved);
        round_trips(crate::Answer::BotChatWaits {
            what: "a permission".into(),
        });
        round_trips(Ask::ReadBotLatestReply {
            project: "p1".into(),
            bot: "b1".into(),
        });
        for ask in [
            Ask::StartBotSideChat {
                session: "a".into(),
                text: "idea".into(),
                images: vec!["a.png".into()],
            },
            Ask::StartBotSideChatFromQueued {
                session: "a".into(),
                item: 42,
            },
        ] {
            assert!(ask.mutates());
            round_trips(ask);
        }
        round_trips(crate::Answer::BotChat {
            session: "b".into(),
        });
        round_trips(Ask::PromptBot {
            project: "p1".into(),
            bot: "b1".into(),
            text: "go on".into(),
        });
        round_trips(crate::Answer::BotLatestReply(Box::new(
            crate::BotLatestReply {
                previous: None,
                chat: None,
                reply: Some("done".into()),
            },
        )));
        round_trips(Ask::EnterBotChat {
            project: "p1".into(),
            bot: "b1".into(),
        });
        round_trips(Ask::ArchiveProject {
            id: "p".into(),
            archived: true,
        });
        round_trips(Ask::SyncTask {
            id: "t".into(),
            on: true,
        });
        round_trips(Ask::KeepAttachment {
            mime: "image/png".into(),
            data: "iVBORw0KGgo=".into(),
        });
        round_trips(Ask::KeepAttachmentFile {
            path: "/shots/a.png".into(),
        });
        for persist in [false, true] {
            let ask = Ask::KeepFile {
                name: "notes.txt".into(),
                data: "aGk=".into(),
                persist,
            };
            assert!(ask.mutates());
            round_trips(ask);
        }
        round_trips(Ask::KeepScreenshot {
            dir: "/project".into(),
            data: "iVBORw0KGgo=".into(),
            label: Some("Screenshot".into()),
            note: Some("https://example.com/".into()),
        });
        round_trips(TreeChange::Resources {
            resources: vec![tsumugi_model::Resource {
                id: "r".into(),
                project: "/project with spaces/日本語".into(),
                target: "https://example.com/a?b=c".into(),
                label: Some("Guide".into()),
                note: None,
            }],
        });
        round_trips(TreeChange::Waits {
            waits: [("ffff".to_string(), 3)].into_iter().collect(),
            replies: None,
        });
        round_trips(TreeChange::Waits {
            waits: [("ffff".to_string(), 3)].into_iter().collect(),
            replies: Some(["ffff".to_string()].into_iter().collect()),
        });
        round_trips(TreeChange::Notices {
            notices: vec![tsumugi_model::Notice {
                id: 7,
                kind: tsumugi_model::NoticeKind::Failed,
                session: "ffff".into(),
                name: "日本語 name".into(),
                workspace: "api".into(),
                at_ms: 1_700_000_000_000,
                reason: "line\nbreak".into(),
            }],
        });
        round_trips(TreeChange::LocalIssues {
            issues: vec![LocalIssue {
                times: Default::default(),
                hidden: false,
                number: 0,
                members: Vec::new(),
                project: None,
                id: new.id,
                dir: new.dir,
                title: new.title,
                body: new.body,
                state: LocalIssueState::Waiting,
                record: Some(tsumugi_model::SessionId::new()),
                session: Some("ffff".into()),
                error: None,
                schedule: None,
                attempts: Vec::new(),
                priority: Default::default(),
                after: Vec::new(),
                bot: None,
                requester: None,
            }],
        });
    }

    #[test]
    fn checked_bot_edits_keep_the_baseline_optional_on_the_wire() {
        use crate::Ask;
        let old = serde_json::json!({
            "type": "edit_bot", "id": "bot", "name": "New", "description": ""
        });
        let plain: Ask = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(serde_json::to_value(plain).unwrap(), old);
        let checked = Ask::EditBot {
            id: "bot".into(),
            name: "New".into(),
            description: String::new(),
            role: None,
            profile: None,
            model: None,
            effort: None,
            was: Some(crate::BotBasics {
                name: "Before".into(),
                description: "Kept".into(),
                role: Some("reviewer".into()),
                profile: Some("old-profile".into()),
                model: Some("old-model".into()),
                effort: None,
            }),
        };
        round_trips(checked);
    }

    #[test]
    fn a_rewind_names_the_session_and_worktree_and_is_a_mutation() {
        let ask = crate::Ask::RewindTurn {
            session: "s".into(),
            worktree: "/work".into(),
            number: 2,
        };
        assert!(ask.mutates());
        round_trips(Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        });
    }

    #[test]
    fn the_largest_file_kept_fits_a_change_in_base64() {
        let base64 = (MAX_KEPT_FILE_BYTES as usize).div_ceil(3) * 4;
        assert!(base64 < 1024 * 1024);
        assert!(KEEP_FILE > TURN_SNAPSHOTS && SPOKEN.contains(&KEEP_FILE));
    }

    #[test]
    fn every_request_round_trips() {
        round_trips(Request::Hello {
            versions: vec![Version(1), Version(2)],
        });
        round_trips(Request::Snapshot);
        round_trips(Request::Watch(Box::default()));
        round_trips(Request::ReadAgain);
        round_trips(Request::Watch(Box::new(Sight {
            carries: true,
            tails: [("a".to_string(), 200)].into(),
            ports: true,
            all_ports: true,
            session: Some("s".into()),
            conversations: BTreeSet::from(["s".into(), "other".into()]),
            questions: BTreeSet::from(["console".into()]),
            details: true,
            overview: true,
            turn_snapshots: true,
            host_processes: true,
            subagents: true,
            suggestions: BTreeSet::from(["s".into()]),
            task_usage: Some("task-a".into()),
            linked_pulls: Default::default(),
            repositories: vec![RepositorySight {
                worktree: "/w".into(),
                spot: Spot::Files(Rev::Commit("abc".into())),
            }],
            usage: Some(crate::Account {
                agent: tsumugi_model::Agent::Codex,
                home: Some("/w".into()),
            }),
            agents: true,
            system: Some(tsumugi_model::config::UsageSettings {
                gpu: false,
                ..Default::default()
            }),
            tree: TreeSight {
                every_worktree: true,
                marked: BTreeSet::from(["/w".into()]),
                listed: BTreeSet::from(["/w".into(), "/w/src".into()]),
                github: BTreeSet::from([("/w".into(), tsumugi_model::github::Listing::Issues)]),
            },
            past: Some(PastSight {
                dir: Some("/w".into()),
            }),
            pick: Some(PickSight {
                listed: BTreeSet::from(["/home".into()]),
                owners: BTreeSet::from(["aikawa9376".into()]),
                accounts: true,
                files: BTreeSet::from(["/w".into()]),
                branches: BTreeSet::from(["/w".into()]),
                conversations: Some("login".into()),
            }),
            place: Some(crate::HostPath::local("/w")),
            commands: Some(CommandsSight {
                agent: tsumugi_model::Agent::Codex,
                home: Some("/w".into()),
                dir: "/w".into(),
            }),
            terminals: BTreeSet::from([u128::MAX, 7]),
        })));
        round_trips(Request::Relist);
        round_trips(Request::Call {
            name: "作業".into(),
        });
        round_trips(Request::Typed {
            inputs: BTreeMap::from([(u128::MAX, 1_700_000_000_000)]),
        });
        round_trips(Request::TerminalOpened {
            terminal: shell(u128::MAX - 1, "/w"),
        });
        round_trips(Request::TerminalClosed { id: u128::MAX });
        round_trips(Request::Ask {
            asked: 9,
            ask: Box::new(crate::Ask::LoginStanding {
                profile: "claude-work".parse().unwrap(),
                after: Some(u128::MAX),
            }),
        });
        round_trips(Request::Ask {
            asked: 10,
            ask: Box::new(crate::Ask::OpenLogin {
                profile: "claude".parse().unwrap(),
                cols: 80,
                rows: 24,
            }),
        });
        round_trips(Request::Ask {
            asked: 11,
            ask: Box::new(crate::Ask::DeleteLogin {
                profile: "claude-work".parse().unwrap(),
            }),
        });
        round_trips(Request::Ask {
            asked: 12,
            ask: Box::new(crate::Ask::Clone {
                typed: "git@github.com:o/r.git".into(),
                cols: 80,
                rows: 24,
            }),
        });
        round_trips(Request::Ask {
            asked: 13,
            ask: Box::new(crate::Ask::Cloned {
                path: "github.com/o/r".into(),
                after: u128::MAX,
            }),
        });
        round_trips(Request::Ask {
            asked: 12,
            ask: Box::new(crate::Ask::PullWorktree {
                repository: "/w".into(),
                number: 7,
            }),
        });
        let change = tsumugi_model::repository::Change {
            status: "R ".into(),
            path: "新しい name.rs".into(),
            from: Some("old.rs".into()),
        };
        for op in [
            crate::GitOp::Stage {
                changes: vec![change.clone()],
            },
            crate::GitOp::Unstage {
                changes: vec![change.clone()],
            },
            crate::GitOp::Discard {
                changes: vec![change],
            },
            crate::GitOp::StageAll,
            crate::GitOp::Commit {
                message: "subject\n\n日本語 body".into(),
                amend: true,
            },
            crate::GitOp::Push { lease: true },
            crate::GitOp::Pull,
            crate::GitOp::Abort,
            crate::GitOp::Resume,
            crate::GitOp::ChooseBase {
                base: Some("origin/日本語".into()),
            },
            crate::GitOp::ChooseBase { base: None },
            crate::GitOp::CherryPick {
                commit: "a".repeat(40),
            },
            crate::GitOp::Revert {
                commit: "b".repeat(40),
            },
            crate::GitOp::CreateBranch {
                name: "feat/日本語".into(),
                commit: "c".repeat(40),
            },
            crate::GitOp::CreatePull {
                base: Some("main".into()),
                title: "core: 日本語".into(),
                body: "Why.\n\n- one".into(),
                draft: true,
            },
        ] {
            round_trips(Request::Ask {
                asked: 14,
                ask: Box::new(crate::Ask::Git {
                    worktree: "/w".into(),
                    op,
                }),
            });
        }
        round_trips(Request::Ask {
            asked: 14,
            ask: Box::new(crate::Ask::CreateWorktree {
                repository: "/w".into(),
                new: tsumugi_model::NewWorktree {
                    name: "fix login".into(),
                    start: tsumugi_model::StartPoint::Remote {
                        remote: "origin".into(),
                        branch: "main".into(),
                    },
                    branch: Some("feat/login".into()),
                    checkout: false,
                },
            }),
        });
        round_trips(Request::Ask {
            asked: 18,
            ask: Box::new(crate::Ask::SetupWorktree {
                repository: "/w".into(),
                worktree: "/w-wt/fix-login".into(),
                choice: tsumugi_model::SetupChoice::Run,
            }),
        });
        round_trips(Request::Ask {
            asked: 15,
            ask: Box::new(crate::Ask::DeleteWorktree {
                path: "/w-wt/fix-login".into(),
                force: true,
                branch: tsumugi_model::BranchFate::DeleteUnmerged,
            }),
        });
        round_trips(Request::Ask {
            asked: 16,
            ask: Box::new(crate::Ask::WorktreeStarts {
                repository: "/w".into(),
            }),
        });
        round_trips(Request::Ask {
            asked: 16,
            ask: Box::new(crate::Ask::SwitchBranch {
                worktree: "/w".into(),
                to: tsumugi_model::StartPoint::Remote {
                    remote: "origin".into(),
                    branch: "topic".into(),
                },
            }),
        });
        round_trips(Request::Ask {
            asked: 17,
            ask: Box::new(crate::Ask::WorktreeStanding {
                path: "/w-wt/fix-login".into(),
            }),
        });
        round_trips(Request::Ask {
            asked: 20,
            ask: Box::new(crate::Ask::Sleep {
                ids: vec!["7".into(), "9".into()],
            }),
        });
        round_trips(Event::Answer {
            asked: 20,
            answer: crate::Answer::Slept {
                count: 1,
                left: vec!["review".into()],
            },
        });
        round_trips(Request::Ask {
            asked: 19,
            ask: Box::new(crate::Ask::MergeStanding {
                path: "/w-wt/fix-login".into(),
            }),
        });
        for changes in [
            tsumugi_model::MainChanges::Refuse,
            tsumugi_model::MainChanges::Stash,
            tsumugi_model::MainChanges::Commit,
        ] {
            round_trips(Request::Ask {
                asked: 20,
                ask: Box::new(crate::Ask::MergeWorktree {
                    path: "/w-wt/fix-login".into(),
                    changes,
                    message: Some("treewide: merge 日本語".into()),
                    close_issue: true,
                }),
            });
        }
        round_trips(Request::Ask {
            asked: 21,
            ask: Box::new(crate::Ask::ResolveMerge {
                path: "/w-wt/fix-login".into(),
            }),
        });
        round_trips(Request::Ask {
            asked: 24,
            ask: Box::new(crate::Ask::CleanupEntries {
                repository: "/w".into(),
            }),
        });
        round_trips(Event::Answer {
            asked: 24,
            answer: crate::Answer::CleanupEntries {
                entries: vec![tsumugi_model::CleanupEntry {
                    path: "/w-wt/fix-login".into(),
                    standing: tsumugi_model::WorktreeStanding {
                        branch: Some("fix-login".into()),
                        changed: 1,
                        ..Default::default()
                    },
                    bytes: 4096,
                    merged: true,
                    last_commit: Some(1_700_000_000),
                    pull: Some(tsumugi_model::CleanupPull {
                        number: 4,
                        state: tsumugi_model::PullState::Merged,
                    }),
                }],
            },
        });
        round_trips(Request::Ask {
            asked: 13,
            ask: Box::new(crate::Ask::GitHubThread {
                repository: "/w".into(),
                listing: tsumugi_model::github::Listing::Issues,
                number: 3,
            }),
        });
        round_trips(Request::Ask {
            asked: 14,
            ask: Box::new(crate::Ask::GenerateText {
                worktree: "/w-wt/日本語".into(),
                action: tsumugi_model::AiAction::PullRequest,
                profile: Some("codex".parse().unwrap()),
                args: vec!["--model".into(), "x y".into()],
                template: "{basePrompt}\n日本語".into(),
            }),
        });
        round_trips(Request::Ask {
            asked: 15,
            ask: Box::new(crate::Ask::GitHubFixContext {
                repository: "/w".into(),
                number: 3,
                checks: true,
            }),
        });
        round_trips(Event::Answer {
            asked: 15,
            answer: crate::Answer::FixContext {
                context: tsumugi_model::github::FixContext {
                    head: "abc".into(),
                    checks: vec![
                        tsumugi_model::github::FixCheck {
                            check: tsumugi_model::github::Check {
                                name: "テスト".into(),
                                ..Default::default()
                            },
                            log: tsumugi_model::github::Log::Excerpt {
                                text: "error".into(),
                                cut: true,
                            },
                        },
                        tsumugi_model::github::FixCheck {
                            check: Default::default(),
                            log: tsumugi_model::github::Log::Unread { why: "no".into() },
                        },
                    ],
                },
            },
        });
        round_trips(Request::Ask {
            asked: 16,
            ask: Box::new(crate::Ask::GitHubCheckLog {
                repository: "/w".into(),
                job: 42,
            }),
        });
        round_trips(Event::Answer {
            asked: 16,
            answer: crate::Answer::CheckLog {
                log: tsumugi_model::github::CheckLog {
                    log: tsumugi_model::github::Log::Excerpt {
                        text: "error: 日本語".into(),
                        cut: true,
                    },
                    first_error: Some(0),
                },
            },
        });
        for write in [
            tsumugi_model::github::Write::Rerun { run: 9 },
            tsumugi_model::github::Write::Comment {
                body: "日本語 -x".into(),
            },
            tsumugi_model::github::Write::Reply {
                thread: "PRRT_1".into(),
                body: "Done.".into(),
            },
            tsumugi_model::github::Write::Resolve {
                thread: "PRRT_1".into(),
                resolved: true,
            },
            tsumugi_model::github::Write::React {
                subject: "IC_1".into(),
                content: "+1".into(),
                add: false,
            },
            tsumugi_model::github::Write::Review {
                verdict: tsumugi_model::github::Verdict::RequestChanges,
                body: "Fix.".into(),
            },
            tsumugi_model::github::Write::Viewed {
                pull: "PR_1".into(),
                path: "a.rs".into(),
                viewed: true,
            },
            tsumugi_model::github::Write::Merge {
                method: tsumugi_model::github::Method::Squash,
                head: "abc".into(),
            },
            tsumugi_model::github::Write::Auto {
                method: tsumugi_model::github::Method::Rebase,
                enabled: true,
            },
            tsumugi_model::github::Write::Close { closed: true },
            tsumugi_model::github::Write::Draft { draft: false },
            tsumugi_model::github::Write::Reviewers {
                add: vec!["alice".into(), "org/team".into()],
            },
        ] {
            round_trips(Request::Ask {
                asked: 14,
                ask: Box::new(crate::Ask::GitHubWrite {
                    repository: "/w".into(),
                    listing: tsumugi_model::github::Listing::Pulls,
                    number: 3,
                    write,
                }),
            });
        }
        round_trips(Request::History {
            asked: 3,
            agent: tsumugi_model::Agent::Claude,
            home: Some("/w".into()),
            project: "/w".into(),
        });
        round_trips(Request::CommandsWanted);
        round_trips(Request::Redrawn {
            session: "0a".into(),
            agent: tsumugi_model::Agent::Codex,
        });
        let session = Box::new(session("0a").name("fix").build());
        round_trips(Request::Stop {
            session: session.clone(),
        });
        round_trips(Request::Kill {
            session,
            process: tsumugi_model::Process {
                pid: 7,
                ..Default::default()
            },
        });
        round_trips(Request::Rename {
            id: "0a".into(),
            name: "fixer".into(),
            was: "fix".into(),
            agent: tsumugi_model::Agent::Claude,
        });
        round_trips(Request::HandBackName { id: "0a".into() });
        round_trips(Request::Compose {
            asked: 4,
            agent: tsumugi_model::Agent::Codex,
            text: "look".into(),
            images: vec!["/p/shot.png".into()],
        });
    }

    #[test]
    fn every_event_round_trips() {
        round_trips(Event::Welcome {
            version: Version(1),
        });
        round_trips(Event::Refused {
            versions: vec![Version(3)],
        });
        round_trips(Event::Told(Told::Notice {
            text: "ended fix".into(),
        }));
        round_trips(Event::Answer {
            asked: 12,
            answer: crate::Answer::PullCreated {
                number: 7,
                url: "https://github.com/o/r/pull/7".into(),
            },
        });
        round_trips(Event::Answer {
            asked: 13,
            answer: crate::Answer::Thread {
                thread: Box::new(tsumugi_model::github::Thread {
                    state: "open".into(),
                    body: tsumugi_model::github::Post {
                        author: "me".into(),
                        body: "修正 ![a](https://x/a.png)".into(),
                        ..Default::default()
                    },
                    said: vec![tsumugi_model::github::Post {
                        did: tsumugi_model::github::Did::ChangesRequested,
                        ..Default::default()
                    }],
                    images: vec![tsumugi_model::github::Image {
                        address: "https://x/a.png".into(),
                        mime: "image/png".into(),
                        data: "iVBORw0K".into(),
                    }],
                    files: vec![tsumugi_model::github::FileChange {
                        path: "a.rs".into(),
                        patch: Some("@@ -1 +1 @@\n-a\n+b".into()),
                        ..Default::default()
                    }],
                    checks: vec![tsumugi_model::github::Check {
                        name: "lint".into(),
                        outcome: tsumugi_model::github::Outcome::Failed,
                        ..Default::default()
                    }],
                    ..Default::default()
                }),
            },
        });
        round_trips(Event::Told(Told::Failure {
            text: "cannot end fix".into(),
        }));
        round_trips(Event::Type {
            session: "0a".into(),
            typing: vec![Typing::Paste {
                text: "/rename fixer".into(),
            }],
        });
        round_trips(Event::from(snapshot().seq(7)));
        round_trips(Event::Snapshot(Box::new(WorkSnapshot {
            seq: Seq(7),
            profile_models: Vec::new(),
            pull_request_inbox: Vec::new(),
            agents: AgentsWork {
                agents: vec![AgentFacts {
                    agent: tsumugi_model::Agent::Codex,
                    program: "codex".into(),
                    usage_url: Some("https://chatgpt.com/settings/usage".into()),
                    usage_limits: true,
                }],
            },
            details: DetailsWork {
                sessions: BTreeMap::from([(
                    "s".to_string(),
                    SessionRead {
                        links: Some(Links::default()),
                        thumbs: BTreeMap::from([("/w/a.png".to_string(), Some("data:".into()))]),
                        ..Default::default()
                    },
                )]),
                usage: BTreeMap::from([(
                    crate::Account {
                        agent: tsumugi_model::Agent::Claude,
                        home: Some("/w".into()),
                    },
                    Vec::new(),
                )]),
                unavailable: [crate::Account {
                    agent: tsumugi_model::Agent::Codex,
                    home: None,
                }]
                .into(),
                system: Some(SystemUsage::default()),
                ..Default::default()
            },
            tree: Default::default(),
            past: PastWork {
                listed: Some((
                    PastSight::default(),
                    vec![Past {
                        agent: tsumugi_model::Agent::Codex,
                        id: "019f7a4b".into(),
                        cwd: "/w".into(),
                        title: "review".into(),
                        at_ms: 1,
                        ..Default::default()
                    }],
                )),
            },
            pick: PickWork {
                offers: Some(Offers::default()),
                owned: [("aikawa9376".into(), vec!["tsumugi".into()])].into(),
                accounts: Some(vec!["aikawa9376".into()]),
                files: [("/w".into(), vec!["src/main.rs".into()])].into(),
                branches: [(
                    "/w".into(),
                    vec![tsumugi_model::StartChoice {
                        point: tsumugi_model::StartPoint::Local {
                            branch: "main".into(),
                        },
                        subject: "first".into(),
                        checked_out: Some("/w".into()),
                    }],
                )]
                .into(),
                conversations: [(
                    "login".into(),
                    vec![tsumugi_model::Found {
                        past: tsumugi_model::Past {
                            id: "c1".into(),
                            cwd: "/w".into(),
                            ..Default::default()
                        },
                        turn: tsumugi_model::Turn {
                            speaker: tsumugi_model::Speaker::Agent,
                            text: "the login is fixed".into(),
                        },
                        turns: 2,
                    }],
                )]
                .into(),
            },
            place: PlaceWork {
                read: Some(PlaceRead::default()),
            },
            prompt: PromptWork {
                history: Some(HistoryRead::default()),
                commands: Some(CommandsRead {
                    agent: tsumugi_model::Agent::Claude,
                    home: None,
                    dir: "/w".into(),
                    commands: vec![tsumugi_model::Command {
                        name: "compact".into(),
                        description: "Clear history but keep a summary".into(),
                        argument_hint: String::new(),
                    }],
                }),
                composed: Some(Composed::default()),
            },
            config: ConfigWork {
                settings: Some(ConfigFile::default()),
                keys: None,
                configured: Some(Configured {
                    scratch: "/s".into(),
                    theme: ThemeRead {
                        name: "Mine".into(),
                        colours: Colours::Theme {
                            text: "background = #010203\n".into(),
                        },
                    },
                    themes: vec![ThemeListed {
                        name: "Mine".into(),
                        kind: ThemeKind::Light,
                    }],
                    system: ThemeKind::Light,
                    themes_dir: "/c/themes".into(),
                    login_shell: "/bin/zsh".into(),
                    home: "/home/me".into(),
                }),
            },
            console: ConsoleWork {
                dialog: Some(Dialog {
                    session: "0a".into(),
                    open: false,
                }),
            },
        })));
        round_trips(Event::from(patch(8)));
        let details = |change| Change::Details(change);
        round_trips(Event::from(
            patch(9).changes([
                details(DetailsChange::Conversation {
                    session: "s".into(),
                    conversation: ConversationRead::default(),
                }),
                details(DetailsChange::Timeline {
                    session: "s".into(),
                    entries: vec![tsumugi_model::timeline::Entry {
                        order: None,
                        at_ms: 1,
                        ops: vec![tsumugi_model::timeline::Op::Update {
                            id: "step".into(),
                            status: None,
                            progress: Some(25.0),
                            title: None,
                            weight: None,
                            description: None,
                            note: None,
                        }],
                    }],
                }),
                details(DetailsChange::Permission {
                    session: "s".into(),
                    request: Some(crate::PermissionRequest {
                        id: 4,
                        tool: "Bash".into(),
                        target: "rm -rf /tmp/x".into(),
                        text: "日本語".into(),
                        offers_session: true,
                        dangerous: true,
                    }),
                }),
                details(DetailsChange::TimelineRollup {
                    session: "s".into(),
                    rollup: Some(tsumugi_model::timeline::rollup::Rollup {
                        summary: tsumugi_model::timeline::rollup::Summary {
                            running: 1,
                            ..Default::default()
                        },
                        nodes: vec![tsumugi_model::timeline::rollup::Node {
                            kind: tsumugi_model::timeline::rollup::Kind::Session,
                            id: "n".into(),
                            title: "worker".into(),
                            standing: tsumugi_model::timeline::rollup::Standing::Running,
                            progress: Some(40),
                            session: Some("1a".into()),
                            record: None,
                            code: None,
                            started_ms: Some(1),
                            ended_ms: None,
                            entries: Vec::new(),
                            children: Vec::new(),
                            cut: 0,
                        }],
                        cut: 2,
                    }),
                }),
                details(DetailsChange::Repository {
                    worktree: "/w".into(),
                    read: RepositoryRead {
                        spot: Spot::Log,
                        listing: Err("not a repository".into()),
                        revision: None,
                    },
                }),
                details(DetailsChange::Repository {
                    worktree: "/w".into(),
                    read: RepositoryRead {
                        spot: Spot::Log,
                        listing: Ok(Listing::Log(Vec::new())),
                        revision: None,
                    },
                }),
                details(DetailsChange::UsageUnavailable {
                    account: crate::Account {
                        agent: tsumugi_model::Agent::Codex,
                        home: None,
                    },
                }),
                details(DetailsChange::Usage {
                    account: crate::Account {
                        agent: tsumugi_model::Agent::Claude,
                        home: Some("/w".into()),
                    },
                    limits: vec![Limit {
                        window: Window::WeekOf("Opus".into()),
                        percent: 12.5,
                        resets_ms: Some(1),
                        severity: Severity::Warning,
                    }],
                }),
                details(DetailsChange::SessionLeft {
                    session: "s".into(),
                }),
                Change::Tree(TreeChange::Listed {
                    listed: Box::new(
                        listed()
                            .session(session("s").cwd("/w"))
                            .terminal(shell(u128::MAX, "/w/src"))
                            .build(),
                    ),
                }),
                Change::Tree(TreeChange::Failing {
                    error: Some("no daemon".into()),
                }),
                Change::Tree(TreeChange::Marks {
                    worktree: "/w".into(),
                    marks: Marks::new(
                        Path::new("/w"),
                        &[tsumugi_model::repository::Change {
                            status: " M".into(),
                            path: "a.rs".into(),
                            from: None,
                        }],
                        &["target/".into()],
                    ),
                }),
                Change::Tree(TreeChange::Entries {
                    dir: "/w".into(),
                    entries: vec![Entry {
                        path: "/w/a.rs".into(),
                        dir: false,
                    }],
                }),
                Change::Tree(TreeChange::EntriesLeft { dir: "/w".into() }),
                Change::Tree(TreeChange::GitHub {
                    repository: "/w".into(),
                    github: Some(Box::new(tsumugi_model::github::Repository {
                        slug: "o/r".into(),
                        pulls: Some(Ok(vec![tsumugi_model::github::Item {
                            number: 1,
                            title: "Draft".into(),
                            url: "https://github.com/o/r/pull/1".into(),
                            author: "me".into(),
                            draft: true,
                            created_at: "2026-11-01T00:00:00Z".into(),
                            labels: vec![tsumugi_model::github::Label {
                                name: "bug".into(),
                                color: "d73a4a".into(),
                            }],
                            pull: Some(tsumugi_model::github::Pull {
                                head: "fix".into(),
                                base: "main".into(),
                                review: Some(tsumugi_model::github::Review::Approved),
                                checks: tsumugi_model::github::Checks {
                                    failed: 1,
                                    failing: vec!["lint".into()],
                                    ..Default::default()
                                },
                                ..Default::default()
                            }),
                            ..Default::default()
                        }])),
                        issues: Some(Err("gh is not logged in".into())),
                        open: Some(tsumugi_model::github::Counts {
                            pulls: 1,
                            issues: 40,
                        }),
                    })),
                }),
                Change::Tree(TreeChange::GitHub {
                    repository: "/v".into(),
                    github: None,
                }),
                Change::Config(ConfigChange::Settings {
                    file: ConfigFile {
                        path: "/c/settings.toml".into(),
                        text: FileText::Read {
                            text: "zoom = 1.25\n".into(),
                        },
                    },
                }),
                Change::Config(ConfigChange::Keys {
                    file: ConfigFile {
                        path: "/c/keys.toml".into(),
                        text: FileText::Unreadable {
                            error: "denied".into(),
                        },
                    },
                }),
                Change::Config(ConfigChange::Keys {
                    file: ConfigFile::default(),
                }),
                Change::Tree(TreeChange::MarksLeft {
                    worktree: "/w".into(),
                }),
                Change::Past(PastChange::Listed {
                    sight: PastSight {
                        dir: Some("/w".into()),
                    },
                    conversations: Vec::new(),
                }),
                Change::Past(PastChange::Left),
                Change::Pick(PickChange::Offers {
                    offers: Offers {
                        recent: vec!["/w".into()],
                        ghq: vec!["/g/r".into()],
                        clones: true,
                        listed: vec!["/l/a".into()],
                        roots: vec!["/g".into(), "/l".into()],
                    },
                }),
                Change::Pick(PickChange::Left),
                Change::Place(PlaceChange::Read {
                    read: PlaceRead {
                        worktree: crate::HostPath::local("/w"),
                        files: vec!["src/a.rs".into()],
                    },
                }),
                Change::Place(PlaceChange::Left),
                Change::Prompt(PromptChange::History {
                    read: HistoryRead {
                        asked: 1,
                        project: "/w".into(),
                        sent: vec!["fix".into()],
                    },
                }),
                Change::Prompt(PromptChange::Commands {
                    read: CommandsRead {
                        agent: tsumugi_model::Agent::Codex,
                        home: None,
                        dir: "/w".into(),
                        commands: Vec::new(),
                    },
                }),
                Change::Console(ConsoleChange::Dialog {
                    dialog: Dialog {
                        session: "0a".into(),
                        open: true,
                    },
                }),
                Change::Prompt(PromptChange::Composed {
                    composed: Composed {
                        asked: 4,
                        shell: true,
                        image_missing: false,
                        typing: vec![
                            Typing::Text { text: "!".into() },
                            Typing::Pause { ms: 40 },
                            Typing::Paste { text: "ls".into() },
                            Typing::Key {
                                name: "Enter".into(),
                            },
                        ],
                    },
                }),
            ]),
        ));
    }

    #[test]
    fn the_handshake_reads_the_same_in_every_version() {
        // A peer reads the handshake before it knows which version the other
        // speaks, so its shape must never change.
        let cases = [
            (
                encode(&Request::Hello {
                    versions: vec![Version(1)],
                }),
                "{\"type\":\"hello\",\"versions\":[1]}\n",
            ),
            (
                encode(&Event::Welcome {
                    version: Version(1),
                }),
                "{\"type\":\"welcome\",\"version\":1}\n",
            ),
            (
                encode(&Event::Refused {
                    versions: vec![Version(2)],
                }),
                "{\"type\":\"refused\",\"versions\":[2]}\n",
            ),
        ];
        for (line, want) in cases {
            assert_eq!(line, want);
        }
    }

    #[test]
    fn layout_and_its_non_mutating_reply_round_trip() {
        round_trips(Event::Layout {
            call: 1,
            terminal: tsumugi_model::TerminalResourceId::new(),
            action: crate::LayoutAction::Split {
                direction: crate::SplitDirection::Right,
                beside: Some(crate::LayoutPane::Session("agent".into())),
            },
        });
        let ask = crate::Ask::LayoutResult {
            call: 1,
            result: Err("gone".into()),
        };
        assert!(!ask.mutates());
        round_trips(ask);
    }

    #[test]
    fn a_browser_command_and_what_came_of_it_round_trip_and_answering_is_no_change() {
        use crate::{Ask, BrowserCall, BrowserCommand, BrowserResult};
        for command in [
            BrowserCommand::Goto {
                url: "http://localhost:3000/日本語?a=b".into(),
            },
            BrowserCommand::Snapshot {
                interactive: true,
                delta: false,
                selector: Some("main > form".into()),
                depth: Some(3),
            },
            BrowserCommand::Click {
                element: "@e3".into(),
            },
            BrowserCommand::Fill {
                element: "@e1".into(),
                value: "line\nbreak".into(),
            },
            BrowserCommand::Screenshot,
            BrowserCommand::TabList,
            BrowserCommand::TabCreate { url: None },
            BrowserCommand::TabSwitch { index: 2 },
            BrowserCommand::Wait {
                selector: Some("#done".into()),
                state: Some(crate::ElementState::Visible),
                text: Some("Welcome".into()),
                url: Some("**/dashboard".into()),
                load: Some(crate::LoadState::NetworkIdle),
                timeout: Some(1500),
            },
            BrowserCommand::Console { limit: Some(50) },
            BrowserCommand::Network { limit: None },
            BrowserCommand::CaptureStart,
            BrowserCommand::CaptureStop,
            BrowserCommand::SetDevice {
                name: "Mobile M".into(),
            },
            BrowserCommand::FullScreenshot {
                format: Some(crate::ImageFormat::Jpeg),
            },
            BrowserCommand::Pdf,
        ] {
            round_trips(Event::Browser(BrowserCall {
                call: 9,
                dir: "/work/日本語".into(),
                command,
            }));
        }
        for result in [
            BrowserResult::Done {
                value: serde_json::json!({"tabs": [{"index": 0, "url": "https://example.com/"}]}),
            },
            BrowserResult::Image {
                data: "iVBORw0KGgo=".into(),
                mime: "image/jpeg".into(),
            },
            BrowserResult::Pdf {
                data: "JVBERi0=".into(),
            },
            BrowserResult::Failed {
                text: "stale ref".into(),
            },
        ] {
            let ask = Ask::BrowserResult { call: 9, result };
            // A remote window may answer without a stamp: answering twice
            // changes nothing.
            assert!(!ask.mutates());
            round_trips(Request::Ask {
                asked: 4,
                ask: Box::new(ask),
            });
        }
    }

    #[test]
    fn a_prompt_naming_the_wait_it_answers_round_trips_and_one_naming_none_reads_as_before() {
        let ask = |wait| crate::Ask::SubmitPrompt {
            session: "a".into(),
            agent: tsumugi_model::Agent::Claude,
            text: "go on".into(),
            images: Vec::new(),
            wait,
        };
        round_trips(Request::Ask {
            asked: 1,
            ask: Box::new(ask(Some(7))),
        });
        assert!(!encode(&ask(None)).contains("wait"));
        assert!(ask(Some(7)).mutates());
    }

    #[test]
    fn the_profiles_with_usage_limits_are_asked_and_answered() {
        use tsumugi_model::profile::LoginStanding;

        let ask = crate::Ask::UsageProfiles;
        assert!(!ask.mutates());
        round_trips(Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        });
        let profile = crate::UsageProfile {
            usage_limits: tsumugi_model::usage::ShownLimits {
                models: false,
                ..Default::default()
            },
            id: "claude-work".parse().unwrap(),
            name: "Claude Work".into(),
            default: true,
            account: crate::Account {
                agent: tsumugi_model::Agent::Claude,
                home: Some("/p/w".into()),
            },
            poll_usage: true,
            standing: LoginStanding::LoggedOut,
        };
        let mut old = serde_json::to_value(&profile).unwrap();
        old.as_object_mut().unwrap().remove("usage_limits");
        let old: crate::UsageProfile = serde_json::from_value(old).unwrap();
        assert!(old.usage_limits.is_all());
        round_trips(Event::Answer {
            asked: 1,
            answer: crate::Answer::UsageProfiles {
                profiles: vec![profile],
            },
        });
    }

    #[test]
    fn an_answer_to_a_question_names_its_wait_and_round_trips() {
        for answer in [
            crate::QuestionAnswer::Option { number: 2 },
            crate::QuestionAnswer::Own {
                number: 4,
                text: "日本語".into(),
            },
        ] {
            let ask = crate::Ask::AnswerQuestion {
                session: "a".into(),
                agent: tsumugi_model::Agent::Claude,
                wait: 7,
                answer,
            };
            assert!(ask.mutates());
            round_trips(Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            });
        }
    }

    #[test]
    fn an_answer_to_a_permission_dialog_names_its_session_wait_and_request_and_round_trips() {
        for answer in [
            crate::PermissionAnswer::Allow,
            crate::PermissionAnswer::AllowSession,
            crate::PermissionAnswer::Deny,
        ] {
            let ask = crate::Ask::AnswerPermission {
                session: "a".into(),
                agent: tsumugi_model::Agent::Claude,
                wait: 7,
                request: 3,
                answer,
            };
            assert!(ask.mutates());
            round_trips(Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            });
        }
    }

    #[test]
    fn taking_a_queued_message_round_trips() {
        let ask = crate::Ask::TakeQueued {
            session: "a".into(),
            item: 42,
        };
        assert!(ask.mutates());
        round_trips(ask);
        let hold = crate::Ask::HoldQueued {
            session: "a".into(),
            item: 42,
        };
        assert!(!hold.mutates());
        round_trips(hold);
        round_trips(crate::Answer::QueuedTaken {
            text: "draft".into(),
            images: vec!["a.png".into()],
        });
    }

    #[test]
    fn sending_the_queue_now_names_its_session_and_round_trips() {
        let ask = crate::Ask::SendQueuedNow {
            session: "a".into(),
            agent: tsumugi_model::Agent::Claude,
        };
        assert!(ask.mutates());
        round_trips(Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        });
    }

    #[test]
    fn an_answer_to_several_questions_names_its_wait_and_round_trips() {
        let ask = crate::Ask::AnswerQuestions {
            session: "a".into(),
            agent: tsumugi_model::Agent::Claude,
            wait: 7,
            replies: vec![
                crate::QuestionReply {
                    multiple: true,
                    options: 3,
                    picked: vec![1, 3],
                    own: Some("日本語".into()),
                },
                crate::QuestionReply {
                    multiple: false,
                    options: 2,
                    picked: vec![2],
                    own: None,
                },
            ],
        };
        assert!(ask.mutates());
        round_trips(Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        });
    }

    #[test]
    fn a_line_that_is_not_a_message_is_an_error() {
        assert!(decode::<Request>("{\"type\":\"no_such\"}").is_err());
        assert!(decode::<Event>("not json").is_err());
    }
}

#[cfg(test)]
#[test]
fn login_secrets_cross_the_wire_with_redacted_debug_output_and_stay_outside_mutations() {
    use crate::{Answer, Ask, PhoneLoginAsk, PhoneLoginProgress, Request};
    let ask = Request::Ask {
        asked: 1,
        ask: Box::new(Ask::PhoneLogin(PhoneLoginAsk::Submit {
            attempt: "attempt-key".into(),
            code: "pasted-code".into(),
        })),
    };
    let debug = format!("{ask:?}");
    assert!(!debug.contains("attempt-key"));
    assert!(!debug.contains("pasted-code"));
    assert!(!ask.mutates());
    assert_eq!(decode::<Request>(encode(&ask)).unwrap(), ask);
    let answer = Answer::PhoneLogin(PhoneLoginProgress::DeviceCode {
        url: "https://example.com/secret-url".into(),
        code: "secret-code".into(),
    });
    let debug = format!("{answer:?}");
    assert!(!debug.contains("secret-url"));
    assert!(!debug.contains("secret-code"));
    assert_eq!(decode::<Answer>(encode(&answer)).unwrap(), answer);
}

#[cfg(test)]
#[test]
fn task_overlap_readiness_is_optional_and_round_trips_both_sides() {
    use crate::{
        Answer, Event, ReadinessRead, TaskOverlap, TaskOverlapLevel, TaskOverlapReason,
        TaskOverlapSide,
    };
    use tsumugi_model::repository::{Change, Rev};
    let old: ReadinessRead =
        decode(r#"{"gate":null,"local_review":null,"unmerged_worktrees":[]}"#).unwrap();
    assert!(old.task_overlaps.is_empty());
    assert!(!encode(&old).contains("task_overlaps"));
    let side = |number, worktree: &str, status: &str| TaskOverlapSide {
        number,
        worktree: worktree.into(),
        rev: Rev::Base("start".into()),
        change: Change {
            path: "[x]".into(),
            status: status.into(),
            from: None,
        },
    };
    let event = Event::Answer {
        asked: 1,
        answer: Answer::Readiness(ReadinessRead {
            task_overlaps: vec![TaskOverlap {
                path: "[x]".into(),
                level: TaskOverlapLevel::File,
                reason: TaskOverlapReason::Path,
                sides: [side(7, "/a/tree", "D"), side(8, "/b/tree", "??")],
            }],
            ..old
        }),
    };
    assert_eq!(
        encode(&decode::<Event>(encode(&event)).unwrap()),
        encode(&event)
    );
}

#[cfg(test)]
#[test]
fn connector_sign_in_asks_cross_the_wire_and_never_show_the_client_secret() {
    use crate::{Answer, Ask, Request, Secret};
    let (project, bot, connector) = (
        String::from("p1"),
        String::from("b1"),
        String::from("slack"),
    );
    let set = Ask::SetBotConnectorClient {
        project: project.clone(),
        bot: bot.clone(),
        connector: connector.clone(),
        client_id: "the-client-id".into(),
        client_secret: Secret::new("the-client-secret"),
    };
    let asks = [
        set.clone(),
        Ask::StartBotConnectorLogin {
            project: project.clone(),
            bot: bot.clone(),
            connector: connector.clone(),
        },
        Ask::FinishBotConnectorLogin {
            project: project.clone(),
            bot: bot.clone(),
            connector: connector.clone(),
            redirected: "http://localhost:47293/callback?code=c&state=s".into(),
        },
        Ask::SignOutBotConnector {
            project,
            bot,
            connector,
        },
    ];
    for ask in asks {
        // Neither the journal of a window nor the work host's replay of a
        // change may keep a secret, and none of these is worth replaying.
        assert!(!ask.mutates(), "{ask:?}");
        assert_eq!(decode::<Ask>(encode(&ask)).unwrap(), ask);
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        };
        assert_eq!(decode::<Request>(encode(&request)).unwrap(), request);
    }
    let wire = encode(&set);
    assert!(
        wire.contains("\"client_secret\":\"the-client-secret\""),
        "{wire}"
    );
    for shown in [
        format!("{set:?}"),
        format!(
            "{:#?}",
            Request::Ask {
                asked: 1,
                ask: Box::new(set),
            }
        ),
    ] {
        assert!(!shown.contains("the-client-secret"), "{shown}");
        assert!(shown.contains("the-client-id"), "{shown}");
    }
    let answer = Answer::BotConnectorLogin {
        authorize_url: "https://slack.com/oauth/v2_user/authorize?state=s".into(),
        redirect_uri: "http://localhost:47293/callback".into(),
    };
    assert_eq!(decode::<Answer>(encode(&answer)).unwrap(), answer);
}

#[cfg(test)]
#[test]
fn skills_asks_and_answers_cross_the_wire_and_only_changes_are_mutations() {
    use crate::{Answer, Ask, Request};
    use tsumugi_model::skills::*;

    let token = ProposalToken {
        update: Some(Box::new(SkillUpdate {
            previous: "1".repeat(40),
            local_digest: "a".repeat(64),
            edited: true,
            changes: vec!["Changed SKILL.md".into()],
        })),
        source: "acme/skills".into(),
        commit: "0".repeat(40),
        path: "skills/alpha".into(),
        name: "alpha".into(),
        target: "common:/h/.agents/skills".into(),
        digest: "d".repeat(64),
    };
    let reads = [
        Ask::ListSkills,
        Ask::PreviewSkill {
            place: "p".into(),
            name: "n".into(),
        },
        Ask::SearchSkills {
            query: "react".into(),
        },
        Ask::CheckSkillUpdate {
            place: "t".into(),
            name: "alpha".into(),
        },
        Ask::ResolveExternalSkill {
            source: "acme/skills".into(),
            skill: Some("alpha".into()),
            reference: Some("main".into()),
            name: Some("alpha-2".into()),
            target: "t".into(),
        },
    ];
    let changes = [
        Ask::ChangeShippedSkills {
            skills: vec!["start-session".into()],
            places: vec!["p".into()],
            update: true,
            force: false,
        },
        Ask::InstallExternalSkill {
            token: token.clone(),
            confirmed: true,
        },
        Ask::DeleteSkill {
            place: "p".into(),
            name: "n".into(),
        },
    ];
    for (ask, mutates) in reads
        .into_iter()
        .map(|a| (a, false))
        .chain(changes.into_iter().map(|a| (a, true)))
    {
        assert_eq!(ask.mutates(), mutates, "{ask:?}");
        assert_eq!(decode::<Ask>(encode(&ask)).unwrap(), ask);
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        };
        assert_eq!(decode::<Request>(encode(&request)).unwrap(), request);
    }
    // A client that sends only what it has still reads on the host.
    assert_eq!(
        decode::<Ask>(r#"{"type":"change_shipped_skills"}"#).unwrap(),
        Ask::ChangeShippedSkills {
            skills: vec![],
            places: vec![],
            update: false,
            force: false
        }
    );
    assert_eq!(
        decode::<Ask>(r#"{"type":"resolve_external_skill","source":"a/b","target":"t"}"#).unwrap(),
        Ask::ResolveExternalSkill {
            source: "a/b".into(),
            skill: None,
            reference: None,
            name: None,
            target: "t".into()
        }
    );

    let proposal = SkillProposal {
        token,
        reference: None,
        description: "d".into(),
        folder: "/h/.agents/skills/alpha".into(),
        skill_md: "---\n---\n".into(),
        files: vec![ProposedFile {
            path: "SKILL.md".into(),
            bytes: 8,
            executable: false,
            generated: false,
        }],
        total_bytes: 8,
        conflicts: vec![],
        installable: true,
    };
    let answers = [
        Answer::Skills(SkillInventory::default()),
        Answer::SkillPreview(SkillPreview {
            text: "t".into(),
            truncated: false,
            bytes: 1,
        }),
        Answer::ShippedSkills {
            outcomes: vec![ShippedOutcome {
                skill: "s".into(),
                place: "p".into(),
                folder: "/f".into(),
                standing: Standing::Released,
                action: Action::Update,
                status: Status::Applied,
                reason: None,
                backup: None,
                error: None,
            }],
        },
        Answer::SkillSearch {
            results: vec![SkillSearchResult {
                name: "react".into(),
                source: "a/b".into(),
                installs: Some(1),
                fetchable: true,
            }],
        },
        // The answer is tagged by `type`, as is what it holds.
        Answer::ExternalSkill {
            skill: Box::new(ExternalSkill::Proposal {
                proposal: Box::new(proposal),
            }),
        },
        Answer::ExternalSkill {
            skill: Box::new(ExternalSkill::Choose {
                source: "a/b".into(),
                commit: "c".into(),
                candidates: vec![SkillCandidate {
                    path: "x".into(),
                    name: "x".into(),
                }],
            }),
        },
        Answer::SkillInstalled(SkillInstalled {
            backup: Some("/backup".into()),
            folder: "/f".into(),
            files: 2,
            bytes: 9,
        }),
        Answer::SkillDeleted(SkillDeleted {
            path: "/p".into(),
            link: true,
            backup: None,
        }),
    ];
    for answer in answers {
        assert_eq!(decode::<Answer>(encode(&answer)).unwrap(), answer);
    }
}

#[cfg(test)]
#[test]
fn slack_settings_round_trip_without_recording_or_showing_tokens() {
    use crate::*;
    assert_eq!(
        agree(SPOKEN, &[ORDERED_FALLBACKS, BOT_SLACK]),
        Some(Version(88))
    );
    let read = Ask::ReadBotSlack {
        project: "p".into(),
        bot: "b".into(),
    };
    for ask in std::iter::once(read).chain(
        [
            SlackChange::Connect {
                app_token: Secret::new("xapp-private"),
                bot_token: Secret::new("xoxb-private"),
            },
            SlackChange::Remove,
            SlackChange::Enabled(false),
            SlackChange::Allow("U".into()),
            SlackChange::Ignore("U".into()),
            SlackChange::Revoke("U".into()),
            SlackChange::AutoReply(true),
        ]
        .into_iter()
        .map(|change| Ask::ChangeBotSlack {
            project: "p".into(),
            bot: "b".into(),
            change,
        }),
    ) {
        assert!(!ask.mutates());
        let req = Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        };
        assert!(!format!("{req:#?}").contains("private"));
        assert_eq!(decode::<Request>(encode(&req)).unwrap(), req);
    }
    let answer = Answer::BotSlack {
        state: SlackState {
            status: SlackStatus::Failed("Offline".into()),
            ..Default::default()
        },
    };
    assert_eq!(decode::<Answer>(encode(&answer)).unwrap(), answer);
}

#[cfg(test)]
#[test]
fn host_processes_are_optional_on_both_sides() {
    use crate::{HostProcessUsage, ProcessCount, Sight, SystemUsage};
    let legacy = serde_json::to_value(Sight::default()).unwrap();
    assert!(legacy.get("host_processes").is_none());
    assert!(
        !serde_json::from_value::<Sight>(legacy)
            .unwrap()
            .host_processes
    );
    let legacy = serde_json::to_value(SystemUsage::default()).unwrap();
    assert!(legacy.get("host_processes").is_none());
    assert_eq!(
        serde_json::from_value::<SystemUsage>(legacy)
            .unwrap()
            .host_processes,
        None
    );
    let usage = SystemUsage {
        host_processes: Some(HostProcessUsage {
            idle_secs: Some(60),
            idle_warning: true,
            cpu_us: Some(123),
            counts: vec![ProcessCount {
                kind: "git".into(),
                recent: 20,
                total: 30,
            }],
        }),
        ..Default::default()
    };
    assert_eq!(
        serde_json::from_value::<SystemUsage>(serde_json::to_value(&usage).unwrap()).unwrap(),
        usage
    );
}
