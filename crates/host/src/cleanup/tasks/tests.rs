use std::process::Command;

use tsumugi_model::LocalIssueState;
use tsumugi_model::project::TaskMember;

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

fn issue(id: &str, dir: &Path, state: LocalIssueState, project: Option<&str>) -> LocalIssue {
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
        project: project.map(Into::into),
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
    std::fs::write(primary.join("a.txt"), "a").unwrap();
    git(&primary, &["add", "."]);
    git(&primary, &["commit", "-q", "-m", "first"]);
    (primary, dir.join("projects"))
}

/// The task `id` of the project `p`, with a worktree of `primary` in its
/// folder under `tasks` on a branch of its own.
async fn task(primary: &Path, tasks: &Path, id: &str, state: LocalIssueState) -> LocalIssue {
    let folder = tasks.join("p/tasks").join(id);
    let path = folder.join("api");
    let branch = format!("tsumugi/{id}");
    let made = tsumugi_vcs::worktree::create_at(primary, &path, &branch, None)
        .await
        .unwrap();
    let mut task = issue(id, &folder, state, Some("p"));
    task.members.push(TaskMember {
        alias: "api".into(),
        path,
        branch,
        base: made.base,
        ready: true,
        error: None,
        kept: None,
    });
    task
}

fn commit(dir: &Path, file: &str) {
    std::fs::write(dir.join(file), file).unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", file]);
}

fn nowhere() -> PathBuf {
    PathBuf::from("/nowhere")
}

#[test]
fn a_task_ends_when_its_leader_stops_being_at_work() {
    let dir = Path::new("/tasks/t");
    let before = [
        issue("ended", dir, LocalIssueState::Running, Some("p")),
        issue("failed", dir, LocalIssueState::Waiting, Some("p")),
        issue("working", dir, LocalIssueState::Running, Some("p")),
        issue("long-done", dir, LocalIssueState::Done, Some("p")),
        issue("plain", dir, LocalIssueState::Running, None),
    ];
    let after = [
        issue("ended", dir, LocalIssueState::Done, Some("p")),
        issue("failed", dir, LocalIssueState::Failed, Some("p")),
        issue("working", dir, LocalIssueState::Running, Some("p")),
        issue("long-done", dir, LocalIssueState::Closed, Some("p")),
        issue("plain", dir, LocalIssueState::Done, None),
    ];

    let ended: Vec<_> = ended(&before, &after).into_iter().map(|t| t.id).collect();

    assert_eq!(ended, ["ended", "failed"]);
}

#[test]
fn a_worktree_left_behind_and_gone_since_leaves_its_task() {
    let dir = tempfile::tempdir().unwrap();
    let here = dir.path().join("here");
    std::fs::create_dir(&here).unwrap();
    let member = |alias: &str, path: PathBuf, kept: Option<&str>| TaskMember {
        alias: alias.into(),
        path,
        branch: format!("tsumugi/{alias}"),
        base: String::new(),
        ready: true,
        error: None,
        kept: kept.map(Into::into),
    };
    let mut orphan = issue("orphan", dir.path(), LocalIssueState::Done, Some("p"));
    orphan.members = vec![
        member(
            "removed",
            dir.path().join("removed"),
            Some("1 changed files"),
        ),
        member("standing", here.clone(), Some("1 changed files")),
        member("not-kept", dir.path().join("gone"), None),
    ];
    let mut working = issue("working", dir.path(), LocalIssueState::Running, Some("p"));
    working.members = vec![member("api", dir.path().join("gone"), Some("x"))];

    assert_eq!(
        gone(&[orphan, working]),
        [("orphan".to_owned(), "removed".to_owned())]
    );
}

