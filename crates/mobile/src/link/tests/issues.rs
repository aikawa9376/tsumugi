use std::path::PathBuf;

use tsumugi_model::{NewLocalIssue, Priority};
use tsumugi_protocol::{ISSUE_AFTER_EDIT, ISSUE_DONE, ISSUE_HIDE};

use super::images::through_gateway_with;
use super::*;
use crate::PromptImage;
use crate::issues::{IssueMove, IssuePriority};

fn photo(mime: &str, bytes: &[u8]) -> PromptImage {
    PromptImage {
        mime: mime.into(),
        bytes: bytes.into(),
    }
}

fn keep(mime: &str, data: &str, path: &str) -> (Ask, Answer) {
    (
        Ask::KeepAttachment {
            mime: mime.into(),
            data: data.into(),
        },
        Answer::Kept {
            path: PathBuf::from(path),
        },
    )
}

fn new_issue(body: &str) -> NewLocalIssue {
    NewLocalIssue {
        id: "an-id".into(),
        dir: PathBuf::new(),
        title: "Title".into(),
        body: body.into(),
        project: Some("api".into()),
        priority: Priority::Normal,
        after: Vec::new(),
        bot: None,
    }
}

#[tokio::test]
async fn an_issue_is_saved_with_its_images_named_on_lines_of_their_own_once_every_upload_is_confirmed()
 {
    let images = [photo("image/jpeg", b"jpg"), photo("image/png", b"png")];
    let expected = vec![
        keep("image/jpeg", "anBn", "/kept/one.jpg"),
        keep("image/png", "cG5n", "/kept/two.png"),
        (
            Ask::CreateLocalIssue(new_issue("Please fix\n\n/kept/one.jpg\n/kept/two.png")),
            Answer::Done,
        ),
    ];
    let outcome = through_gateway_with(expected, |remote, identity| async move {
        create_issue(
            &remote,
            &identity,
            new_issue("Please fix"),
            &images,
            &[],
            || true,
        )
        .await
    })
    .await;
    assert_eq!(outcome, Outcome::Sent);
}

#[tokio::test]
async fn a_refused_upload_saves_no_issue() {
    let images = [photo("image/jpeg", b"jpg")];
    let why = "The image could not be saved".to_string();
    let expected = vec![(
        Ask::KeepAttachment {
            mime: "image/jpeg".into(),
            data: "anBn".into(),
        },
        Answer::Failed { text: why.clone() },
    )];
    let outcome = through_gateway_with(expected, |remote, identity| async move {
        create_issue(
            &remote,
            &identity,
            new_issue("Please fix"),
            &images,
            &[],
            || true,
        )
        .await
    })
    .await;
    assert_eq!(outcome, Outcome::NotSent { why });
}

#[tokio::test]
async fn an_open_issue_is_edited_through_the_edit_ask_with_its_images_named_below_its_words() {
    let images = [photo("image/png", b"png")];
    let expected = vec![
        keep("image/png", "cG5n", "/kept/shot.png"),
        (
            Ask::EditLocalIssue {
                id: "an-id".into(),
                title: Some("Better title".into()),
                body: Some("Better words\n\n/kept/shot.png".into()),
            },
            Answer::Done,
        ),
    ];
    let outcome = through_gateway_with(expected, |remote, identity| async move {
        edit_issue(
            &remote,
            &identity,
            "an-id",
            "Better title".into(),
            "Better words".into(),
            &images,
            &[],
            || true,
        )
        .await
    })
    .await;
    assert_eq!(outcome, Outcome::Sent);
}

#[tokio::test]
async fn an_edit_without_images_sends_its_words_as_they_are() {
    let expected = vec![(
        Ask::EditLocalIssue {
            id: "an-id".into(),
            title: Some("Title".into()),
            body: Some("Words\n".into()),
        },
        Answer::Done,
    )];
    let outcome = through_gateway_with(expected, |remote, identity| async move {
        edit_issue(
            &remote,
            &identity,
            "an-id",
            "Title".into(),
            "Words\n".into(),
            &[],
            &[],
            || true,
        )
        .await
    })
    .await;
    assert_eq!(outcome, Outcome::Sent);
}

#[tokio::test]
async fn an_edit_the_work_machine_refuses_says_why() {
    let why = "Only an open issue can be edited".to_string();
    let expected = vec![(
        Ask::EditLocalIssue {
            id: "an-id".into(),
            title: Some("Title".into()),
            body: Some(String::new()),
        },
        Answer::Failed { text: why.clone() },
    )];
    let outcome = through_gateway_with(expected, |remote, identity| async move {
        edit_issue(
            &remote,
            &identity,
            "an-id",
            "Title".into(),
            String::new(),
            &[],
            &[],
            || true,
        )
        .await
    })
    .await;
    assert_eq!(outcome, Outcome::Refused { why });
}

