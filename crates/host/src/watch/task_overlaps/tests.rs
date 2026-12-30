use std::path::{Path, PathBuf};
use std::process::Command;

use tsumugi_model::{LocalIssue, LocalIssueState, project::TaskMember};
use tsumugi_protocol::TaskOverlapLevel::{File, Lines};

use super::*;

async fn scan(issues: &[LocalIssue]) -> Observation {
    scan_with(issues, &mut Scanner::default(), PATCHES_PER_SCAN).await
}

fn git(dir: &Path, args: &[&str]) -> String {
    let result = Command::new("git")
        .current_dir(dir)
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

fn contents(edit: Option<(usize, &str)>) -> String {
    (1..=32)
        .map(|line| match edit {
            Some((at, text)) if at == line => format!("{text}\n"),
            _ => format!("line {line}\n"),
        })
        .collect()
}

fn repo(parent: &Path) -> PathBuf {
    let dir = parent.join("repo");
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("source[1].txt"), contents(None)).unwrap();
    std::fs::write(dir.join(".gitignore"), "*.ignored\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-qm", "base"]);
    dir
}

fn worktree(repo: &Path, path: &Path, name: &str, base: &str) {
    git(
        repo,
        &["worktree", "add", "-qb", name, path.to_str().unwrap(), base],
    );
}

fn task(repo: &Path, folder: &Path, name: &str, number: u64) -> LocalIssue {
    std::fs::create_dir(folder).unwrap();
    let path = folder.join("repo");
    let base = git(repo, &["rev-parse", "HEAD"]);
    worktree(repo, &path, name, &base);
    LocalIssue {
        times: Default::default(),
        id: name.into(),
        dir: folder.into(),
        number,
        title: name.into(),
        body: String::new(),
        state: LocalIssueState::Running,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: vec![],
        project: Some(name.into()),
        members: vec![TaskMember {
            alias: "repo".into(),
            path,
            branch: name.into(),
            base,
            ready: true,
            error: None,
            kept: None,
        }],
        priority: Default::default(),
        after: vec![],
        bot: None,
        hidden: false,
        requester: None,
    }
}

fn file(task: &LocalIssue, name: &str) -> PathBuf {
    task.members[0].path.join(name)
}

const SOURCE: &str = "source[1].txt";

#[tokio::test]
async fn task_overlaps_compare_committed_and_uncommitted_net_changes_in_linked_worktrees() {
    let root = tempfile::tempdir().unwrap();
    let repo = repo(root.path());
    let left = task(&repo, &root.path().join("left"), "left", 1);
    let right = task(&repo, &root.path().join("right"), "right", 2);
    let tasks = [left, right];

    std::fs::write(file(&tasks[0], SOURCE), contents(Some((10, "left")))).unwrap();
    git(&tasks[0].members[0].path, &["commit", "-qam", "left"]);
    std::fs::write(file(&tasks[1], SOURCE), contents(Some((20, "right")))).unwrap();
    let first = scan(&tasks).await;
    let warning = first.warnings.values().next().unwrap();
    assert_eq!(first.warnings.len(), 1);
    assert_eq!(warning.level, File);
    assert_eq!(warning.path, SOURCE);
    assert_eq!(warning.sides[0].number, 1);
    assert_eq!(warning.sides[1].number, 2);

    for (line, level) in [(12, File), (11, Lines), (10, Lines), (9, Lines), (8, File)] {
        std::fs::write(file(&tasks[1], SOURCE), contents(Some((line, "right")))).unwrap();
        let observed = scan(&tasks).await;
        assert_eq!(
            observed.warnings.values().next().unwrap().level,
            level,
            "{line}"
        );
    }

    let right = &tasks[1].members[0].path;
    git(right, &["add", "--", SOURCE]);
    std::fs::write(file(&tasks[1], SOURCE), contents(None)).unwrap();
    assert!(scan(&tasks).await.warnings.is_empty());

    git(right, &["rm", "-f", "--", SOURCE]);
    std::fs::write(file(&tasks[1], SOURCE), contents(None)).unwrap();
    assert!(scan(&tasks).await.warnings.is_empty());
}