#[tokio::test]
async fn an_external_merge_updates_a_dirty_worktree_and_clears_it_once_clean() {
    let dir = tempfile::tempdir().unwrap();
    let (primary, tasks) = repository(dir.path());
    let mut done = task(&primary, &tasks, "t1", LocalIssueState::Done).await;
    let path = done.members[0].path.clone();
    commit(&path, "b.txt");
    done.members[0].kept = Some(Why::Unmerged(1).text());
    git(
        &primary,
        &["merge", "-q", "--no-ff", "-m", "merge", "tsumugi/t1"],
    );
    let dirty = path.join("local");
    std::fs::write(&dirty, "mine").unwrap();
    let issues = std::slice::from_ref(&done);
    let now = Instant::now();
    let mut last = Some(now);
    assert!(rechecks(issues, now, &mut last).is_empty());
    assert_eq!(rechecks(issues, now + AGAIN, &mut last).len(), 1);
    let kept = clear(&done, issues, &[], &nowhere(), &tasks, false).await;
    assert_eq!(kept.kept, [(path.clone(), vec![Why::Changed(1)])]);
    std::fs::remove_file(dirty).unwrap();
    let busy = clear(
        &done,
        issues,
        std::slice::from_ref(&path),
        &nowhere(),
        &tasks,
        false,
    )
    .await;
    assert_eq!(busy.kept, [(path.clone(), vec![Why::InUse])]);
    let cleared = clear(&done, issues, &[], &nowhere(), &tasks, false).await;
    assert_eq!(cleared.forgotten, [("t1".into(), "api".into())]);
    assert!(!path.exists());
    assert!(!git(&primary, &["branch", "--list"]).contains("tsumugi/t1"));
}

#[tokio::test]
async fn an_ended_task_s_merged_worktree_goes_with_its_branch_and_is_forgotten() {
    let dir = tempfile::tempdir().unwrap();
    let (primary, tasks) = repository(dir.path());
    let done = task(&primary, &tasks, "t1", LocalIssueState::Done).await;
    let path = done.members[0].path.clone();
    commit(&path, "b.txt");
    git(
        &primary,
        &["merge", "-q", "--no-ff", "-m", "merge", "tsumugi/t1"],
    );

    let cleared = clear(
        &done,
        std::slice::from_ref(&done),
        &[],
        &nowhere(),
        &tasks,
        false,
    )
    .await;

    assert_eq!(cleared.removed, std::slice::from_ref(&path));
    assert_eq!(cleared.forgotten, [("t1".to_owned(), "api".to_owned())]);
    assert!(cleared.kept.is_empty());
    assert!(cleared.left_behind(&done).is_empty());
    assert!(!path.exists());
    assert!(!git(&primary, &["branch", "--list"]).contains("tsumugi/t1"));
}

#[tokio::test]
async fn an_ended_task_s_work_that_would_be_lost_stays_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let (primary, tasks) = repository(dir.path());
    let done = task(&primary, &tasks, "t1", LocalIssueState::Done).await;
    let path = done.members[0].path.clone();
    commit(&path, "b.txt");
    std::fs::write(path.join("c.txt"), "c").unwrap();

    let cleared = clear(
        &done,
        std::slice::from_ref(&done),
        &[],
        &nowhere(),
        &tasks,
        false,
    )
    .await;

    assert!(cleared.removed.is_empty());
    assert_eq!(
        cleared.kept,
        [(path.clone(), vec![Why::Changed(1), Why::Unmerged(1)])]
    );
    assert!(!cleared.again);
    assert!(path.join("c.txt").exists());
    assert_eq!(
        cleared.left_behind(&done),
        [(
            "api".to_owned(),
            Some("1 changed files, 1 commits not in the main checkout".to_owned())
        )]
    );
}

#[tokio::test]
async fn an_ended_task_s_worktree_a_session_works_in_is_weighed_again_later() {
    let dir = tempfile::tempdir().unwrap();
    let (primary, tasks) = repository(dir.path());
    let done = task(&primary, &tasks, "t1", LocalIssueState::Done).await;
    let path = done.members[0].path.clone();

    let cleared = clear(
        &done,
        std::slice::from_ref(&done),
        std::slice::from_ref(&path),
        &nowhere(),
        &tasks,
        false,
    )
    .await;

    assert_eq!(cleared.kept, [(path.clone(), vec![Why::InUse])]);
    assert!(cleared.again);
    assert!(path.exists());
    assert_eq!(
        cleared.left_behind(&done),
        [("api".to_owned(), None)],
        "waiting on what runs in it leaves nothing behind yet"
    );
}

