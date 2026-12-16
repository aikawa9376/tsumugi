use super::*;
use crate::review::{ReviewItem, ReviewSection, ReviewSectionKind};
use tsumugi_model::repository::Rev;
use tsumugi_model::review::{Anchor, Comment, Side};

const SESSION: &str = "one";

fn scope() -> ReviewScope {
    ReviewScope {
        worktree: "/work".into(),
        rev: Rev::WorkingCopy,
    }
}

fn guide(sections: &[(&str, &[&str])]) -> ReviewGuide {
    ReviewGuide {
        summary: "One.".into(),
        stale_files: Vec::new(),
        sections: sections
            .iter()
            .map(|(title, paths)| ReviewSection {
                title: (*title).into(),
                kind: ReviewSectionKind::Core,
                explanation: "Why.".into(),
                items: paths
                    .iter()
                    .map(|path| ReviewItem {
                        path: (*path).into(),
                        hunks: None,
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn position(section: u32, title: &str, item: Option<u32>, path: Option<&str>) -> ReviewPosition {
    ReviewPosition {
        section,
        title: title.into(),
        item,
        path: path.map(Into::into),
    }
}

fn resume(revision: u64, state: ResumeState) -> ReviewResume {
    ReviewResume {
        revision,
        guide: Some("g1".into()),
        state,
    }
}

fn reading(resume: ReviewResume) -> Reached {
    Reached::Answer(Answer::ReviewResume {
        resume: Box::new(resume),
    })
}

fn moved(accepted: bool, resume: ReviewResume) -> Reached {
    Reached::Answer(Answer::ReviewPositionMoved {
        accepted,
        resume: Box::new(resume),
    })
}

fn at(section: u32) -> ReviewNavigation {
    ReviewNavigation {
        section,
        item: None,
        path: None,
    }
}

/// A hold that shows a two-section guide and has read `state` at revision 3.
fn hold(state: ResumeState) -> ReviewResumeHold {
    let mut hold = ReviewResumeHold::default();
    hold.show_guide(
        SESSION,
        Some(&guide(&[("Core", &["a.rs", "b.rs"]), ("Tests", &["t.rs"])])),
    );
    hold.finish_read(SESSION, reading(resume(3, state)));
    hold
}

fn continue_at(position: ReviewPosition) -> ResumeState {
    ResumeState::Continue { position }
}

fn move_ask(based_on: u64, position: ReviewPosition) -> Ask {
    Ask::MoveReviewPosition {
        scope: scope(),
        guide: "g1".into(),
        based_on,
        position,
    }
}

#[test]
fn reading_the_position_sends_nothing_and_tells_what_was_left() {
    let mut hold = ReviewResumeHold::default();
    let outcome = hold.finish_read(SESSION, reading(resume(0, ResumeState::Unread)));
    assert_eq!(
        outcome,
        ReviewResumeOutcome::Read {
            state: ReviewResumeState::Unread
        }
    );
    let place = position(1, "Tests", Some(0), Some("t.rs"));
    let outcome = hold.finish_read(SESSION, reading(resume(2, continue_at(place.clone()))));
    assert_eq!(
        outcome,
        ReviewResumeOutcome::Read {
            state: ReviewResumeState::Continue {
                place: place.into()
            }
        }
    );
}

#[test]
fn an_older_answer_does_not_take_the_place_of_a_newer_position() {
    let mut hold = hold(continue_at(position(0, "Core", None, None)));
    let outcome = hold.finish_read(SESSION, reading(resume(2, ResumeState::Unread)));
    assert!(matches!(
        outcome,
        ReviewResumeOutcome::Read {
            state: ReviewResumeState::Continue { .. }
        }
    ));
}

#[test]
fn a_position_that_is_gone_says_why_and_what_to_review_again() {
    let mut hold = ReviewResumeHold::default();
    let previous = position(1, "Tests", Some(0), Some("t.rs"));
    let state = ResumeState::Gone {
        reason: GoneReason::GuideReplaced,
        previous: previous.clone(),
        re_review: vec![SectionRef {
            index: 1,
            title: "Tests".into(),
            paths: vec!["t.rs".into(), "u.rs".into()],
        }],
        missing: vec!["u.rs".into()],
    };
    let outcome = hold.finish_read(SESSION, reading(resume(4, state)));
    assert_eq!(
        outcome,
        ReviewResumeOutcome::Read {
            state: ReviewResumeState::Gone {
                reason: ReviewGoneReason::GuideReplaced,
                previous: previous.into(),
                re_review: vec![ReviewSectionRef {
                    index: 1,
                    title: "Tests".into(),
                    paths: vec!["t.rs".into(), "u.rs".into()],
                }],
                missing: vec!["u.rs".into()],
            }
        }
    );
    for (reason, shown) in [
        (GoneReason::GuideDeleted, ReviewGoneReason::GuideDeleted),
        (GoneReason::FileRemoved, ReviewGoneReason::FileRemoved),
    ] {
        assert_eq!(ReviewGoneReason::from(reason), shown);
    }
}

#[test]
fn a_host_that_does_not_speak_it_is_told_so_and_a_failure_is_not_an_answer() {
    let mut hold = ReviewResumeHold::default();
    assert_eq!(
        hold.finish_read(SESSION, Reached::Unsupported),
        ReviewResumeOutcome::Unsupported
    );
    assert_eq!(
        hold.finish_read(
            SESSION,
            Reached::Answer(Answer::Failed {
                text: "no such ask".into()
            })
        ),
        ReviewResumeOutcome::Failed {
            why: "no such ask".into()
        }
    );
    assert_eq!(
        hold.finish_read(SESSION, Reached::Answer(Answer::Done)),
        ReviewResumeOutcome::Failed {
            why: "The work machine did not return where the review was left".into()
        }
    );
    assert!(matches!(
        hold.begin_move(SESSION, &scope(), &at(0)),
        Begin::Done(ReviewMoveOutcome::Failed { .. })
    ));
}

#[test]
fn a_navigation_is_made_into_a_position_of_the_guide_that_is_shown() {
    let mut hold = hold(ResumeState::Unread);
    // A file the section names gives its item.
    let by_path = ReviewNavigation {
        section: 0,
        item: None,
        path: Some("b.rs".into()),
    };
    assert_eq!(
        hold.begin_move(SESSION, &scope(), &by_path),
        Begin::Send(move_ask(3, position(0, "Core", Some(1), Some("b.rs"))))
    );
    hold.finish_move(
        SESSION,
        &scope(),
        moved(
            true,
            resume(4, continue_at(position(0, "Core", Some(1), Some("b.rs")))),
        ),
    );
    // An item gives its file.
    let by_item = ReviewNavigation {
        section: 1,
        item: Some(0),
        path: None,
    };
    assert_eq!(
        hold.begin_move(SESSION, &scope(), &by_item),
        Begin::Send(move_ask(4, position(1, "Tests", Some(0), Some("t.rs"))))
    );
}

#[test]
fn a_navigation_to_what_the_guide_does_not_have_is_refused_before_it_is_sent() {
    let mut hold = hold(ResumeState::Unread);
    for navigation in [
        at(2),
        ReviewNavigation {
            section: 1,
            item: Some(5),
            path: None,
        },
    ] {
        assert!(matches!(
            hold.begin_move(SESSION, &scope(), &navigation),
            Begin::Done(ReviewMoveOutcome::Failed { .. })
        ));
    }
    // And nothing is on its way, so the next one is sent.
    assert!(matches!(
        hold.begin_move(SESSION, &scope(), &at(1)),
        Begin::Send(_)
    ));
}

#[test]
fn a_move_is_based_on_the_revision_read_and_the_position_read_back_is_the_next_base() {
    let mut hold = hold(ResumeState::Unread);
    let first = position(0, "Core", None, None);
    assert_eq!(
        hold.begin_move(SESSION, &scope(), &at(0)),
        Begin::Send(move_ask(3, first.clone()))
    );
    let done = hold.finish_move(
        SESSION,
        &scope(),
        moved(true, resume(4, continue_at(first.clone()))),
    );
    assert_eq!(
        done,
        Moved {
            outcome: ReviewMoveOutcome::Moved {
                state: ReviewResumeState::Continue {
                    place: first.into()
                }
            },
            next: None
        }
    );
    assert_eq!(
        hold.begin_move(SESSION, &scope(), &at(1)),
        Begin::Send(move_ask(4, position(1, "Tests", None, None)))
    );
}

#[test]
fn going_where_the_position_is_sends_nothing() {
    let mut hold = hold(continue_at(position(1, "Tests", None, None)));
    assert_eq!(
        hold.begin_move(SESSION, &scope(), &at(1)),
        Begin::Done(ReviewMoveOutcome::Skipped)
    );
}

#[test]
fn one_move_is_on_its_way_at_a_time_and_the_latest_navigation_follows_it() {
    let mut hold = hold(ResumeState::Unread);
    let Begin::Send(_) = hold.begin_move(SESSION, &scope(), &at(0)) else {
        panic!("not sent")
    };
    for section in [1, 0, 1] {
        assert_eq!(
            hold.begin_move(SESSION, &scope(), &at(section)),
            Begin::Done(ReviewMoveOutcome::Queued)
        );
    }
    let first = position(0, "Core", None, None);
    let done = hold.finish_move(
        SESSION,
        &scope(),
        moved(true, resume(4, continue_at(first))),
    );
    // Only the latest, from the revision the first move made.
    assert_eq!(
        done.next,
        Some(move_ask(4, position(1, "Tests", None, None)))
    );
    // It is still one at a time until that one is answered.
    assert_eq!(
        hold.begin_move(SESSION, &scope(), &at(0)),
        Begin::Done(ReviewMoveOutcome::Queued)
    );
    let last = position(1, "Tests", None, None);
    let done = hold.finish_move(SESSION, &scope(), moved(true, resume(5, continue_at(last))));
    assert!(matches!(done.outcome, ReviewMoveOutcome::Moved { .. }));
    assert_eq!(
        done.next,
        Some(move_ask(5, position(0, "Core", None, None)))
    );
}

#[test]
fn a_move_another_device_made_first_is_adopted_and_nothing_is_written_over_it() {
    let mut hold = hold(ResumeState::Unread);
    let Begin::Send(_) = hold.begin_move(SESSION, &scope(), &at(0)) else {
        panic!("not sent")
    };
    hold.begin_move(SESSION, &scope(), &at(1));
    let other = position(1, "Tests", Some(0), Some("t.rs"));
    let done = hold.finish_move(
        SESSION,
        &scope(),
        moved(false, resume(7, continue_at(other.clone()))),
    );
    assert_eq!(
        done,
        Moved {
            outcome: ReviewMoveOutcome::Refused {
                state: ReviewResumeState::Continue {
                    place: other.clone().into()
                }
            },
            next: None
        }
    );
    // What waited is gone, and the next navigation is based on the other
    // device's revision.
    assert_eq!(
        hold.begin_move(SESSION, &scope(), &at(0)),
        Begin::Send(move_ask(7, position(0, "Core", None, None)))
    );
}

#[test]
fn a_move_that_may_have_been_written_is_not_based_on_what_was_read_before() {
    let mut hold = hold(ResumeState::Unread);
    let Begin::Send(_) = hold.begin_move(SESSION, &scope(), &at(0)) else {
        panic!("not sent")
    };
    assert!(matches!(
        hold.finish_move(SESSION, &scope(), Reached::Lost("hung up".into()))
            .outcome,
        ReviewMoveOutcome::Lost { .. }
    ));
    assert!(matches!(
        hold.begin_move(SESSION, &scope(), &at(0)),
        Begin::Done(ReviewMoveOutcome::Failed { .. })
    ));
    // Reading again gives a base to move from.
    hold.finish_read(SESSION, reading(resume(5, ResumeState::Unread)));
    assert_eq!(
        hold.begin_move(SESSION, &scope(), &at(0)),
        Begin::Send(move_ask(5, position(0, "Core", None, None)))
    );
}

#[test]
fn a_move_the_host_failed_keeps_the_position_and_frees_the_next_move() {
    let mut hold = hold(ResumeState::Unread);
    let Begin::Send(_) = hold.begin_move(SESSION, &scope(), &at(0)) else {
        panic!("not sent")
    };
    let done = hold.finish_move(
        SESSION,
        &scope(),
        Reached::Answer(Answer::Failed {
            text: "The guide has no such section".into(),
        }),
    );
    assert_eq!(
        done.outcome,
        ReviewMoveOutcome::Failed {
            why: "The guide has no such section".into()
        }
    );
    assert!(matches!(
        hold.begin_move(SESSION, &scope(), &at(0)),
        Begin::Send(Ask::MoveReviewPosition { based_on: 3, .. })
    ));
}

#[test]
fn a_position_that_is_gone_can_be_moved_from_the_guide_that_is_current() {
    let previous = position(1, "Tests", None, None);
    let mut hold = hold(ResumeState::Gone {
        reason: GoneReason::GuideReplaced,
        previous,
        re_review: Vec::new(),
        missing: Vec::new(),
    });
    assert_eq!(
        hold.begin_move(SESSION, &scope(), &at(1)),
        Begin::Send(move_ask(3, position(1, "Tests", None, None)))
    );
}

#[test]
fn without_a_guide_there_is_nothing_to_base_a_move_on() {
    let mut hold = ReviewResumeHold::default();
    hold.show_guide(SESSION, Some(&guide(&[("Core", &["a.rs"])])));
    hold.finish_read(
        SESSION,
        reading(ReviewResume {
            revision: 0,
            guide: None,
            state: ResumeState::Unread,
        }),
    );
    assert!(matches!(
        hold.begin_move(SESSION, &scope(), &at(0)),
        Begin::Done(ReviewMoveOutcome::Failed { .. })
    ));
}

fn diff(lines: &[(GitKind, &str)]) -> Vec<GitLine> {
    lines
        .iter()
        .map(|(kind, text)| GitLine {
            kind: *kind,
            text: (*text).into(),
        })
        .collect()
}

fn since_file(path: &str, change: SinceChange, mention: GuideMention, expired: bool) -> SinceFile {
    SinceFile {
        path: path.into(),
        change,
        mention,
        history_expired: expired,
        lines: diff(&[
            (GitKind::File, path),
            (GitKind::Hunk, "@@ -1,1 +1,1 @@"),
            (GitKind::Removed, "-old"),
            (GitKind::Added, "+new"),
        ]),
    }
}

fn since(files: Vec<SinceFile>) -> ReviewSince {
    ReviewSince {
        confirmed_at_ms: Some(1_000),
        token: "tok".into(),
        files,
        unchanged: 4,
    }
}

#[test]
fn the_changes_since_say_which_files_the_guide_leaves_out_and_which_lost_their_history() {
    let view = since_view(since(vec![
        since_file("a.rs", SinceChange::Added, GuideMention::InGuide, false),
        since_file("b.rs", SinceChange::Changed, GuideMention::NotInGuide, true),
        since_file(
            "c.rs",
            SinceChange::Removed,
            GuideMention::NotInGuide,
            false,
        ),
        since_file("d.rs", SinceChange::Changed, GuideMention::InGuide, false),
    ]));
    assert_eq!(view.token, "tok");
    assert_eq!(view.confirmed_at_ms, Some(1_000));
    assert_eq!(
        (
            view.unchanged,
            view.added,
            view.changed,
            view.removed,
            view.left_out
        ),
        (4, 1, 2, 1, 2)
    );
    assert_eq!(view.files[1].mention, ReviewGuideMention::LeftOut);
    assert!(view.files[1].history_expired);
    assert_eq!(view.files[2].change, ReviewSinceChange::Removed);
    // Lines read as the patch view draws them: numbered, marks stripped.
    let lines = &view.files[0].patch.hunks[0].lines;
    assert_eq!((lines[0].old, lines[0].new), (Some(1), None));
    assert_eq!(lines[0].code.kind, DiffKind::Removed);
    assert_eq!(lines[0].code.text, "old");
    assert_eq!(lines[1].code.text, "new");
    assert_eq!(lines[1].code.language.as_deref(), Some("rust"));
}

#[test]
fn no_guide_is_not_a_file_left_out_of_it_and_an_unconfirmed_change_lists_nothing() {
    let view = since_view(since(vec![since_file(
        "a.rs",
        SinceChange::Added,
        GuideMention::NoGuide,
        false,
    )]));
    assert_eq!(view.left_out, 0);
    assert_eq!(view.files[0].mention, ReviewGuideMention::Unguided);
    let view = since_view(ReviewSince {
        confirmed_at_ms: None,
        token: "t".into(),
        files: Vec::new(),
        unchanged: 0,
    });
    assert_eq!(view.confirmed_at_ms, None);
    assert!(view.files.is_empty());
}

#[test]
fn a_difference_of_two_diffs_loses_its_marks_though_its_headings_number_nothing() {
    let patch = excerpt(
        "x.rs",
        &diff(&[
            (GitKind::Hunk, "@@ @@"),
            (GitKind::Context, " same"),
            (GitKind::Removed, "-was"),
            (GitKind::Added, "+is"),
            (GitKind::Context, "\\ No newline at end of file"),
        ]),
    );
    let lines = &patch.hunks[0].lines;
    assert_eq!(patch.hunks[0].number, Some(1));
    assert_eq!(patch.hunks[0].heading, "@@ @@");
    assert_eq!(
        lines
            .iter()
            .map(|l| l.code.text.as_str())
            .collect::<Vec<_>>(),
        ["same", "was", "is", "\\ No newline at end of file"]
    );
    assert!(lines.iter().all(|l| l.old.is_none() && l.new.is_none()));
    assert_eq!(lines[3].code.language, None);
}

#[test]
fn a_window_without_a_heading_is_one_unnumbered_hunk() {
    let patch = excerpt(
        "メモ.md",
        &diff(&[(GitKind::Context, " 名前"), (GitKind::Added, "+新")]),
    );
    assert_eq!(patch.hunks.len(), 1);
    assert_eq!(patch.hunks[0].number, None);
    assert_eq!(patch.hunks[0].lines[0].code.text, "名前");
    assert_eq!(patch.hunks[0].lines[1].code.text, "新");
    assert!(excerpt("a.rs", &[]).hunks.is_empty());
}

#[test]
fn confirming_says_whether_the_point_was_set_and_shows_the_change_as_it_stands() {
    let answer = |confirmed| {
        Reached::Answer(Answer::ReviewConfirmed {
            confirmed,
            since: Box::new(since(Vec::new())),
        })
    };
    assert!(matches!(
        finish_confirm(answer(true)),
        ReviewConfirmOutcome::Confirmed { .. }
    ));
    let ReviewConfirmOutcome::Refused { since } = finish_confirm(answer(false)) else {
        panic!("not refused")
    };
    assert_eq!(since.token, "tok");
    assert_eq!(
        finish_confirm(Reached::Unsupported),
        ReviewConfirmOutcome::Unsupported
    );
    assert!(matches!(
        finish_confirm(Reached::Lost("hung up".into())),
        ReviewConfirmOutcome::Lost { .. }
    ));
    assert!(matches!(
        finish_confirm(Reached::Failed("changed".into())),
        ReviewConfirmOutcome::Failed { .. }
    ));
    assert_eq!(
        confirm_ask(scope(), "tok".into()),
        Ask::ConfirmReviewPoint {
            scope: scope(),
            token: "tok".into()
        }
    );
}

fn comment(id: u64, text: &str, quoted: &[&str]) -> Comment {
    Comment {
        id,
        rev: Rev::WorkingCopy,
        anchor: Anchor {
            path: "a.rs".into(),
            side: Side::New,
            start: 2,
            end: 2,
        },
        quoted: quoted.iter().map(|q| (*q).into()).collect(),
        text: text.into(),
        resolved: false,
        sent: false,
        author: None,
        github: None,
    }
}

fn history(
    comment: Comment,
    freshness: Freshness,
    first_text: &str,
    before: Vec<GitLine>,
    now: SpotNow,
) -> CommentHistory {
    CommentHistory {
        comment,
        freshness,
        first_text: first_text.into(),
        before,
        now,
    }
}

#[test]
fn a_comment_whose_lines_moved_stays_outdated_and_is_worth_showing() {
    let lines = diff(&[(GitKind::Added, "+found")]);
    let Reached::Answer(answer) = Reached::Answer(Answer::ReviewCommentHistory {
        comments: vec![history(
            comment(1, "why?", &["old"]),
            Freshness::Outdated,
            "why?",
            diff(&[(GitKind::Added, "+old")]),
            SpotNow::Moved { lines },
        )],
    }) else {
        unreachable!()
    };
    let ReviewHistoryOutcome::Read { comments } = finish_history(Reached::Answer(answer)) else {
        panic!("not read")
    };
    let entry = &comments[0];
    assert!(entry.outdated && entry.notable && !entry.edited && !entry.resolved);
    assert_eq!(
        (entry.start, entry.end, entry.side),
        (2, 2, ReviewSide::New)
    );
    assert_eq!(
        entry.before.as_ref().unwrap().hunks[0].lines[0].code.text,
        "old"
    );
    let ReviewSpot::Moved { lines } = &entry.now else {
        panic!("not moved")
    };
    assert_eq!(lines.hunks[0].lines[0].code.text, "found");
}

#[test]
fn a_comment_that_reads_as_it_did_is_not_worth_showing_until_it_was_edited() {
    let same = |text: &str, first: &str, before: Vec<GitLine>| {
        history(
            comment(1, text, &["x"]),
            Freshness::Current,
            first,
            before,
            SpotNow::Same {
                lines: diff(&[(GitKind::Context, " x")]),
            },
        )
    };
    let reached = Reached::Answer(Answer::ReviewCommentHistory {
        comments: vec![
            same("a", "a", Vec::new()),
            same("b", "a", Vec::new()),
            history(
                comment(2, "c", &[]),
                Freshness::Current,
                "c",
                Vec::new(),
                SpotNow::Gone,
            ),
        ],
    });
    let ReviewHistoryOutcome::Read { comments } = finish_history(reached) else {
        panic!("not read")
    };
    assert_eq!(
        comments.iter().map(|c| c.notable).collect::<Vec<_>>(),
        [false, true, true]
    );
    assert!(comments[1].edited);
    assert_eq!(comments[1].first_text, "a");
    // Made before the lines were kept: none are shown.
    assert_eq!(comments[0].before, None);
    assert_eq!(comments[2].now, ReviewSpot::Gone);
}

#[test]
fn the_reads_of_an_old_host_are_unsupported_and_never_a_failure_of_the_review() {
    assert_eq!(
        finish_since(Reached::Unsupported),
        ReviewSinceOutcome::Unsupported
    );
    assert_eq!(
        finish_history(Reached::Unsupported),
        ReviewHistoryOutcome::Unsupported
    );
    assert!(matches!(
        finish_since(Reached::Answer(Answer::Done)),
        ReviewSinceOutcome::Failed { .. }
    ));
}
