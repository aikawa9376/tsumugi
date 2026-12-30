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
    let prefix = build_prefix_y(&lines, &rows, &folds, false, &[]);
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
    let tall = build_prefix_y(&lines, &rows, &folds, false, &broken);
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