#[tokio::test]
async fn task_overlaps_use_a_common_starting_point_for_insertions_and_fall_back_for_structure() {
    let root = tempfile::tempdir().unwrap();
    let repo = repo(root.path());
    let left = task(&repo, &root.path().join("left"), "left", 1);
    let right = task(&repo, &root.path().join("right"), "right", 2);
    let mut tasks = [left, right];
    for (after, at, level) in [
        (0_usize, 1, Lines),
        (0, 2, File),
        (10, 10, Lines),
        (10, 11, Lines),
        (10, 12, File),
        (32, 32, Lines),
    ] {
        let original = contents(None);
        let pos = original
            .match_indices('\n')
            .nth(after.saturating_sub(1))
            .unwrap()
            .0
            + 1;
        let mut inserted = original;
        inserted.insert_str(if after == 0 { 0 } else { pos }, "added\n");
        std::fs::write(file(&tasks[0], SOURCE), inserted).unwrap();
        std::fs::write(file(&tasks[1], SOURCE), contents(Some((at, "right")))).unwrap();
        assert_eq!(
            scan(&tasks).await.warnings.values().next().unwrap().level,
            level
        );
    }

    let left = &tasks[0].members[0].path;
    git(left, &["mv", SOURCE, "moved"]);
    std::fs::write(file(&tasks[1], "moved"), "new file\n").unwrap();
    for task in &tasks {
        std::fs::write(file(task, "skip.ignored"), "ignored\n").unwrap();
    }
    let renamed = scan(&tasks).await;
    assert_eq!(renamed.warnings.len(), 2);
    assert!(
        renamed
            .warnings
            .values()
            .all(|warning| warning.level == File)
    );

    git(left, &["reset", "--hard", "HEAD"]);
    std::fs::write(file(&tasks[0], SOURCE), b"\0binary").unwrap();
    assert_eq!(
        scan(&tasks).await.warnings.values().next().unwrap().level,
        File
    );

    std::fs::write(file(&tasks[0], SOURCE), contents(Some((32, "left")))).unwrap();
    let right = &tasks[1].members[0].path;
    git(right, &["commit", "--allow-empty", "-qm", "different base"]);
    tasks[1].members[0].base = git(right, &["rev-parse", "HEAD"]);
    assert_eq!(
        scan(&tasks).await.warnings.values().next().unwrap().level,
        File
    );
    tasks[1].members[0].base = "invalid".into();
    assert_eq!(
        scan(&tasks).await.warnings.values().next().unwrap().level,
        File
    );
}

#[tokio::test]
async fn task_overlaps_count_a_path_once_per_pair_and_git_common_directory() {
    let root = tempfile::tempdir().unwrap();
    let shared = repo(root.path());
    let earlier = git(&shared, &["rev-parse", "HEAD"]);
    git(
        &shared,
        &["commit", "--allow-empty", "-qm", "new starting point"],
    );
    let separate = repo(&root.path().join("other"));
    let left = task(&shared, &root.path().join("left"), "left", 1);
    let right = task(&shared, &root.path().join("right"), "right", 2);
    let unrelated = task(&separate, &root.path().join("separate"), "unrelated", 3);
    std::fs::write(file(&left, SOURCE), contents(Some((10, "left")))).unwrap();
    git(&left.members[0].path, &["commit", "-qam", "left"]);
    let child = left.dir.join("child");
    worktree(
        &shared,
        &child,
        "child",
        &git(&left.members[0].path, &["rev-parse", "HEAD"]),
    );
    git(
        &left.members[0].path,
        &["reset", "--hard", &left.members[0].base],
    );
    std::fs::write(file(&right, SOURCE), contents(Some((11, "right")))).unwrap();
    std::fs::write(file(&unrelated, SOURCE), contents(Some((11, "unrelated")))).unwrap();
    let observed = scan(&[left.clone(), right.clone(), unrelated]).await;
    let warning = observed.warnings.values().next().unwrap();
    assert_eq!(observed.warnings.len(), 1);
    assert_eq!(warning.level, Lines);
    assert_eq!(warning.sides[0].worktree, child);
    std::fs::write(file(&left, SOURCE), contents(Some((10, "left too")))).unwrap();
    assert_eq!(scan(&[right.clone(), left.clone()]).await.warnings.len(), 1);
    assert!(scan(std::slice::from_ref(&left)).await.warnings.is_empty());

    git(&left.members[0].path, &["reset", "--hard", "HEAD"]);
    git(&child, &["reset", "--hard", &earlier]);
    std::fs::write(
        child.join(SOURCE),
        contents(Some((10, "different ancestry"))),
    )
    .unwrap();
    let fallback = scan(&[left, right]).await;
    let warning = fallback.warnings.values().next().unwrap();
    assert_eq!(warning.level, File);
    assert_eq!(warning.reason, TaskOverlapReason::NoCommonBase);
    assert_eq!(warning.sides[0].worktree, child);
    assert_eq!(
        warning.sides[0].rev,
        tsumugi_model::repository::Rev::Base(earlier)
    );
}

