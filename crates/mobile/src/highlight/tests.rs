use super::*;

#[test]
fn diff_kinds_cross_the_mobile_boundary() {
    let tokens = highlight("+a\n-b".into(), Some("diff".into()));
    assert_eq!(tokens[0].kind, TokenKind::Added);
    assert_eq!(tokens[1].kind, TokenKind::Removed);
}
