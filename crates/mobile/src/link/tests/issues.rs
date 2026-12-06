use std::path::PathBuf;

use tsumugi_model::{NewLocalIssue, Priority};

use super::images::through_gateway_with;
use super::*;
use crate::PromptImage;

fn photo(mime: &str, bytes: &[u8]) -> PromptImage {
    PromptImage {
        mime: mime.into(),
        bytes: bytes.into(),
    }
}

fn keep(mime: &str, data: &str, path: &str) -> (Ask, Answer) {
    (
        Ask::KeepImage {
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
        create_issue(&remote, &identity, new_issue("Please fix"), &images, || {
            true
        })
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
        Ask::KeepImage {
            mime: "image/jpeg".into(),
            data: "anBn".into(),
        },
        Answer::Failed { text: why.clone() },
    )];
    let outcome = through_gateway_with(expected, |remote, identity| async move {
        create_issue(&remote, &identity, new_issue("Please fix"), &images, || {
            true
        })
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
            || true,
        )
        .await
    })
    .await;
    assert_eq!(outcome, Outcome::Refused { why });
}
