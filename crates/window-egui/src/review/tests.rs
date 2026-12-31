use super::*;

fn diff_line(kind: DiffKind, text: &str) -> DiffLine {
    DiffLine {
        kind,
        text: text.to_owned(),
    }
}

#[test]
fn paired_rows_keep_the_original_line_addresses() {
    let lines = [
        DiffKind::File,
        DiffKind::Removed,
        DiffKind::Added,
        DiffKind::Added,
    ]
    .map(|kind| DiffLine {
        kind,
        text: String::new(),
    });
    let rows = diff_view::rows(&lines);
    assert_eq!(addresses(&rows, 4), [0, 1, 1, 2]);
}

#[test]
fn structural_text_hides_terminal_controls() {
    assert_eq!(render::plain("\x1b[32mgreen\x1b[0m text"), "green text");
}

#[test]
fn file_stats_count_additions_and_removals_per_file() {
    let lines = vec![
        diff_line(DiffKind::File, "a.rs"),
        diff_line(DiffKind::Hunk, "@@ -1,2 +1,3 @@"),
        diff_line(DiffKind::Context, " keep"),
        diff_line(DiffKind::Removed, "-old"),
        diff_line(DiffKind::Added, "+new1"),
        diff_line(DiffKind::Added, "+new2"),
        diff_line(DiffKind::File, "b.rs"),
        diff_line(DiffKind::Removed, "-gone"),
    ];
    let stats = render::file_stats(&lines);
    assert_eq!(stats.get("a.rs"), Some(&(2, 1)));
    assert_eq!(stats.get("b.rs"), Some(&(0, 1)));
}

#[test]
fn prefix_y_and_first_visible_locate_rows_with_headers_and_folds() {
    let lines = vec![
        diff_line(DiffKind::File, "a.rs"),
        diff_line(DiffKind::Hunk, "@@ -10,2 +10,2 @@"),
        diff_line(DiffKind::Context, " keep"),
        diff_line(DiffKind::Added, "+more"),
    ];
    let rows = diff_view::rows(&lines);
    let folds: HashMap<usize, u32> = diff_view::folds(&lines).into_iter().collect();
    assert_eq!(folds.get(&1), Some(&9));
    let prefix = build_prefix_y(&lines, &rows, &folds, false, &[], &HashMap::new());
    assert_eq!(
        prefix,
        vec![
            0.,
            FILE_H,
            FILE_H + FOLD_H + LINE_H,
            FILE_H + FOLD_H + LINE_H * 2.,
            FILE_H + FOLD_H + LINE_H * 3.,
        ]
    );
    // A line broken into three rows is as tall as the three.
    let broken = [vec![], vec![], vec![4, 8], vec![]];
    let tall = build_prefix_y(&lines, &rows, &folds, false, &broken, &HashMap::new());
    assert_eq!(tall[3] - tall[2], LINE_H * 3.);
    let slot_bottom = |r: usize| prefix[r + 1];
    assert_eq!(first_visible(lines.len(), 0., slot_bottom), 0);
    assert_eq!(first_visible(lines.len(), FILE_H + 1., slot_bottom), 1);
    assert_eq!(
        first_visible(lines.len(), FILE_H + FOLD_H + LINE_H + 1., slot_bottom),
        2
    );
}

#[test]
fn splice_unfolded_replaces_only_the_requested_file_range() {
    let base = vec![
        diff_line(DiffKind::File, "a.rs"),
        diff_line(DiffKind::Hunk, "@@ -5,1 +5,1 @@"),
        diff_line(DiffKind::Added, "+x"),
        diff_line(DiffKind::File, "b.rs"),
        diff_line(DiffKind::Added, "+y"),
    ];
    let whole = vec![
        diff_line(DiffKind::File, "a.rs"),
        diff_line(DiffKind::Context, " 1"),
        diff_line(DiffKind::Context, " 2"),
        diff_line(DiffKind::Added, "+x"),
    ];
    let spliced = splice_unfolded(&base, &[("a.rs".to_owned(), whole)]);
    assert_eq!(spliced.len(), 6);
    assert_eq!(spliced[0].text, "a.rs");
    assert_eq!(spliced[4].text, "b.rs");
}

#[test]
fn only_non_text_pictures_get_a_comparison_under_the_header() {
    let change = |path: &str| Change {
        status: " M".into(),
        path: path.into(),
        from: None,
    };
    assert!(diff_view::is_picture(&change("a.jpg")));
    assert!(!diff_view::is_picture(&change("a.svg")));
    assert!(!diff_view::is_picture(&change("a.bin")));
    let lines = [
        diff_line(DiffKind::File, "a.jpg"),
        diff_line(DiffKind::File, "a.svg"),
    ];
    for two in [false, true] {
        let prefix = build_prefix_y(
            &lines,
            &diff_view::rows(&lines),
            &HashMap::new(),
            two,
            &[],
            &HashMap::from([(0, 240.)]),
        );
        assert_eq!(prefix, [0., FILE_H + 240., FILE_H * 2. + 240. + 8.]);
    }
}

