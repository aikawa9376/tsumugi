use super::*;
use tsumugi_protocol::{TurnSnapshot, TurnSnapshotKind};

#[test]
fn issue_and_task_follow_the_same_record() {
    let env = Default::default();
    for row in [
        Item::Task(env, "t".into()),
        Item::LocalIssue(Default::default(), "/tmp".into(), "t".into()),
    ] {
        let shown = d::Shown {
            selected: Some(row),
            ..Default::default()
        };
        assert_eq!(shown.issue_id(), Some("t"));
        assert_eq!(shown.subject(), d::Subject::LocalIssue);
    }
}

#[test]
fn only_the_state_badge_offers_to_dismiss_a_reply() {
    assert!(panels::dismiss_on("State", true));
    assert!(!panels::dismiss_on("Git", true));
    assert!(!panels::dismiss_on("State", false));
}

#[test]
fn a_description_folds_to_its_first_line() {
    assert_eq!(
        panels::summed_up("fix: a\n\nwhy it is\nneeded\n"),
        ("fix: a", Some("why it is\nneeded"))
    );
    assert_eq!(panels::summed_up("fix: a\n"), ("fix: a", None));
    assert_eq!(panels::summed_up("fix: a\n\n  \n"), ("fix: a", None));
}

#[test]
fn turn_snapshot_comparison_and_titles() {
    let start = TurnSnapshot {
        number: 0,
        kind: TurnSnapshotKind::Start,
        commit: "aaa".into(),
        at_ms: 100,
    };
    let turn = TurnSnapshot {
        number: 2,
        kind: TurnSnapshotKind::Turn,
        commit: "bbb".into(),
        at_ms: 200,
    };
    assert_eq!(panels::snapshot_title(&start), "Before the first turn");
    assert_eq!(panels::snapshot_title(&turn), "Turn snapshot 2");
    assert!(panels::snapshot_comparison(Some(&start), Some(&start)).is_none());
    assert!(panels::snapshot_comparison(Some(&start), Some(&turn)).is_some());
}

#[test]
fn github_status_letters_match_old_window() {
    assert_eq!(panels::gh_status_letter("added"), "A");
    assert_eq!(panels::gh_status_letter("removed"), "D");
    assert_eq!(panels::gh_status_letter("renamed"), "R");
    assert_eq!(panels::gh_status_letter("modified"), "M");
}

#[test]
fn previous_reply_preview_spends_its_lines_on_text() {
    let text = "# Result\n\n**Done** with `git`\nNext\nMore";
    assert_eq!(
        extras::reply_text(text, false),
        "Result\nDone with git\nNext…"
    );
    assert_eq!(
        extras::reply_text(text, true),
        "Result\n\nDone with git\nNext\nMore"
    );
}

#[test]
fn readiness_summary_uses_the_same_marks_as_the_checks() {
    use d::CheckTone::*;
    use tsumugi_core::icons::Icon;
    assert!(matches!(
        panels::check_mark(Warning),
        (Icon::AlertTriangle, "--wait")
    ));
    assert!(matches!(panels::check_mark(Blocker), (Icon::X, "--fail")));
    assert!(matches!(panels::check_mark(Okay), (Icon::Check, "--done")));
    assert!(matches!(
        panels::check_mark(Pending),
        (Icon::Loader, "--run")
    ));
}

#[test]
fn log_marks_precede_the_subject_in_repository_order() {
    let commit = tsumugi_model::repository::Commit {
        current: true,
        conflict: true,
        empty: true,
        bookmarks: vec!["main".into()],
        ..Default::default()
    };
    let labels: Vec<_> = log::marks(&commit).map(|(label, _)| label).collect();
    assert_eq!(labels, ["@", "conflict", "empty", "main"]);
}

#[test]
fn how_the_branch_stands_is_parted_from_the_rows_after_it() {
    let card = d::BranchCard {
        head: "topic".into(),
        detached: false,
        base: None,
        ahead: 0,
        behind: 0,
        added: 0,
        removed: 0,
        note: None,
    };
    let heading = Entry::Heading {
        group: d::Group::Changed,
        folded: false,
        count: 0,
    };
    let part = d::Part {
        placed: d::Placed::new(Component::Changes),
        place: 0,
        at: 4,
        rows: vec![Entry::Branch(card), heading],
        foot: false,
        said: None,
    };
    let (branch, rest) = below_branch(&part);
    assert_eq!((branch.at, branch.rows.len()), (4, 1));
    assert_eq!((rest.at, rest.rows.len()), (5, 1));
}

