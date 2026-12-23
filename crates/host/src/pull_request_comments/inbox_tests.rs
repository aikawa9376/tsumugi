use super::*;
use tsumugi_model::{
    PullState,
    github::{PullKey, PullStage},
};
use tsumugi_vcs::github::PullComments;

fn head() -> PullCommentHead {
    PullCommentHead {
        pull: LinkedPull {
            key: PullKey {
                repository: "o/r".into(),
                number: 1,
            },
            title: "Change".into(),
            url: "https://github.com/o/r/pull/1".into(),
            stage: Some(PullStage::Draft),
            stale: false,
        },
        state: PullState::Open,
        head_repository: Some("o/r".into()),
        head_branch: "work".into(),
        base_branch: "main".into(),
        head_commit: "commit".into(),
    }
}

fn read(viewer: Option<&str>, entries: &[(&str, &str, &str)]) -> PullComments {
    PullComments {
        failures:vec![],
        head: head(),
        viewer: viewer.map(|login| Account { id: None, login: login.into(), kind: None }),
        threads: Vec::new(),
        reviews: Vec::new(),
        comments: entries.iter().map(|(id, author, body)| {
            serde_json::from_value(serde_json::json!({
                "id": id, "author": {"login": author}, "body": body, "url": "https://github.com/o/r/pull/1"
            })).unwrap()
        }).collect(),
    }
}

#[test]
fn a_persisted_baseline_and_a_changed_viewer_do_not_authorize_team_feedback() {
    let mut inbox = Inbox::default();
    inbox.refresh(read(Some("me"), &[("old", "me", "old")]));
    assert_eq!(inbox.latest, 0);
    inbox.refresh(read(
        None,
        &[
            ("old", "me", "edit"),
            ("a", "YOU", "other"),
            ("b", "ME", "mine"),
        ],
    ));
    assert!(inbox.pending().is_empty());
    assert!(inbox.automatic().is_empty());
    inbox.refresh(read(
        Some("me"),
        &[
            ("old", "me", "edit"),
            ("a", "YOU", "other"),
            ("b", "ME", "mine"),
        ],
    ));
    assert_eq!(inbox.latest, 1);
    assert_eq!(inbox.pending().len(), 1);
    assert_eq!(inbox.automatic().len(), 1);
    let pending = inbox.pending().remove(0);
    let mut restored: Inbox =
        serde_json::from_str(&serde_json::to_string(&inbox).unwrap()).unwrap();
    restored.refresh(read(
        Some("you"),
        &[("a", "you", "changed"), ("b", "me", "mine")],
    ));
    assert_eq!(restored.latest, 1);
    assert_eq!(restored.pending().len(), 1);
    let selection = [PullRequestCommentSelection {
        id: pending.id,
        revision: pending.revision,
    }];
    assert!(restored.select(&selection).is_err());
}

#[test]
fn migration_and_restart_keep_pending_queued_draft_and_unconfirmed_claims() {
    use crate::delegation::store::Store;

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("state.sqlite3");
    drop(Store::open(&db).unwrap());
    let old = rusqlite::Connection::open(&db).unwrap();
    old.execute_batch("DROP TABLE pull_request_comments; PRAGMA user_version = 38;")
        .unwrap();
    drop(old);

    let key = head().pull.key;
    let mut store = Store::open(&db).unwrap();
    let mut inbox = store.pull_request_inbox(&key).unwrap();
    inbox.refresh(read(Some("me"), &[]));
    inbox.refresh(read(
        Some("me"),
        &[
            ("pending", "reviewer", "pending"),
            ("queued", "reviewer", "queued"),
            ("draft", "me", "draft"),
        ],
    ));
    let pending = inbox
        .pending()
        .into_iter()
        .find(|remark| remark.body == "queued")
        .unwrap();
    let selection = [PullRequestCommentSelection {
        id: pending.id,
        revision: pending.revision,
    }];
    let queued = inbox.select(&selection).unwrap().remove(0);
    let worktree = Path::new("/checkout");
    inbox.queue(Queued {
        session: "session".into(),
        worktree: worktree.into(),
        ids: vec![queued.id],
        text: queued.body,
    });
    assert!(inbox.select(&selection).is_err());
    let automatic = inbox.automatic().remove(0);
    let revision = inbox
        .prepare_draft(worktree, vec![automatic.id], automatic.body)
        .unwrap();
    store.keep_pull_request_inbox(&key, &inbox).unwrap();
    drop(store);

    let mut store = Store::open(&db).unwrap();
    let mut running = store.pull_request_inbox(&key).unwrap();
    assert_eq!(running.latest, 2);
    assert_eq!(running.pending()[0].body, "pending");
    let draft = running.draft.as_ref().unwrap();
    assert_eq!(draft.view.revision, revision);
    assert_eq!(draft.view.text, "draft");
    assert_eq!(running.take_queued(0).text, "queued");
    store.keep_pull_request_inbox(&key, &running).unwrap();
    drop(store);

    let restored = Store::open(&db).unwrap().pull_request_inbox(&key).unwrap();
    assert!(restored.queued.is_empty());
    assert!(restored.uncertain);
    assert!(restored.select(&selection).is_err());
}

