use super::*;
#[test]
fn tasks_open_the_issue_and_sessions_take_the_keys() {
    assert!(
        matches!(open(Default::default(),"t".into(),true),Msg::LocalIssueShow(_,id) if id=="t")
    );
    assert!(
        matches!(open(Default::default(),"s".into(),false),Msg::OpenRow{item:Item::Session(_,id),how:Some(Opening::Existing),take_keys:true} if id=="s")
    );
}
#[test]
fn replies_are_composed_before_any_write() {
    let mut thread = Thread::default();
    thread.body.body = "A question".into();
    let mut page = Page {
        selected: Some(0),
        ..Default::default()
    };
    let mut out = Vec::new();
    page.action(Github::Reply, &thread, &mut out);
    assert!(matches!(out.as_slice(), [Msg::GitHubCompose(_)]));
}