fn session(store: &mut Store, name: &str, cwd: &Path) -> SessionId {
    use crate::delegation::store::NewSession;
    use tsumugi_model::{Agent, AgentPermissions, profile::ProfileId};
    store
        .register(NewSession {
            parent: None,
            agent: Agent::Codex,
            profile: ProfileId::builtin(Agent::Codex),
            home: None,
            name: name.into(),
            cwd: cwd.into(),
            launch: crate::settings::Settings::default(),
            model: None,
            permissions: AgentPermissions::Default,
            started_ms: 1,
            name_given: false,
            code: None,
        })
        .unwrap()
        .0
}

#[tokio::test]
async fn task_overlap_notices_deduplicate_shared_recipients_until_observed_resolution() {
    let root = tempfile::tempdir().unwrap();
    let repo = repo(root.path());
    let left = task(&repo, &root.path().join("left"), "left", 1);
    let right = task(&repo, &root.path().join("right"), "right", 2);
    let mut tasks = [left, right];
    let mut store = Store::open(&root.path().join("state.sqlite3")).unwrap();
    let left = session(&mut store, "Left", &tasks[0].dir);
    let right = session(&mut store, "Right", &tasks[1].dir);
    let shared = session(&mut store, "Shared", root.path());
    for (task, leader) in tasks.iter_mut().zip([left, right]) {
        task.record = Some(leader);
        task.requester = Some(tsumugi_model::Requester {
            session: shared,
            bot: Some("release-bot".into()),
            name: "Shared".into(),
            holder: Some(shared),
        });
    }
    let count = |store: &Store, expected| {
        for recipient in [left, right, shared] {
            let messages = store.messages_of(recipient).unwrap();
            assert_eq!(messages.len(), expected, "{recipient}");
            assert!(messages.iter().all(
                |message| message.sender.is_none() && message.body.contains("Tasks #1 and #2")
            ));
        }
    };

    let mut state = State::default();
    std::fs::write(file(&tasks[0], SOURCE), contents(Some((10, "left")))).unwrap();
    std::fs::write(file(&tasks[1], SOURCE), contents(Some((20, "right")))).unwrap();
    state.observe(scan(&tasks).await);
    state.notify(&mut store, &tasks).unwrap();
    state.notify(&mut store, &tasks).unwrap();
    count(&store, 1);

    let dot_git = file(&tasks[1], ".git");
    let hidden = file(&tasks[1], "hidden-git");
    std::fs::rename(&dot_git, &hidden).unwrap();
    state.observe(scan(&tasks).await);
    let shown = state.shown(&tasks);
    assert_eq!(shown[&tasks[1].dir][0].reason, TaskOverlapReason::Unread);
    state.notify(&mut store, &tasks).unwrap();
    count(&store, 1);
    std::fs::rename(&hidden, &dot_git).unwrap();

    for (line, expected) in [(20, 1), (11, 2), (21, 2), (10, 2)] {
        std::fs::write(
            file(&tasks[1], SOURCE),
            contents(Some((line, "right again"))),
        )
        .unwrap();
        state.observe(scan(&tasks).await);
        state.notify(&mut store, &tasks).unwrap();
        count(&store, expected);
    }
    let new_holder = session(&mut store, "New home", root.path());
    for task in &mut tasks {
        task.requester.as_mut().unwrap().holder = Some(new_holder);
    }
    state.notify(&mut store, &tasks).unwrap();
    assert!(store.messages_of(new_holder).unwrap().is_empty());

    std::fs::write(file(&tasks[1], SOURCE), contents(None)).unwrap();
    state.observe(scan(&tasks).await);
    assert!(state.shown(&tasks).is_empty());
    std::fs::write(
        file(&tasks[1], SOURCE),
        contents(Some((28, "right recurs"))),
    )
    .unwrap();
    state.observe(scan(&tasks).await);
    state.notify(&mut store, &tasks).unwrap();
    assert_eq!(store.messages_of(left).unwrap().len(), 3);
    assert_eq!(store.messages_of(right).unwrap().len(), 3);
    assert_eq!(store.messages_of(new_holder).unwrap().len(), 1);
    tasks[1].state = LocalIssueState::Done;
    state.observe(scan(&tasks).await);
    assert!(state.shown(&tasks).is_empty());
}

