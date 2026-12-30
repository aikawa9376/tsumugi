use std::process::Command;

use tsumugi_model::LocalIssueState;

use super::*;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn issue(id: &str, dir: &Path, state: LocalIssueState) -> LocalIssue {
    LocalIssue {
        times: Default::default(),
        hidden: false,
        id: id.into(),
        number: 0,
        dir: dir.into(),
        title: id.into(),
        body: String::new(),
        state,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        project: Some("p".into()),
        members: Vec::new(),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
        requester: None,
    }
}

/// A repository at `<dir>/api` on `main` with one commit, and the folder
/// tasks are kept in.
fn repository(dir: &Path) -> (PathBuf, PathBuf) {
    let dir = std::fs::canonicalize(dir).unwrap();
    let primary = dir.join("api");
    std::fs::create_dir(&primary).unwrap();
    git(&primary, &["init", "-q", "-b", "main"]);
    commit(&primary, "a.txt");
    let root = dir.join("projects");
    std::fs::create_dir(&root).unwrap();
    (primary, root)
}

fn commit(dir: &Path, file: &str) {
    std::fs::write(dir.join(file), file).unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", file]);
}

/// The folder of the task `id` of the project `p` under `root`.
fn folder(root: &Path, id: &str) -> PathBuf {
    let folder = root.join("p/tasks").join(id);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// A worktree of `primary` in `folder` on a branch of the task's own.
async fn worktree(primary: &Path, folder: &Path, id: &str) -> PathBuf {
    let path = folder.join("api");
    tsumugi_vcs::worktree::create_at(primary, &path, &format!("tsumugi/{id}"), None)
        .await
        .unwrap();
    path
}

fn branches(primary: &Path) -> String {
    git(primary, &["branch", "--format=%(refname:short)"])
}

#[test]
fn the_folders_of_every_project_s_tasks_are_found_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let one = folder(root, "one");
    let two = folder(root, "two");
    std::fs::create_dir_all(root.join("p/bots/b")).unwrap();
    std::fs::write(root.join("p/tasks/stray"), "").unwrap();

    assert_eq!(task_folders(root), [one, two]);
    assert!(task_folders(&root.join("missing")).is_empty());
}

#[test]
fn a_folder_is_kept_for_a_task_that_is_not_over_and_let_go_by_one_that_is() {
    let dir = tempfile::tempdir().unwrap();
    let folder = folder(dir.path(), "t");
    for (state, kept) in [
        (LocalIssueState::Open, true),
        (LocalIssueState::Queued, true),
        (LocalIssueState::Starting, true),
        (LocalIssueState::Running, true),
        (LocalIssueState::Waiting, true),
        (LocalIssueState::Done, false),
        (LocalIssueState::Closed, false),
        (LocalIssueState::Failed, false),
        (LocalIssueState::Cancelled, false),
    ] {
        let issues = [issue("t", &folder, state)];
        assert_eq!(not_over(&folder, &issues).is_some(), kept, "{state:?}");
    }
}

#[test]
fn a_folder_of_a_task_that_no_longer_exists_is_kept_by_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let folder = folder(dir.path(), "gone");
    let other = issue(
        "other",
        &dir.path().join("p/tasks/other"),
        LocalIssueState::Running,
    );

    assert!(not_over(&folder, &[other]).is_none());
}

#[test]
fn an_issue_not_over_whose_directory_is_in_a_folder_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = folder(dir.path(), "gone");
    let inner = folder.join("api");
    std::fs::create_dir(&inner).unwrap();
    let issues = [issue("plain", &inner, LocalIssueState::Open)];

    assert_eq!(
        not_over(&folder, &issues).map(|i| i.id.as_str()),
        Some("plain")
    );
}

#[test]
fn a_folder_a_session_works_in_is_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let folder = folder(dir.path(), "t");
    let inner = folder.join("api/src");
    std::fs::create_dir_all(&inner).unwrap();

    assert!(in_use(&folder, &[inner]));
    assert!(in_use(&folder, std::slice::from_ref(&folder)));
    assert!(!in_use(&folder, &[dir.path().to_path_buf()]));
}

#[test]
fn the_repositories_in_a_folder_are_found_without_looking_into_them() {
    let dir = tempfile::tempdir().unwrap();
    let folder = folder(dir.path(), "t");
    std::fs::create_dir_all(folder.join("api/.git")).unwrap();
    std::fs::create_dir_all(folder.join("api/nested/.git")).unwrap();
    std::fs::create_dir_all(folder.join("deep/web")).unwrap();
    std::fs::write(folder.join("deep/web/.git"), "gitdir: /nowhere").unwrap();
    std::fs::create_dir_all(folder.join(".claude")).unwrap();

    assert_eq!(
        repositories(&folder),
        [folder.join("api"), folder.join("deep/web")]
    );
}