#[tokio::test]
async fn an_issue_is_taken_off_or_put_back_by_the_work_host_s_ask() {
    use super::images::through_gateway_at;
    for hidden in [true, false] {
        let expected = vec![(
            Ask::HideLocalIssue {
                id: "an-id".into(),
                hidden,
            },
            Answer::Done,
        )];
        let outcome = through_gateway_at(ISSUE_HIDE, expected, |remote, identity| async move {
            hide_issue(&remote, &identity, "an-id", hidden, || true).await
        })
        .await;
        assert_eq!(outcome, Outcome::Sent);
    }
}

#[tokio::test]
async fn a_work_host_that_cannot_take_an_issue_off_is_not_asked() {
    use super::images::through_gateway_at;
    let outcome = through_gateway_at(QUEUE_NOW, Vec::new(), |remote, identity| async move {
        hide_issue(&remote, &identity, "an-id", true, || true).await
    })
    .await;
    assert!(matches!(outcome, Outcome::NotSent { .. }), "{outcome:?}");
}

#[tokio::test]
async fn taking_an_issue_off_the_work_machine_refuses_says_why() {
    use super::images::through_gateway_at;
    let why = "The issue cannot be taken off the lists while it is active or absent".to_string();
    let expected = vec![(
        Ask::HideLocalIssue {
            id: "an-id".into(),
            hidden: true,
        },
        Answer::Failed { text: why.clone() },
    )];
    let outcome = through_gateway_at(ISSUE_HIDE, expected, |remote, identity| async move {
        hide_issue(&remote, &identity, "an-id", true, || true).await
    })
    .await;
    assert_eq!(outcome, Outcome::Refused { why });
}

#[tokio::test]
async fn an_issue_is_moved_to_the_state_chosen_by_the_work_host_s_own_ask() {
    use super::images::through_gateway_at;
    let cases = [
        (IssueMove::Done, Ask::DoneLocalIssue { id: "an-id".into() }),
        (
            IssueMove::Close,
            Ask::CloseLocalIssue { id: "an-id".into() },
        ),
        (
            IssueMove::Reopen,
            Ask::ReopenLocalIssue { id: "an-id".into() },
        ),
        (
            IssueMove::Cancel,
            Ask::CancelLocalIssue { id: "an-id".into() },
        ),
    ];
    for (to, ask) in cases {
        let expected = vec![(ask, Answer::Done)];
        let outcome = through_gateway_at(ISSUE_DONE, expected, |remote, identity| async move {
            move_issue(&remote, &identity, "an-id", to, || true).await
        })
        .await;
        assert_eq!(outcome, Outcome::Sent, "{to:?}");
    }
}

#[tokio::test]
async fn a_work_host_that_cannot_mark_an_issue_done_is_not_asked_but_still_closes_one() {
    use super::images::through_gateway_at;
    let outcome = through_gateway_at(ISSUE_HIDE, Vec::new(), |remote, identity| async move {
        move_issue(&remote, &identity, "an-id", IssueMove::Done, || true).await
    })
    .await;
    assert!(matches!(outcome, Outcome::NotSent { .. }), "{outcome:?}");
    let expected = vec![(Ask::CloseLocalIssue { id: "an-id".into() }, Answer::Done)];
    let outcome = through_gateway_at(ISSUE_HIDE, expected, |remote, identity| async move {
        move_issue(&remote, &identity, "an-id", IssueMove::Close, || true).await
    })
    .await;
    assert_eq!(outcome, Outcome::Sent);
}

#[tokio::test]
async fn moving_an_issue_the_work_machine_refuses_says_why() {
    use super::images::through_gateway_at;
    let why = "The issue cannot be marked done in its current state".to_string();
    let expected = vec![(
        Ask::DoneLocalIssue { id: "an-id".into() },
        Answer::Failed { text: why.clone() },
    )];
    let outcome = through_gateway_at(ISSUE_DONE, expected, |remote, identity| async move {
        move_issue(&remote, &identity, "an-id", IssueMove::Done, || true).await
    })
    .await;
    assert_eq!(outcome, Outcome::Refused { why });
}

#[tokio::test]
async fn an_issue_is_given_a_priority_without_touching_what_it_follows() {
    for (priority, expected) in [
        (IssuePriority::High, Priority::High),
        (IssuePriority::Normal, Priority::Normal),
        (IssuePriority::Low, Priority::Low),
    ] {
        let asks = vec![(
            Ask::OrderLocalIssue {
                id: "an-id".into(),
                priority: Some(expected),
                after: None,
                expected_after: None,
            },
            Answer::Done,
        )];
        // The oldest work host the phone speaks to already knows the ask.
        let outcome = through_gateway_with(asks, |remote, identity| async move {
            order_issue(&remote, &identity, "an-id", priority, || true).await
        })
        .await;
        assert_eq!(outcome, Outcome::Sent, "{priority:?}");
    }
}

#[tokio::test]
async fn a_priority_the_work_machine_refuses_says_why() {
    use super::images::through_gateway_at;
    let why = "No such issue".to_string();
    let asks = vec![(
        Ask::OrderLocalIssue {
            id: "an-id".into(),
            priority: Some(Priority::Low),
            after: None,
            expected_after: None,
        },
        Answer::Failed { text: why.clone() },
    )];
    let outcome = through_gateway_at(QUEUE_NOW, asks, |remote, identity| async move {
        order_issue(&remote, &identity, "an-id", IssuePriority::Low, || true).await
    })
    .await;
    assert_eq!(outcome, Outcome::Refused { why });
}