#[tokio::test]
async fn the_other_worktrees_done_with_go_too_but_not_those_of_a_task_at_work() {
    let dir = tempfile::tempdir().unwrap();
    let (primary, tasks) = repository(dir.path());
    let done = task(&primary, &tasks, "t1", LocalIssueState::Done).await;
    let working = task(&primary, &tasks, "t2", LocalIssueState::Running).await;
    let stale = task(&primary, &tasks, "t3", LocalIssueState::Closed).await;
    let loose = tsumugi_vcs::worktree::create(&primary, "loose", None)
        .await
        .unwrap()
        .path;
    let open = tsumugi_vcs::worktree::create(&primary, "open", None)
        .await
        .unwrap()
        .path;
    commit(&open, "o.txt");
    let issues = [done.clone(), working.clone(), stale.clone()];

    let cleared = clear(&done, &issues, &[], &nowhere(), &tasks, false).await;

    let mut removed = cleared.removed.clone();
    removed.sort();
    let mut expected = vec![
        done.members[0].path.clone(),
        stale.members[0].path.clone(),
        loose.clone(),
    ];
    expected.sort();
    assert_eq!(removed, expected);
    assert!(working.members[0].path.exists());
    assert!(open.exists());
    assert!(primary.exists());
    assert!(
        cleared
            .forgotten
            .contains(&("t3".to_owned(), "api".to_owned()))
    );
    let branches = git(&primary, &["branch", "--list"]);
    assert!(
        !branches.contains("tsumugi/t3"),
        "a task's branch is its own"
    );
    assert!(
        branches.contains("loose"),
        "another branch stays unless told"
    );
}

#[tokio::test]
async fn work_merged_into_the_main_checkout_goes_though_no_remote_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let (primary, tasks) = repository(dir.path());
    let remote = dir.path().join("remote.git");
    git(
        dir.path(),
        &[
            "clone",
            "-q",
            "--bare",
            primary.to_str().unwrap(),
            remote.to_str().unwrap(),
        ],
    );
    git(
        &primary,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&primary, &["fetch", "-q", "origin"]);
    let done = task(&primary, &tasks, "t1", LocalIssueState::Done).await;
    let path = done.members[0].path.clone();
    commit(&path, "b.txt");
    git(
        &primary,
        &["merge", "-q", "--no-ff", "-m", "merge", "tsumugi/t1"],
    );

    let cleared = clear(
        &done,
        std::slice::from_ref(&done),
        &[],
        &nowhere(),
        &tasks,
        false,
    )
    .await;

    assert_eq!(cleared.removed, [path]);
}

#[tokio::test]
async fn work_a_main_checkout_holds_only_while_detached_is_not_taken_as_merged() {
    let dir = tempfile::tempdir().unwrap();
    let (primary, tasks) = repository(dir.path());
    let remote = dir.path().join("remote.git");
    git(
        dir.path(),
        &[
            "clone",
            "-q",
            "--bare",
            primary.to_str().unwrap(),
            remote.to_str().unwrap(),
        ],
    );
    git(
        &primary,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&primary, &["fetch", "-q", "origin"]);
    let done = task(&primary, &tasks, "t1", LocalIssueState::Done).await;
    let path = done.members[0].path.clone();
    commit(&path, "b.txt");
    // As a sync leaves it: the main checkout detached at the task's commit.
    git(&primary, &["checkout", "-q", "--detach", "tsumugi/t1"]);

    let cleared = clear(
        &done,
        std::slice::from_ref(&done),
        &[],
        &nowhere(),
        &tasks,
        false,
    )
    .await;

    assert!(cleared.removed.is_empty());
    assert_eq!(cleared.kept, [(path.clone(), vec![Why::Unpushed(1)])]);
    assert!(path.exists());
}

#[tokio::test]
async fn a_task_s_parallel_worktree_is_cleared_away_with_its_task() {
    let dir = tempfile::tempdir().unwrap();
    let (primary, tasks) = repository(dir.path());
    let done = task(&primary, &tasks, "t1", LocalIssueState::Done).await;
    let own = done.members[0].path.clone();
    let parallel = done.dir.join("api-extra");
    tsumugi_vcs::worktree::create_at(&own, &parallel, "tsumugi/t1-extra", None)
        .await
        .unwrap();

    let cleared = clear(
        &done,
        std::slice::from_ref(&done),
        &[],
        &nowhere(),
        &tasks,
        false,
    )
    .await;

    assert!(cleared.removed.contains(&parallel));
    assert!(!parallel.exists());
    assert!(!git(&primary, &["branch", "--list"]).contains("tsumugi/t1-extra"));
    // It is no member of the task, so nothing is forgotten for it.
    assert_eq!(cleared.forgotten, [("t1".to_owned(), "api".to_owned())]);
}
