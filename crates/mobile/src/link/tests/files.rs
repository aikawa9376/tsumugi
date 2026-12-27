use std::path::PathBuf;

use tsumugi_model::{NewLocalIssue, Priority};
use tsumugi_protocol::{ISSUE_DONE, KEEP_FILE, MAX_KEPT_FILE_BYTES};

use super::images::{through_gateway_at, through_gateway_with};
use super::*;
use crate::{OutgoingPrompt, PromptFile};

fn file(name: &str, bytes: &[u8]) -> PromptFile {
    PromptFile {
        name: name.into(),
        bytes: bytes.into(),
    }
}

fn keep(name: &str, data: &str, persist: bool, path: &str) -> (Ask, Answer) {
    (
        Ask::KeepFile {
            name: name.into(),
            data: data.into(),
            persist,
        },
        Answer::Kept {
            path: PathBuf::from(path),
        },
    )
}

fn prompt(text: &str, files: Vec<PromptFile>) -> OutgoingPrompt {
    OutgoingPrompt {
        generation: "work".into(),
        session: "the session".into(),
        agent: "codex".into(),
        wait: None,
        text: text.into(),
        images: Vec::new(),
        files,
    }
}

fn submitted(text: &str) -> (Ask, Answer) {
    (
        Ask::SubmitPrompt {
            session: "the session".into(),
            agent: Agent::Codex,
            text: text.into(),
            images: Vec::new(),
            wait: None,
        },
        Answer::Done,
    )
}