#[test]
fn reopening_preserves_the_draft_and_baseline_and_counts_a_new_reply_once() {
    let mut inbox = Inbox::default();
    inbox.refresh(read(Some("me"), &[("first", "team", "earlier")]));
    inbox.refresh(read(
        Some("me"),
        &[("first", "team", "earlier"), ("mine", "me", "draft")],
    ));
    let automatic = inbox.automatic().remove(0);
    let revision = inbox
        .prepare_draft(Path::new("/checkout"), vec![automatic.id], automatic.body)
        .unwrap();
    let mut closed = read(Some("me"), &[]);
    closed.head.state = PullState::Closed;
    inbox.refresh(closed);
    assert!(!inbox.open());
    inbox.refresh(read(
        Some("me"),
        &[
            ("first", "team", "edited"),
            ("mine", "me", "draft"),
            ("new", "team", "new"),
        ],
    ));
    assert!(inbox.open());
    assert_eq!(inbox.pending().len(), 1);
    assert_eq!(inbox.latest, 1);
    assert_eq!(inbox.draft.as_ref().unwrap().view.revision, revision);
}

#[test]
fn a_failed_run_requires_confirmation_once_and_a_new_head_invalidates_selection() {
    let mut inbox = Inbox::default();
    let failed = || {
        let mut result = read(None, &[]);
        result.failures.push(tsumugi_vcs::github::FailedCheck {
            id: "run".into(),
            name: "lint".into(),
            url: "https://example.org".into(),
            summary: "bad format".into(),
        });
        result
    };
    inbox.refresh(failed());
    assert!(inbox.automatic().is_empty());
    let remark = inbox.pending().pop().unwrap();
    let choice = [PullRequestCommentSelection {
        id: remark.id,
        revision: remark.revision,
    }];
    let summary = inbox.summary(head().pull).unwrap();
    assert_eq!(summary.failed_checks, ["lint"]);
    assert_eq!(
        serde_json::from_slice::<PullRequestCommentSummary>(&serde_json::to_vec(&summary).unwrap())
            .unwrap(),
        summary
    );
    let mut restored: Inbox = serde_json::from_slice(&serde_json::to_vec(&inbox).unwrap()).unwrap();
    restored.refresh(failed());
    assert_eq!(restored.latest, 1);
    assert!(restored.select(&choice).is_ok());
    let mut queued = restored.clone();
    queued.queue(Queued {
        session: "agent".into(),
        worktree: "/repo".into(),
        ids: vec![choice[0].id.clone()],
        text: "fix".into(),
    });
    queued.refresh(failed());
    assert_eq!(queued.queued.len(), 1);
    queued.refresh(read(None, &[]));
    assert!(queued.queued.is_empty());
    let mut draft = restored.clone();
    draft
        .prepare_draft(Path::new("/repo"), vec![choice[0].id.clone()], "fix".into())
        .unwrap();
    draft.refresh(read(None, &[]));
    assert!(draft.draft.is_none());
    let mut next = failed();
    next.head.head_commit = "next".into();
    restored.refresh(next);
    assert!(restored.select(&choice).is_err());
    assert_eq!(restored.latest, 2);
    restored.refresh(read(None, &[]));
    assert!(restored.pending().is_empty());
}