#[tokio::test]
async fn a_priority_is_not_asked_once_the_view_it_was_chosen_in_has_changed() {
    use super::images::through_gateway_at;
    let outcome = through_gateway_at(QUEUE_NOW, Vec::new(), |remote, identity| async move {
        order_issue(&remote, &identity, "an-id", IssuePriority::High, || false).await
    })
    .await;
    assert!(matches!(outcome, Outcome::NotSent { .. }), "{outcome:?}");
}

fn follow_ask(after: &[&str], expected: &[&str]) -> Ask {
    let ids = |list: &[&str]| list.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    Ask::OrderLocalIssue {
        id: "an-id".into(),
        priority: None,
        after: Some(ids(after)),
        expected_after: Some(ids(expected)),
    }
}

async fn set(version: Version, asks: Vec<(Ask, Answer)>, after: &[&str], seen: &[&str]) -> Outcome {
    use super::images::through_gateway_at;
    let ids = |list: &[&str]| list.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    let (after, seen) = (ids(after), ids(seen));
    through_gateway_at(version, asks, |remote, identity| async move {
        set_predecessors(&remote, &identity, "an-id", after, seen, || true).await
    })
    .await
}

#[tokio::test]
async fn a_new_list_of_predecessors_is_sent_with_the_list_that_was_seen_and_no_priority() {
    let asks = vec![(follow_ask(&["x", "z"], &["x", "y"]), Answer::Done)];
    let outcome = set(ISSUE_AFTER_EDIT, asks, &["x", "z"], &["x", "y"]).await;
    assert_eq!(outcome, Outcome::Sent);
}

#[tokio::test]
async fn an_empty_list_is_sent_as_a_list_that_frees_the_issue() {
    let asks = vec![(follow_ask(&[], &["x"]), Answer::Done)];
    assert_eq!(
        set(ISSUE_AFTER_EDIT, asks, &[], &["x"]).await,
        Outcome::Sent
    );
    let asks = vec![(follow_ask(&["x"], &[]), Answer::Done)];
    assert_eq!(
        set(ISSUE_AFTER_EDIT, asks, &["x"], &[]).await,
        Outcome::Sent
    );
}

#[tokio::test]
async fn a_work_host_that_does_not_advertise_the_check_is_not_asked() {
    for version in [QUEUE_NOW, ISSUE_HIDE, tsumugi_protocol::BOT_CONNECTOR_LOGIN] {
        let outcome = set(version, Vec::new(), &["x"], &[]).await;
        let Outcome::NotSent { why } = outcome else {
            panic!("{version:?}: {outcome:?}");
        };
        assert!(why.contains("update it"), "{why}");
    }
}

#[tokio::test]
async fn a_list_changed_elsewhere_or_closing_a_cycle_is_refused_with_the_work_host_s_words() {
    for why in [
        "Issue #2 predecessors were changed elsewhere; reload and try again",
        "Issue #2 cannot follow #3: #3 already follows #2",
    ] {
        let asks = vec![(follow_ask(&["x"], &[]), Answer::Failed { text: why.into() })];
        let outcome = set(ISSUE_AFTER_EDIT, asks, &["x"], &[]).await;
        assert_eq!(outcome, Outcome::Refused { why: why.into() });
    }
}

#[tokio::test]
async fn a_save_the_work_host_did_not_confirm_is_not_reported_as_saved() {
    let asks = vec![(
        follow_ask(&["x"], &[]),
        Answer::Unconfirmed {
            text: "no word".into(),
        },
    )];
    let outcome = set(ISSUE_AFTER_EDIT, asks, &["x"], &[]).await;
    assert_eq!(
        outcome,
        Outcome::Unknown {
            why: "no word".into()
        }
    );
}

#[tokio::test]
async fn a_connection_lost_before_the_answer_leaves_the_save_unknown_not_sent() {
    use super::images::through_gateway_hanging_up_at;
    let asks = vec![(follow_ask(&["x"], &["y"]), Answer::Done)];
    let outcome =
        through_gateway_hanging_up_at(ISSUE_AFTER_EDIT, asks, |remote, identity| async move {
            let after = vec!["x".to_string()];
            let seen = vec!["y".to_string()];
            set_predecessors(&remote, &identity, "an-id", after, seen, || true).await
        })
        .await;
    assert!(matches!(outcome, Outcome::Unknown { .. }), "{outcome:?}");
}

#[tokio::test]
async fn predecessors_are_not_asked_once_the_view_they_were_edited_in_has_changed() {
    use super::images::through_gateway_at;
    let outcome = through_gateway_at(
        ISSUE_AFTER_EDIT,
        Vec::new(),
        |remote, identity| async move {
            set_predecessors(
                &remote,
                &identity,
                "an-id",
                vec!["x".into()],
                Vec::new(),
                || false,
            )
            .await
        },
    )
    .await;
    assert!(matches!(outcome, Outcome::NotSent { .. }), "{outcome:?}");
}