#[test]
fn only_worktree_comparisons_request_authorship() {
    assert!(review::shows_written(&Rev::WorkingCopy));
    assert!(review::shows_written(&Rev::Base("main".into())));
    assert!(!review::shows_written(&Rev::Commit("abc".into())));
}

#[test]
fn a_stand_in_host_receives_only_the_selected_revision_and_can_prepare_a_draft() {
    use tsumugi_model::github::PullKey;
    use tsumugi_protocol::{
        PullRequestComment, PullRequestCommentDelivery, PullRequestCommentKind,
    };
    use tsumugi_window_shared::pull_comments::Inbox;
    let pull = PullKey {
        repository: "test/repo".into(),
        number: 7,
    };
    let host = |ask| match ask {
        Ask::ReadPullRequestComments { pull: key } => {
            assert_eq!(key, pull);
            Answer::PullRequestComments {
                pending: ["1", "2"]
                    .map(|id| PullRequestComment {
                        id: id.into(),
                        revision: "v2".into(),
                        kind: PullRequestCommentKind::Review,
                        author: None,
                        body: "Please check".into(),
                        url: String::new(),
                        review_state: None,
                        location: None,
                    })
                    .to_vec(),
                draft: None,
                projects: vec![],
                stale: false,
                send_unavailable: None,
            }
        }
        Ask::SendPullRequestComments { pull: key, entries } => {
            assert_eq!(key, pull);
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].id, "2");
            assert_eq!(entries[0].revision, "v2");
            Answer::PullRequestCommentsSent {
                delivery: PullRequestCommentDelivery::Draft {
                    revision: "d".into(),
                },
            }
        }
        _ => panic!("unexpected request"),
    };
    let mut chosen = std::collections::BTreeMap::from([("1".into(), "v1".into())]);
    let mut inbox = Inbox::read(
        host(Ask::ReadPullRequestComments { pull: pull.clone() }),
        &mut chosen,
    )
    .unwrap();
    assert!(chosen.is_empty());
    assert!(inbox.send(&pull, &chosen).is_none());
    chosen.insert("2".into(), "v2".into());
    inbox.stale = true;
    assert!(inbox.send(&pull, &chosen).is_none());
    inbox.stale = false;
    let answer = host(inbox.send(&pull, &chosen).unwrap());
    let (message, refresh) = Inbox::delivered(answer, &mut chosen);
    assert!(refresh && chosen.is_empty() && message.contains("draft"));
    chosen.insert("2".into(), "v2".into());
    let (_, refresh) = Inbox::delivered(
        Answer::Unconfirmed {
            text: "lost".into(),
        },
        &mut chosen,
    );
    assert!(!refresh && chosen.is_empty());
}

#[test]
fn guide_lines_leave_room_for_a_japanese_title() {
    let (title, meta) = render::guide_offsets();
    assert_eq!((title, meta), (7., 28.));
    assert_eq!(crate::tokens::height::GUIDE_ROW - meta, 20.);
}

#[test]
fn file_selection_leaves_a_gap_inside_the_hit_target() {
    let row = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(160., crate::tokens::height::FILE_ROW),
    );
    let fill = render::file_fill(row);
    assert_eq!((fill.top(), fill.bottom(), fill.width()), (1., 27., 160.));
}

#[test]
fn review_row_heights_match_the_design_system() {
    assert_eq!((LINE_H, FOLD_H, FILE_H), (22., 26., 32.));
}

#[test]
fn a_long_diff_in_a_narrow_details_panel_takes_more_than_one_row() {
    let ctx = egui::Context::default();
    let theme = crate::theme::Theme::apply(&ctx, &tsumugi_term::Palette::default());
    crate::theme::fonts(&ctx);
    let output = ctx.run_ui(Default::default(), |ui| {
        ui.set_width(224.);
        let line = diff_line(DiffKind::Added, &"long line ".repeat(10));
        let top = ui.cursor().top();
        plain_line(ui, &line, &theme);
        assert!(ui.cursor().top() - top >= LINE_H * 2.);
    });
    output.drop_without_applying_deltas();
}

#[test]
fn structural_lines_drop_terminal_colours_before_wrap_positions_are_measured() {
    let text = "\x1b[1m\x1b[93m東京\x1b[39m\x1b[0m";
    let mut line = diff_line(DiffKind::Difft, text);
    render::prepare_line(&mut line);
    assert_eq!(line.text, "東京");
    let mut literal = diff_line(DiffKind::Added, text);
    render::prepare_line(&mut literal);
    assert_eq!(literal.text, text);
}
