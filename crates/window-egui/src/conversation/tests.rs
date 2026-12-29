use super::document::*;

#[test]
fn a_backwards_selection_spans_unpainted_messages_and_preserves_unicode() {
    let rows = ["aあ", "🦊", "b終"];
    assert_eq!(copy(3, (2, 1), (0, 1), |i| rows[i].into()), "あ\n🦊\nb");
}

#[test]
fn selecting_everything_includes_the_unseen_middle() {
    let text = copy(20001, (0, 0), (20000, usize::MAX), |i| i.to_string());
    assert_eq!(text.lines().count(), 20001);
    assert!(text.ends_with("20000"));
}

#[test]
fn markdown_preserves_code_and_separates_cells() {
    let doc = parse("# Hello\n\n|A|B|\n|-|-|\n|あ|い|\n\n```\n# literal\n```");
    assert_eq!(doc.text, "Hello\nA\tB\nあ\tい\n# literal");
}