#[test]
fn long_revision_stays_inside_the_right_panel() {
    let state = State::default();
    let ctx = egui::Context::default();
    let theme = crate::theme::Theme::apply(&ctx, &tsumugi_term::Palette::default());
    crate::theme::fonts(&ctx);
    let mut pictures = crate::pictures::Pictures::default();
    let subject = "W".repeat(180);
    for (description, mut unfolded) in [
        (subject.clone(), false),
        (format!("{subject}\nbody"), false),
        (format!("{subject}\n{subject}"), true),
    ] {
        let revision = tsumugi_model::repository::Revision {
            author: String::new(),
            id: "abcdef012345".into(),
            short: "abcdef0".into(),
            description,
        };
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let right = ui.max_rect().right();
            let panel = egui::Panel::right("details")
                .exact_size(280.)
                .show(ui, |ui| {
                    let scroll =
                        ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let mut draw = Draw {
                                    state: &state,
                                    gpu: None,
                                    theme: &theme,
                                    pictures: &mut pictures,
                                    out: &mut Vec::new(),
                                };
                                panels::revision_description(
                                    ui,
                                    &mut draw,
                                    &revision,
                                    &mut unfolded,
                                );
                            });
                    assert!(scroll.content_size.x <= scroll.inner_rect.width() + 1.);
                });
            assert!(panel.response.rect.left() >= right - 281.);
        });
        output.textures_delta.clear();
    }
}

#[test]
fn details_rows_reserve_their_full_height() {
    use crate::tokens::space;
    let state = State::default();
    let ctx = egui::Context::default();
    let theme = crate::theme::Theme::apply(&ctx, &tsumugi_term::Palette::default());
    let mut pictures = crate::pictures::Pictures::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let mut draw = Draw {
            state: &state,
            gpu: None,
            theme: &theme,
            pictures: &mut pictures,
            out: &mut Vec::new(),
        };
        ui.spacing_mut().item_spacing.y = space::SM;
        let part = d::Part {
            placed: d::Placed::new(Component::Profiles),
            place: 0,
            at: 0,
            rows: vec![Entry::Heading {
                group: d::Group::Profiles,
                folded: false,
                count: 1,
            }],
            foot: false,
            said: None,
        };
        let start = ui.next_widget_position().y;
        rows::part(ui, &mut draw, &part, None, false, 0);
        assert_eq!(ui.spacing().item_spacing.y, space::SM);
        assert!(ui.next_widget_position().y > start);
        assert_eq!(
            ui.next_widget_position().y - ui.min_rect().bottom(),
            space::SM
        );
        let fact = ui.scope(|ui| rows::fact(ui, &draw, "Name", "main"));
        assert!(fact.response.rect.height() >= 24.);
        let meter = rows::gauge(
            ui,
            &mut draw,
            None,
            ("CPU", "1%", "idle"),
            0.01,
            (theme.quiet, false),
        );
        assert_eq!(meter.rect.height(), 48.);
    });
    output.textures_delta.clear();
}

#[test]
fn the_default_pull_footer_uses_the_github_renderer_for_checks() {
    let layout = d::Surface::github();
    assert!(
        layout
            .foot
            .iter()
            .any(|p| p.component == Component::GithubChecks && github_part(p.component))
    );
}

#[test]
fn a_commit_preview_counts_message_lines_before_wrapping() {
    let six = "one\ntwo\nthree\nfour\nfive\nsix";
    assert_eq!(commit::message_preview(six), (six, false));
    assert_eq!(
        commit::message_preview(&format!("{six}\nseven")),
        (six, true)
    );
    assert_eq!(commit::message_preview("a\n\nb"), ("a\n\nb", false));
}

#[test]
fn expansion_is_local_to_the_current_target() {
    let mut fold = commit::Expansion::default();
    assert!(!*fold.for_target(Some("a")));
    *fold.for_target(Some("a")) = true;
    assert!(*fold.for_target(Some("a")));
    assert!(!*fold.for_target(Some("b")));
    assert!(!*fold.for_target(Some("a")));
}

#[test]
fn merge_conflicts_take_priority_over_auto_merge_and_permission() {
    use tsumugi_model::github::{Merge, Method};
    let mut merge = Merge::default();
    assert_eq!(panels::merge_badge(&merge), ("Ready", "done", None));
    merge.permission = "READ".into();
    assert_eq!(panels::merge_badge(&merge), ("Blocked", "wait", None));
    merge.auto = Some(Method::Squash);
    assert_eq!(
        panels::merge_badge(&merge),
        ("Auto-merge", "coord", Some(Method::Squash.label()))
    );
    merge.conflicting = true;
    assert_eq!(panels::merge_badge(&merge), ("Conflicts", "fail", None));
}

#[test]
fn review_replies_count_once_per_thread() {
    use tsumugi_model::github::{Post, ReviewThread, Thread};
    let post = |id: &str, resolved| Post {
        thread: Some(ReviewThread {
            id: id.to_owned(),
            resolved,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut thread = Thread::default();
    assert_eq!(panels::review_counts(&thread), (0, 0));
    thread.said = vec![post("a", false), post("b", true), post("a", false)];
    assert_eq!(panels::review_counts(&thread), (1, 2));
}
