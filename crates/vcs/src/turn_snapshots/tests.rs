use super::*;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn repository() -> tempfile::TempDir {
    let dir = crate::testing::outside_repository();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("tracked"), "initial\n").unwrap();
    std::fs::write(dir.path().join(".gitignore"), "*.cache\n").unwrap();
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-qm", "Initial"]);
    dir
}

#[tokio::test]
async fn a_turn_snapshot_keeps_the_worktree_files_and_leaves_git_state_alone() {
    let repo = repository();
    let dir = repo.path();
    let snapshots = TurnSnapshots::new(dir, SessionId::new());
    snapshots.prepare().await.unwrap();
    std::fs::write(dir.join("tracked"), "staged\n").unwrap();
    std::fs::write(dir.join("tracked.cache"), "forced\n").unwrap();
    git(dir, &["add", "-f", "tracked", "tracked.cache"]);
    std::fs::write(dir.join("tracked"), "unstaged\n").unwrap();
    std::fs::write(dir.join("new"), "untracked\n").unwrap();
    std::fs::write(dir.join("ignored.cache"), "ignored\n").unwrap();
    let index = std::fs::read(dir.join(".git/index")).unwrap();
    let head = git(dir, &["rev-parse", "HEAD"]);
    let stash = git(dir, &["stash", "list"]);

    let shot = snapshots.capture().await.unwrap().unwrap();
    assert_eq!(
        git(dir, &["ls-tree", "--name-only", &shot.commit]),
        ".gitignore\nnew\ntracked\ntracked.cache\n"
    );
    assert_eq!(
        git(dir, &["show", &format!("{}:tracked", shot.commit)]),
        "unstaged\n"
    );
    assert_eq!(std::fs::read(dir.join(".git/index")).unwrap(), index);
    assert_eq!(git(dir, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(dir, &["stash", "list"]), stash);
}

#[tokio::test]
async fn unchanged_turns_are_skipped_and_two_points_can_be_compared() {
    let repo = repository();
    let dir = repo.path();
    std::fs::write(dir.join("tracked"), "before the session\n").unwrap();
    let snapshots = TurnSnapshots::new(dir, SessionId::new());
    snapshots.prepare().await.unwrap();
    assert!(snapshots.capture().await.unwrap().is_none());
    assert!(snapshots.list().await.unwrap().is_empty());
    std::fs::write(dir.join("tracked"), "first turn\n").unwrap();
    snapshots.capture().await.unwrap().unwrap();
    git(dir, &["commit", "-qam", "Commit without a new file change"]);
    assert!(snapshots.capture().await.unwrap().is_none());
    std::fs::remove_file(dir.join("tracked")).unwrap();
    snapshots.capture().await.unwrap().unwrap();

    let list = snapshots.list().await.unwrap();
    assert_eq!(
        list.iter()
            .map(|shot| (shot.number, shot.kind))
            .collect::<Vec<_>>(),
        [(0, Kind::Start), (1, Kind::Turn), (2, Kind::Turn)]
    );
    let diff = git(dir, &["diff", &list[0].commit, &list[2].commit, "--"]);
    assert!(diff.contains("-before the session"));
    assert!(!diff.contains("first turn"));
}

#[tokio::test]
async fn a_rewind_keeps_an_undo_point_and_can_restore_it() {
    let repo = repository();
    let dir = repo.path();
    let snapshots = TurnSnapshots::new(dir, SessionId::new());
    snapshots.prepare().await.unwrap();
    std::fs::write(dir.join("tracked"), "first turn\n").unwrap();
    std::fs::write(dir.join("new"), "first turn file\n").unwrap();
    let first = snapshots.capture().await.unwrap().unwrap();
    std::fs::write(dir.join("tracked"), "staged\n").unwrap();
    git(dir, &["add", "tracked"]);
    std::fs::remove_file(dir.join("new")).unwrap();
    std::fs::write(dir.join("later"), "current work\n").unwrap();
    std::fs::write(dir.join("ignored.cache"), "keep\n").unwrap();
    let index = std::fs::read(dir.join(".git/index")).unwrap();
    let head = git(dir, &["rev-parse", "HEAD"]);

    snapshots
        .rewind(first.number, std::future::ready(Ok(())))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("tracked")).unwrap(),
        "first turn\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("new")).unwrap(),
        "first turn file\n"
    );
    assert!(!dir.join("later").exists());
    assert_eq!(
        std::fs::read_to_string(dir.join("ignored.cache")).unwrap(),
        "keep\n"
    );
    assert!(snapshots.capture().await.unwrap().is_none());

    let undo = snapshots.list().await.unwrap().pop().unwrap();
    assert_eq!(undo.kind, Kind::BeforeRewind);
    snapshots
        .rewind(undo.number, std::future::ready(Ok(())))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("tracked")).unwrap(),
        "staged\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("later")).unwrap(),
        "current work\n"
    );
    assert!(!dir.join("new").exists());
    assert_eq!(std::fs::read(dir.join(".git/index")).unwrap(), index);
    assert_eq!(git(dir, &["rev-parse", "HEAD"]), head);
}