#[tokio::test]
async fn task_overlaps_keep_file_warnings_for_capped_patches_and_mode_changes() {
    let root = tempfile::tempdir().unwrap();
    let repo = repo(root.path());
    let left = task(&repo, &root.path().join("left"), "left", 1);
    let right = task(&repo, &root.path().join("right"), "right", 2);
    let tasks = [left, right];
    std::fs::write(file(&tasks[0], SOURCE), contents(Some((2, "left")))).unwrap();
    std::fs::write(
        file(&tasks[1], SOURCE),
        contents(Some((2, &"x".repeat(tsumugi_vcs::DIFF_BYTES)))),
    )
    .unwrap();
    assert_eq!(
        scan(&tasks).await.warnings.values().next().unwrap().level,
        File
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let right = file(&tasks[1], SOURCE);
        std::fs::write(&right, contents(Some((2, "right")))).unwrap();
        std::fs::set_permissions(&right, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            scan(&tasks).await.warnings.values().next().unwrap().level,
            File
        );
    }
}

#[tokio::test]
async fn task_overlap_readiness_reads_the_watcher_snapshot_across_connections() {
    use tsumugi_protocol::{Answer, Ask, TreeChange};

    let root = tempfile::tempdir().unwrap();
    let repo = repo(root.path());
    let left = task(&repo, &root.path().join("left"), "left", 1);
    let right = task(&repo, &root.path().join("right"), "right", 2);
    let tasks = [left, right];
    std::fs::write(file(&tasks[0], SOURCE), contents(Some((10, "left")))).unwrap();
    std::fs::write(file(&tasks[1], SOURCE), contents(Some((11, "right")))).unwrap();

    let host = Arc::new(Mutex::new(crate::work::Host::default()));
    let watch = Watched::new(host.clone(), Arc::new(|_, _| {}));
    watch.record([TreeChange::LocalIssues {
        issues: tasks.to_vec(),
    }]);
    let mut state = State::default();
    state.observe(scan(&tasks).await);
    watch.host().task_overlaps = state.shown(&tasks);

    for task in &tasks {
        let reader = Watched::new(host.clone(), Arc::new(|_, _| {}));
        let ask = crate::asks::asks(reader, Arc::new(tokio::sync::watch::Sender::new(None)));
        let Answer::Readiness(read) = ask(Ask::Readiness {
            worktree: task.dir.clone(),
        })
        .await
        else {
            panic!("expected readiness");
        };
        assert_eq!(read.task_overlaps.len(), 1);
        assert_eq!(read.task_overlaps[0].level, Lines);
        assert_eq!(
            read.task_overlaps[0].sides[0].worktree,
            tasks[0].members[0].path
        );
        assert_eq!(
            read.task_overlaps[0].sides[1].worktree,
            tasks[1].members[0].path
        );
    }

    let mut ended = tasks.to_vec();
    ended[1].state = LocalIssueState::Done;
    watch.record([TreeChange::LocalIssues { issues: ended }]);
    assert!(watch.task_overlaps(&tasks[0].dir).is_empty());
}

#[tokio::test]
async fn task_overlap_patch_budget_reaches_later_paths_and_keeps_verified_results() {
    let root = tempfile::tempdir().unwrap();
    let repo = repo(root.path());
    let names = ["first.txt", "middle.txt", "last.txt"];
    for name in names {
        std::fs::write(repo.join(name), contents(None)).unwrap();
    }
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "more files"]);
    let left = task(&repo, &root.path().join("left"), "left", 1);
    let right = task(&repo, &root.path().join("right"), "right", 2);
    let tasks = [left, right];
    for name in names {
        std::fs::write(file(&tasks[0], name), contents(Some((10, "left")))).unwrap();
        std::fs::write(file(&tasks[1], name), contents(Some((11, "right")))).unwrap();
    }

    let mut scanner = Scanner::default();
    let first = scan_with(&tasks, &mut scanner, 2).await;
    assert_eq!(first.warnings.len(), 3);
    assert_eq!(
        first
            .warnings
            .values()
            .filter(|warning| warning.level == Lines)
            .count(),
        1
    );

    let second = scan_with(&tasks, &mut scanner, 2).await;
    assert_eq!(
        second
            .warnings
            .values()
            .filter(|warning| warning.level == Lines)
            .count(),
        2
    );

    let third = scan_with(&tasks, &mut scanner, 2).await;
    assert!(
        third
            .warnings
            .values()
            .all(|warning| warning.level == Lines)
    );

    // A newer working file cannot borrow the earlier comparison.
    std::fs::write(file(&tasks[1], "middle.txt"), contents(Some((19, "moved")))).unwrap();
    let fourth = scan_with(&tasks, &mut scanner, 1).await;
    assert_eq!(
        fourth
            .warnings
            .values()
            .find(|warning| warning.path == "middle.txt")
            .unwrap()
            .level,
        File
    );
    assert_eq!(
        fourth
            .warnings
            .values()
            .filter(|warning| warning.level == Lines)
            .count(),
        2
    );
    std::fs::write(file(&tasks[0], "first.txt"), b"\0binary").unwrap();
    std::fs::write(
        file(&tasks[0], "last.txt"),
        contents(Some((10, "another edit"))),
    )
    .unwrap();
    let fifth = scan_with(&tasks, &mut scanner, 1).await;
    let sixth = scan_with(&tasks, &mut scanner, 1).await;
    let level = |observation: &Observation, path| {
        observation
            .warnings
            .values()
            .find(|warning| warning.path == path)
            .unwrap()
            .level
    };
    assert_eq!(level(&fifth, "last.txt"), File);
    assert_eq!(level(&sixth, "last.txt"), Lines);
    assert_eq!(level(&sixth, "first.txt"), File);
}