#[tokio::test]
async fn an_ended_task_s_folder_with_its_merged_worktree_goes_and_the_worktree_through_git() {
    let dir = tempfile::tempdir().unwrap();
    let (primary, root) = repository(dir.path());
    let folder = folder(&root, "t");
    worktree(&primary, &folder, "t").await;
    std::fs::create_dir_all(folder.join(".claude")).unwrap();
    let issues = [issue("t", &folder, LocalIssueState::Done)];

    let swept = sweep(&root, &issues, &[], true).await;

    assert_eq!(swept.len(), 1);
    assert!(swept[0].removed, "{:?}", swept[0].stays);
    assert!(!folder.exists());
    assert_eq!(
        git(&primary, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        1
    );
    assert_eq!(branches(&primary), "main");
}

#[tokio::test]
async fn an_orphan_folder_with_nothing_in_it_goes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let folder = folder(&root, "gone");
    std::fs::write(folder.join("496064"), "").unwrap();

    let swept = sweep(&root, &[], &[], true).await;

    assert!(swept[0].removed);
    assert!(!folder.exists());
}

#[tokio::test]
async fn a_worktree_with_changes_keeps_its_folder_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let (primary, root) = repository(dir.path());
    let folder = folder(&root, "gone");
    let path = worktree(&primary, &folder, "gone").await;
    std::fs::write(path.join("b.txt"), "b").unwrap();

    let swept = sweep(&root, &[], &[], true).await;

    assert!(!swept[0].removed);
    assert!(
        matches!(&swept[0].stays[..], [Stays::Worktree { path: p, kept }]
        if *p == path && kept == &["1 changed files"])
    );
    assert!(path.join("b.txt").exists());
}

#[tokio::test]
async fn a_worktree_with_unmerged_commits_keeps_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (primary, root) = repository(dir.path());
    let folder = folder(&root, "t");
    let path = worktree(&primary, &folder, "t").await;
    commit(&path, "b.txt");
    let issues = [issue("t", &folder, LocalIssueState::Failed)];

    let swept = sweep(&root, &issues, &[], true).await;

    assert!(!swept[0].removed);
    assert!(matches!(&swept[0].stays[..], [Stays::Worktree { kept, .. }]
        if kept == &["1 commits not in the main checkout"]));
    assert!(path.exists());
    assert!(branches(&primary).contains("tsumugi/t"));
}

#[tokio::test]
async fn a_repository_that_is_no_listed_worktree_keeps_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let folder = folder(&root, "gone");
    let clone = folder.join("own");
    std::fs::create_dir(&clone).unwrap();
    git(&clone, &["init", "-q", "-b", "main"]);
    let broken = folder.join("broken");
    std::fs::create_dir(&broken).unwrap();
    std::fs::write(broken.join(".git"), "gitdir: /nowhere/worktrees/broken").unwrap();

    let swept = sweep(&root, &[], &[], true).await;

    assert!(!swept[0].removed);
    assert_eq!(
        swept[0].stays,
        [
            Stays::Unknown { path: broken },
            Stays::Unknown { path: clone }
        ]
    );
}

#[tokio::test]
async fn the_folder_of_a_task_not_over_or_in_use_is_left_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let (primary, root) = repository(dir.path());
    let live = folder(&root, "live");
    worktree(&primary, &live, "live").await;
    let used = folder(&root, "used");
    let issues = [issue("live", &live, LocalIssueState::Waiting)];

    let swept = sweep(&root, &issues, std::slice::from_ref(&used), true).await;

    assert_eq!(
        swept[0].stays,
        [Stays::TaskNotOver {
            task: "live".into()
        }]
    );
    assert_eq!(swept[1].stays, [Stays::InUse]);
    assert!(live.join("api").exists() && used.exists());
}

#[tokio::test]
async fn a_sweep_not_asked_to_remove_only_tells() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let folder = folder(&root, "gone");

    let swept = sweep(&root, &[], &[], false).await;

    assert!(swept[0].removable() && !swept[0].removed);
    assert!(folder.exists());
    assert_eq!(told(&swept)["removable"], serde_json::json!([folder]));
}
