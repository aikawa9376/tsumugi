use super::*;
use tsumugi_core::viewers::Github;
use tsumugi_model::github::{Check, Method, Outcome, Post, PullStage, ReviewThread, Thread};

#[test]
fn tasks_open_the_issue_and_sessions_take_the_keys() {
    assert!(
        matches!(open(Default::default(), "t".into(), true), Msg::LocalIssueShow(_, id) if id == "t")
    );
    assert!(
        matches!(open(Default::default(), "s".into(), false), Msg::OpenRow { item: Item::Session(_, id), how: Some(Opening::Existing), take_keys: true } if id == "s")
    );
}

#[test]
fn replies_are_composed_before_any_write() {
    let mut thread = Thread::default();
    thread.body.body = "A question".into();
    let mut page = github::Page {
        selected: Some(0),
        ..Default::default()
    };
    let mut out = Vec::new();
    page.action(Github::Reply, &thread, &mut out);
    assert!(matches!(out.as_slice(), [Msg::GitHubCompose(_)]));
}

#[test]
fn github_action_labels_and_helpers_match_pull_and_issue_state() {
    assert_eq!(
        github::draft_ready_label(Some(PullStage::Draft)),
        Some("Mark ready")
    );
    assert_eq!(
        github::draft_ready_label(Some(PullStage::Open)),
        Some("Convert to draft")
    );
    assert_eq!(github::draft_ready_label(Some(PullStage::Merged)), None);
    assert_eq!(
        github::close_reopen_label(true, "closed", Some(PullStage::Closed)),
        Some("Reopen")
    );
    assert_eq!(
        github::close_reopen_label(true, "merged", Some(PullStage::Merged)),
        None
    );
    assert_eq!(
        github::close_reopen_label(false, "open", None),
        Some("Close")
    );
    assert_eq!(github::reaction_emoji("+1"), "👍");
    assert_eq!(github::reaction_emoji("rocket"), "🚀");

    let mut thread = Thread::default();
    assert!(!github::has_failing_checks(&thread));
    assert!(!github::has_unresolved_threads(&thread));
    assert_eq!(github::merge_methods(&thread), Method::ALL.to_vec());

    thread.checks.push(Check {
        name: "ci".into(),
        outcome: Outcome::Failed,
        ..Default::default()
    });
    thread.said.push(Post {
        thread: Some(ReviewThread {
            id: "rt1".into(),
            resolved: false,
            path: "a.rs".into(),
            ..Default::default()
        }),
        ..Default::default()
    });
    assert!(github::has_failing_checks(&thread));
    assert!(github::has_unresolved_threads(&thread));
}
