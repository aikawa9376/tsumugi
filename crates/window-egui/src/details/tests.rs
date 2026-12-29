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