#[tokio::test]
async fn a_rewind_refuses_to_overwrite_ignored_files() {
    let repo = repository();
    let dir = repo.path();
    let snapshots = TurnSnapshots::new(dir, SessionId::new());
    snapshots.prepare().await.unwrap();
    std::fs::write(dir.join("a"), "before\n").unwrap();
    std::fs::write(dir.join("blocked"), "before\n").unwrap();
    let first = snapshots.capture().await.unwrap().unwrap();
    std::fs::write(dir.join("a"), "after\n").unwrap();
    std::fs::write(dir.join(".gitignore"), "*.cache\nblocked\n").unwrap();
    std::fs::write(dir.join("blocked"), "ignored\n").unwrap();

    assert!(
        snapshots
            .rewind(first.number, std::future::ready(Ok(())))
            .await
            .is_err()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("blocked")).unwrap(),
        "ignored\n"
    );
    assert_eq!(std::fs::read_to_string(dir.join("a")).unwrap(), "after\n");
}

#[tokio::test]
async fn turn_snapshot_refs_are_private_to_the_worktree_and_can_be_retired() {
    let repo = repository();
    let dir = repo.path();
    let elsewhere = crate::testing::outside_repository();
    let linked = elsewhere.path().join("linked");
    git(
        dir,
        &["worktree", "add", "-qb", "linked", linked.to_str().unwrap()],
    );
    let id = SessionId::new();
    let main = TurnSnapshots::new(dir, id);
    let other = TurnSnapshots::new(&linked, id);
    main.prepare().await.unwrap();
    other.prepare().await.unwrap();
    std::fs::write(dir.join("main-file"), "main\n").unwrap();
    std::fs::write(linked.join("linked-file"), "linked\n").unwrap();
    let one = main.capture().await.unwrap().unwrap();
    let two = other.capture().await.unwrap().unwrap();
    assert_ne!(one.commit, two.commit);
    assert_eq!(main.list().await.unwrap().last(), Some(&one));
    assert_eq!(other.list().await.unwrap().last(), Some(&two));

    let (_, git_dir) = location(&linked).await.unwrap();
    TurnSnapshots::retire_at(&git_dir, id).await.unwrap();
    assert!(other.list().await.unwrap().is_empty());
    assert_eq!(main.list().await.unwrap().last(), Some(&one));
    assert!(git(&linked, &["for-each-ref", REF_ROOT]).is_empty());
    std::fs::remove_file(linked.join("linked-file")).unwrap();
    std::fs::write(linked.join("tracked"), "second\n").unwrap();
    other.capture().await.unwrap().unwrap();
    git(
        dir,
        &["worktree", "remove", "--force", linked.to_str().unwrap()],
    );
    assert_eq!(main.list().await.unwrap().last(), Some(&one));
}