#[tokio::test]
async fn task_overlap_reads_recipients_again_only_when_a_notice_can_be_sent() {
    let root = tempfile::tempdir().unwrap();
    let repo = repo(root.path());
    let left = task(&repo, &root.path().join("left"), "left", 1);
    let right = task(&repo, &root.path().join("right"), "right", 2);
    let mut tasks = [left, right];
    let mut store = Store::open(&root.path().join("state.sqlite3")).unwrap();
    let leader = session(&mut store, "Leader", &tasks[0].dir);
    let mut state = State::default();
    assert!(!state.needs_delivery(&tasks));
    std::fs::write(file(&tasks[0], SOURCE), contents(Some((10, "left")))).unwrap();
    std::fs::write(file(&tasks[1], SOURCE), contents(Some((20, "right")))).unwrap();
    state.observe(scan(&tasks).await);
    assert!(!state.needs_delivery(&tasks));

    tasks[0].record = Some(leader);
    assert!(state.needs_delivery(&tasks));
    state.notify(&mut store, &tasks).unwrap();
    assert!(!state.needs_delivery(&tasks));

    std::fs::write(file(&tasks[1], SOURCE), contents(Some((11, "right")))).unwrap();
    state.observe(scan(&tasks).await);
    assert!(state.needs_delivery(&tasks));
    state.notify(&mut store, &tasks).unwrap();
    assert!(!state.needs_delivery(&tasks));
    assert_eq!(store.messages_of(leader).unwrap().len(), 2);
}

#[tokio::test]
async fn task_overlap_cached_lines_follow_worktree_attributes() {
    let root = tempfile::tempdir().unwrap();
    let repo = repo(root.path());
    let left = task(&repo, &root.path().join("left"), "left", 1);
    let right = task(&repo, &root.path().join("right"), "right", 2);
    let tasks = [left, right];
    std::fs::write(file(&tasks[0], SOURCE), contents(Some((10, "left")))).unwrap();
    std::fs::write(file(&tasks[1], SOURCE), contents(Some((11, "right")))).unwrap();
    let mut scanner = Scanner::default();
    let before = scan_with(&tasks, &mut scanner, 2).await;
    assert_eq!(before.warnings.values().next().unwrap().level, Lines);

    std::fs::write(file(&tasks[1], ".gitattributes"), "*.txt -diff\n").unwrap();
    let after = scan_with(&tasks, &mut scanner, 0).await;
    assert_eq!(after.warnings.values().next().unwrap().level, File);
}

#[tokio::test]
async fn idle_inventories_are_shared_until_staging_and_dropped_when_tasks_leave() {
    let root = tempfile::tempdir().unwrap();
    let repo = repo(root.path());
    let tasks = [
        task(&repo, &root.path().join("left"), "left", 1),
        task(&repo, &root.path().join("right"), "right", 2),
    ];
    let path = &tasks[0].members[0].path;
    let mut scanner = Scanner::default();
    scan_with(&tasks, &mut scanner, 0).await;
    let first = scanner.inventories[path].inventory.clone();
    scan_with(&tasks, &mut scanner, 0).await;
    assert!(Arc::ptr_eq(&first, &scanner.inventories[path].inventory));
    std::fs::write(path.join("added"), "new").unwrap();
    git(path, &["add", "added"]);
    scan_with(&tasks, &mut scanner, 0).await;
    assert!(
        scanner.inventories[path]
            .inventory
            .paths
            .contains_key("added")
    );
    scan_with(&tasks[..1], &mut scanner, 0).await;
    assert!(scanner.inventories.is_empty());
}
