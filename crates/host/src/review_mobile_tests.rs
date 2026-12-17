use super::*;
use tsumugi_model::repository::DiffKind;

#[test]
fn mobile_file_summaries_use_the_desktop_viewed_digest() {
    let line = |kind, text: &str| DiffLine {
        kind,
        text: text.into(),
    };
    let lines = [
        line(DiffKind::File, "src/メモ.rs"),
        line(DiffKind::Hunk, "@@ -1 +1 @@"),
        line(DiffKind::Removed, "-let a = 0;"),
        line(DiffKind::Added, "+let a = 1;"),
        line(DiffKind::File, "image.png"),
    ];
    let files = summarize(&lines, &[("src/メモ.rs".to_owned(), (18, 8))].into());
    assert_eq!(files[0].path, "src/メモ.rs");
    assert_eq!((files[0].added, files[0].removed), (18, 8));
    assert_eq!(files[0].digest, tsumugi_model::review::digest(&lines[..4]));
    assert_eq!(files[1].path, "image.png");
    assert_eq!((files[1].added, files[1].removed), (0, 0));
}

fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=a", "-c", "user.email=a@b"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// A clone whose `main` holds a commit the remote does not, and a worktree of
/// it with a commit of its own.
fn clone_ahead_with_a_worktree() -> (tempfile::TempDir, std::path::PathBuf, Worktree) {
    let dir = tempfile::tempdir().unwrap();
    let origin = dir.path().join("origin");
    std::fs::create_dir(&origin).unwrap();
    git_in(&origin, &["init", "-q", "-b", "main"]);
    std::fs::write(origin.join("a.txt"), "1\n").unwrap();
    git_in(&origin, &["add", "."]);
    git_in(&origin, &["commit", "-qm", "a"]);
    let clone = dir.path().join("clone");
    git_in(dir.path(), &["clone", "-q", "origin", "clone"]);
    std::fs::write(clone.join("unpushed.txt"), "u\n").unwrap();
    git_in(&clone, &["add", "."]);
    git_in(&clone, &["commit", "-qm", "unpushed"]);
    let work = dir.path().join("work");
    git_in(
        &clone,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "work",
            work.to_str().unwrap(),
            "main",
        ],
    );
    std::fs::write(work.join("mine.txt"), "m\n").unwrap();
    git_in(&work, &["add", "."]);
    git_in(&work, &["commit", "-qm", "mine"]);
    let made = Worktree {
        path: work,
        repo: clone.clone(),
        branch: Some("work".into()),
    };
    (dir, clone, made)
}

#[tokio::test]
async fn the_phone_reads_a_worktree_against_the_main_checkouts_branch_not_the_remotes_default() {
    let (_dir, clone, work) = clone_ahead_with_a_worktree();

    let read = scope(&work, ReviewRange::Worktree).await;

    assert_eq!(read.rev, Rev::Base(git_in(&clone, &["rev-parse", "main"])));
    let files = files(&read).await.unwrap();
    assert_eq!(
        files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
        ["mine.txt"]
    );
}

#[tokio::test]
async fn the_phone_reads_the_base_the_user_chose_before_any_other() {
    let (_dir, clone, work) = clone_ahead_with_a_worktree();
    git_in(
        &clone,
        &["config", "branch.work.tsumugiBase", "origin/main"],
    );

    let read = scope(&work, ReviewRange::Worktree).await;

    assert_eq!(
        read.rev,
        Rev::Base(git_in(&clone, &["rev-parse", "origin/main"]))
    );
}

#[tokio::test]
async fn the_phone_reads_the_main_checkout_as_its_uncommitted_changes_alone() {
    let (_dir, clone, _work) = clone_ahead_with_a_worktree();
    let main = Worktree {
        path: clone.clone(),
        repo: clone,
        branch: Some("main".into()),
    };

    assert_eq!(
        scope(&main, ReviewRange::Worktree).await.rev,
        Rev::WorkingCopy
    );
}

#[tokio::test]
async fn the_phone_reads_a_worktrees_uncommitted_changes_alone_and_still_says_what_it_is_against() {
    let (_dir, clone, work) = clone_ahead_with_a_worktree();
    std::fs::write(work.path.join("wip.txt"), "w\n").unwrap();

    let (whole, whole_base) = reading(&work, ReviewRange::Worktree).await;
    let (uncommitted, uncommitted_base) = reading(&work, ReviewRange::Uncommitted).await;

    assert_eq!(whole.rev, Rev::Base(git_in(&clone, &["rev-parse", "main"])));
    assert_eq!(uncommitted.rev, Rev::WorkingCopy);
    assert_eq!(uncommitted.worktree, whole.worktree);
    // The base is the worktree's own, so the phone can offer to go back.
    assert_eq!(whole_base.as_deref(), Some("main"));
    assert_eq!(uncommitted_base, whole_base);
    let paths = |files: Vec<Change>| files.into_iter().map(|c| c.path).collect::<Vec<_>>();
    let mut all = paths(files(&whole).await.unwrap());
    all.sort();
    assert_eq!(all, ["mine.txt", "wip.txt"]);
    assert_eq!(paths(files(&uncommitted).await.unwrap()), ["wip.txt"]);
}

#[tokio::test]
async fn a_read_of_one_range_is_refused_against_the_other_ranges_change() {
    let (_dir, _clone, work) = clone_ahead_with_a_worktree();
    let whole = scope(&work, ReviewRange::Worktree).await;
    let uncommitted = scope(&work, ReviewRange::Uncommitted).await;

    assert!(still(&work, &whole, ReviewRange::Worktree).await.is_ok());
    assert!(
        still(&work, &uncommitted, ReviewRange::Uncommitted)
            .await
            .is_ok()
    );
    assert!(
        still(&work, &uncommitted, ReviewRange::Worktree)
            .await
            .is_err()
    );
    assert!(
        still(&work, &whole, ReviewRange::Uncommitted)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_main_checkout_has_one_change_whichever_range_is_asked_for() {
    let (_dir, clone, _work) = clone_ahead_with_a_worktree();
    let main = Worktree {
        path: clone.clone(),
        repo: clone,
        branch: Some("main".into()),
    };

    let (whole, base) = reading(&main, ReviewRange::Worktree).await;
    let (uncommitted, _) = reading(&main, ReviewRange::Uncommitted).await;

    assert_eq!(whole, uncommitted);
    assert_eq!(base, None);
}
