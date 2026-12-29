use super::*;

#[test]
fn a_kept_tree_returns_with_the_same_order() {
    let mut tree = Organize::default();
    tree.toggle_pin(
        &tsumugi_model::EnvironmentId::default(),
        std::path::Path::new("/repo"),
    );
    let restored = restore_tree(tree.to_json().as_bytes()).unwrap();
    assert!(matches!(restored,Msg::OrganizeRestored(t) if t.pinned_count()==1));
    assert!(restore_tree(b"bad").is_none());
}
