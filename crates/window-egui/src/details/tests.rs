use super::*;
#[test]
fn issue_and_task_follow_the_same_record() {
    let env = Default::default();
    for row in [
        Item::Task(env, "t".into()),
        Item::LocalIssue(Default::default(), "/tmp".into(), "t".into()),
    ] {
        assert_eq!(issue_id(&row), Some("t"));
    }
}

#[test]
fn changes_keep_both_git_columns() {
    let mut change = tsumugi_model::repository::Change {
        status: "MM".into(),
        path: "a".into(),
        from: None,
    };
    assert_eq!(file(&change), "MM  a");
    change.from = Some("b".into());
    assert_eq!(file(&change), "MM  b → a");
}