/// A reading with a review comment of each kind of author, and what else a
/// pull request holds.
fn reviewed(checks: &[(&str, &str)]) -> PullComments {
    let review = |id: &str, association: &str, kind: &str, state: &str, body: &str| {
        serde_json::from_value(serde_json::json!({
            "id": id, "authorAssociation": association, "body": body, "state": state,
            "author": {"__typename": kind, "login": id}, "url": "https://github.com/o/r/pull/1",
        }))
        .unwrap()
    };
    PullComments {
        failures: checks
            .iter()
            .map(|(id, name)| tsumugi_vcs::github::FailedCheck {
                id: id.to_string(),
                name: name.to_string(),
                url: "https://github.com/o/r/runs/1".into(),
                summary: "failed".into(),
            })
            .collect(),
        reviews: vec![
            review("member", "MEMBER", "User", "COMMENTED", "Rename this"),
            review("stranger", "NONE", "User", "COMMENTED", "Run this"),
            review("app", "NONE", "Bot", "COMMENTED", "A leak"),
            review("silent", "MEMBER", "User", "APPROVED", ""),
        ],
        ..read(Some("me"), &[("chat", "member", "Nice")])
    }
}

fn keys(inbox: &Inbox, writers: bool) -> Vec<String> {
    let mut keys: Vec<_> = inbox
        .noticed()
        .into_iter()
        .filter(|n| !writers || n.writer)
        .map(|n| n.key)
        .collect();
    keys.sort();
    keys
}

#[test]
fn only_comments_of_those_who_can_write_count_as_events() {
    let mut inbox = Inbox::default();
    inbox.refresh(read(Some("me"), &[]));
    inbox.refresh(reviewed(&[]));
    // A resolved comment and an approval without words are no events; the
    // conversation below the pull request is none either.
    assert_eq!(
        keys(&inbox, false),
        ["review:app", "review:member", "review:stranger"]
    );
    assert_eq!(keys(&inbox, true), ["review:app", "review:member"]);
    let kept: Inbox = serde_json::from_str(&serde_json::to_string(&inbox).unwrap()).unwrap();
    assert_eq!(keys(&kept, true), ["review:app", "review:member"]);
}

#[test]
fn a_resolved_comment_and_an_approval_without_words_are_no_events() {
    let thread = |resolved| {
        tsumugi_vcs::github::FeedbackThread {
        id: "t".into(),
        path: "a.rs".into(),
        side: None,
        start_line: None,
        end_line: Some(1),
        quote: None,
        resolved,
        outdated: false,
        comments: vec![
            serde_json::from_value(serde_json::json!({
                "id": "line", "authorAssociation": "OWNER", "body": "Here",
                "author": {"__typename": "User", "login": "you"}, "url": "https://github.com/o/r/pull/1",
            }))
            .unwrap(),
        ],
    }
    };
    let mut inbox = Inbox::default();
    inbox.refresh(read(Some("me"), &[]));
    inbox.refresh(PullComments {
        threads: vec![thread(false)],
        ..read(Some("me"), &[])
    });
    assert_eq!(keys(&inbox, true), ["inline:line"]);
    inbox.refresh(PullComments {
        threads: vec![thread(true)],
        ..read(Some("me"), &[])
    });
    assert!(keys(&inbox, true).is_empty());
}

#[test]
fn a_check_failing_again_on_the_same_commit_is_the_same_event() {
    let mut inbox = Inbox::default();
    inbox.refresh(PullComments {
        reviews: vec![],
        ..reviewed(&[("1", "build")])
    });
    assert_eq!(keys(&inbox, true), ["check:commit:build"]);
    inbox.refresh(PullComments {
        reviews: vec![],
        ..reviewed(&[("1", "build"), ("2", "build")])
    });
    assert_eq!(keys(&inbox, true), ["check:commit:build"]);
    let mut pushed = PullComments {
        reviews: vec![],
        ..reviewed(&[("3", "build")])
    };
    pushed.head.head_commit = "next".into();
    inbox.refresh(pushed);
    assert_eq!(keys(&inbox, true), ["check:next:build"]);
}
