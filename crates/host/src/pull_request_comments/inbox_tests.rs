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
        head: head(),
        viewer: viewer.map(|login| Account { id: None, login: login.into() }),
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