fn issue(body: &str) -> NewLocalIssue {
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
async fn files_are_kept_for_the_prompt_and_their_paths_end_the_message_one_to_a_line() {
    let expected = vec![
        keep("notes.md", "bm90ZXM=", false, "/kept/notes-1.md"),
        keep("data.csv", "YSxi", false, "/kept/data-2.csv"),
        submitted("Read these\n\n/kept/notes-1.md\n/kept/data-2.csv"),
    ];
    let outcome = through_gateway_at(KEEP_FILE, expected, |remote, identity| async move {
        let files = vec![file("notes.md", b"notes"), file("data.csv", b"a,b")];
        send_prompt(
            &remote,
            &identity,
            &prompt("Read these", files),
            Agent::Codex,
            || true,
        )
        .await
    })
    .await;
    assert_eq!(outcome, Outcome::Sent);
}

#[tokio::test]
async fn a_file_alone_is_a_message() {
    let expected = vec![
        keep("a.txt", "YQ==", false, "/kept/a.txt"),
        submitted("/kept/a.txt"),
    ];
    let outcome = through_gateway_at(KEEP_FILE, expected, |remote, identity| async move {
        send_prompt(
            &remote,
            &identity,
            &prompt("", vec![file("a.txt", b"a")]),
            Agent::Codex,
            || true,
        )
        .await
    })
    .await;
    assert_eq!(outcome, Outcome::Sent);
}

#[tokio::test]
async fn a_file_of_exactly_the_limit_is_uploaded_and_one_byte_more_is_not() {
    let limit = MAX_KEPT_FILE_BYTES as usize;
    let expected = vec![
        (
            Ask::KeepFile {
                name: "big.bin".into(),
                data: "eHh4".repeat(limit / 3),
                persist: false,
            },
            Answer::Kept {
                path: "/kept/big.bin".into(),
            },
        ),
        submitted("/kept/big.bin"),
    ];
    let outcome = through_gateway_at(KEEP_FILE, expected, |remote, identity| async move {
        send_prompt(
            &remote,
            &identity,
            &prompt("", vec![file("big.bin", &vec![b'x'; limit])]),
            Agent::Codex,
            || true,
        )
        .await
    })
    .await;
    assert_eq!(outcome, Outcome::Sent);

    // Nothing is uploaded, not even the small file before it.
    let outcome = through_gateway_at(KEEP_FILE, Vec::new(), |remote, identity| async move {
        let files = vec![
            file("small.txt", b"s"),
            file("huge.bin", &vec![0; limit + 1]),
        ];
        send_prompt(&remote, &identity, &prompt("", files), Agent::Codex, || {
            true
        })
        .await
    })
    .await;
    let Outcome::NotSent { why } = outcome else {
        panic!("a file over the limit must not be sent")
    };
    assert!(why.contains("huge.bin") && why.contains("750 KiB"), "{why}");
}

#[tokio::test]
async fn a_work_host_before_the_file_ask_is_not_sent_one_and_is_told_to_update() {
    let outcome = through_gateway_at(ISSUE_DONE, Vec::new(), |remote, identity| async move {
        send_prompt(
            &remote,
            &identity,
            &prompt("", vec![file("a.txt", b"a")]),
            Agent::Codex,
            || true,
        )
        .await
    })
    .await;
    assert_eq!(
        outcome,
        Outcome::NotSent {
            why: "Update the work machine to attach files".into()
        }
    );
}

#[tokio::test]
async fn a_refused_file_upload_leaves_the_prompt_unsent() {
    let why = "The file could not be saved".to_string();
    let expected = vec![(
        Ask::KeepFile {
            name: "a.txt".into(),
            data: "YQ==".into(),
            persist: false,
        },
        Answer::Failed { text: why.clone() },
    )];
    let outcome = through_gateway_at(KEEP_FILE, expected, |remote, identity| async move {
        send_prompt(
            &remote,
            &identity,
            &prompt("hi", vec![file("a.txt", b"a")]),
            Agent::Codex,
            || true,
        )
        .await
    })
    .await;
    assert_eq!(outcome, Outcome::NotSent { why });
}

#[tokio::test]
async fn an_issue_keeps_its_files_to_outlast_it_and_names_them_after_the_images() {
    let images = [crate::PromptImage {
        mime: "image/png".into(),
        bytes: b"png".into(),
    }];
    let expected = vec![
        (
            Ask::KeepAttachment {
                mime: "image/png".into(),
                data: "cG5n".into(),
            },
            Answer::Kept {
                path: "/kept/shot.png".into(),
            },
        ),
        keep("spec.pdf", "cGRm", true, "/kept/spec.pdf"),
        (
            Ask::CreateLocalIssue(issue("Please fix\n\n/kept/shot.png\n/kept/spec.pdf")),
            Answer::Done,
        ),
    ];
    let outcome = through_gateway_at(KEEP_FILE, expected, |remote, identity| async move {
        create_issue(
            &remote,
            &identity,
            issue("Please fix"),
            &images,
            &[file("spec.pdf", b"pdf")],
            || true,
        )
        .await
    })
    .await;
    assert_eq!(outcome, Outcome::Sent);
}

#[tokio::test]
async fn an_edited_issue_names_its_files_below_its_words() {
    let expected = vec![
        keep("log.txt", "bG9n", true, "/kept/log.txt"),
        (
            Ask::EditLocalIssue {
                id: "an-id".into(),
                title: Some("Title".into()),
                body: Some("Words\n\n/kept/log.txt".into()),
            },
            Answer::Done,
        ),
    ];
    let outcome = through_gateway_at(KEEP_FILE, expected, |remote, identity| async move {
        edit_issue(
            &remote,
            &identity,
            "an-id",
            "Title".into(),
            "Words".into(),
            &[],
            &[file("log.txt", b"log")],
            || true,
        )
        .await
    })
    .await;
    assert_eq!(outcome, Outcome::Sent);
}

#[tokio::test]
async fn a_failed_file_upload_saves_no_issue() {
    let why = "The file could not be saved".to_string();
    let expected = vec![(
        Ask::KeepFile {
            name: "a.txt".into(),
            data: "YQ==".into(),
            persist: true,
        },
        Answer::Failed { text: why.clone() },
    )];
    let outcome = through_gateway_at(KEEP_FILE, expected, |remote, identity| async move {
        create_issue(
            &remote,
            &identity,
            issue("Please fix"),
            &[],
            &[file("a.txt", b"a")],
            || true,
        )
        .await
    })
    .await;
    assert_eq!(outcome, Outcome::NotSent { why });
}

#[tokio::test]
async fn an_issue_for_an_old_work_host_with_a_file_saves_nothing() {
    let outcome = through_gateway_with(Vec::new(), |remote, identity| async move {
        create_issue(
            &remote,
            &identity,
            issue("Please fix"),
            &[],
            &[file("a.txt", b"a")],
            || true,
        )
        .await
    })
    .await;
    assert_eq!(
        outcome,
        Outcome::NotSent {
            why: "Update the work machine to attach files".into()
        }
    );
}
