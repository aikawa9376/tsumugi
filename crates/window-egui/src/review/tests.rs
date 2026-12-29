use super::*;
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
    assert_eq!(plain("\x1b[32mgreen\x1b[0m text"), "green text");
}
