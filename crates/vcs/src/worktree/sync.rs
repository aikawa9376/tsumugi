//! Keeping a main checkout at a worktree's work, so what runs in the main
//! checkout runs that work: its HEAD detached at the worktree's commit and
//! its files those of the worktree, uncommitted ones too, and back again.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

type Result<T> = std::result::Result<T, String>;

pub use tsumugi_model::project::SyncBefore as Before;

/// What one step of a sync did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The files and HEAD already matched.
    Unchanged,
    /// The main checkout shows the worktree as `tree` says.
    Shown { tree: String },
    /// The main checkout was changed since it was last synced, so it was
    /// left as it is.
    Changed,
}

async fn require_idle(main: &Path) -> Result<()> {
    if let Some(operation) = crate::branch::operation(main).await {
        return Err(format!(
            "a {} is in progress in {}; finish or abort it before syncing",
            operation.name(),
            main.display()
        ));
    }
    Ok(())
}

/// Refuse a checkout whose index alone still holds an edit: a snapshot sees
/// the files only, so replacing the index would lose it.
async fn require_unstaged(main: &Path) -> Result<()> {
    let staged = git(
        main,
        &["diff", "--cached", "--name-only", "-z", "HEAD"],
        None,
    )
    .await?;
    if staged.is_empty() {
        return Ok(());
    }
    let unlike_files = git(main, &["diff", "--name-only", "-z"], None).await?;
    let unlike_files: std::collections::HashSet<_> = unlike_files.split_terminator('\0').collect();
    match staged
        .split_terminator('\0')
        .find(|path| unlike_files.contains(path))
    {
        Some(path) => Err(format!(
            "{path} has a staged change of its own in {}, so it is left as it is",
            main.display()
        )),
        None => Ok(()),
    }
}

/// How the main checkout at `main` stands before a sync begins, refused
/// while it holds work of its own: a change, a file Git does not ignore that
/// it does not track, or an operation under way.
pub async fn begin(main: &Path) -> Result<Before> {
    require_idle(main).await?;
    let status = git(
        main,
        &["status", "--porcelain", "--untracked-files=normal"],
        None,
    )
    .await?;
    if !status.trim().is_empty() {
        return Err(format!(
            "{} has work of its own; commit or put it away before syncing",
            main.display()
        ));
    }
    let head = git(main, &["rev-parse", "HEAD"], None)
        .await?
        .trim()
        .to_owned();
    let branch = git(main, &["symbolic-ref", "--quiet", "--short", "HEAD"], None)
        .await
        .ok()
        .map(|b| b.trim().to_owned())
        .filter(|b| !b.is_empty());
    Ok(Before { branch, head })
}

/// The files of the checkout at `dir` as a tree, those it has not committed
/// and those Git does not ignore that it does not track among them, written
/// through an index of its own so the checkout's is left alone.
pub async fn snapshot(dir: &Path) -> Result<String> {
    let index = Index::new(dir).await?;
    git(dir, &["add", "--all", "."], Some(&index)).await?;
    Ok(git(dir, &["write-tree"], Some(&index))
        .await?
        .trim()
        .to_owned())
}

/// Show the worktree at `worktree` in the main checkout at `main`: its HEAD
/// detached at the worktree's commit, its files the worktree's, its index at
/// that commit so they show as its changes. `last` is the tree the main
/// checkout was last given; when it holds anything else now, it was changed
/// there, and it is left as it is.
pub async fn show(main: &Path, worktree: &Path, last: Option<&str>) -> Result<Step> {
    if let Some(last) = last
        && snapshot(main).await? != last
    {
        return Ok(Step::Changed);
    }
    let commit = git(worktree, &["rev-parse", "HEAD"], None)
        .await?
        .trim()
        .to_owned();
    let tree = snapshot(worktree).await?;
    if last == Some(tree.as_str()) && head(main).await? == commit {
        return Ok(Step::Unchanged);
    }
    let from = match last {
        Some(last) => last.to_owned(),
        None => git(main, &["rev-parse", "HEAD^{tree}"], None)
            .await?
            .trim()
            .to_owned(),
    };
    // Move to the commit first, its index and files with it, then lay the
    // worktree's files over them; only what the two trees hold is touched,
    // so what Git ignores, builds and caches, stays.
    // The files are `from`, so its index is too, and the merge moves only
    // what differs.
    require_idle(main).await?;
    require_unstaged(main).await?;
    git(main, &["read-tree", &from], None).await?;
    // Reading a tree into the index forgets what it knew of the files on
    // disk; refreshing it lets the merge see they are unchanged.
    let _ = git(main, &["update-index", "-q", "--refresh"], None).await;
    git(main, &["read-tree", "-m", "-u", &from, &tree], None).await?;
    git(main, &["update-ref", "--no-deref", "HEAD", &commit], None).await?;
    git(main, &["reset", "--quiet", "--mixed"], None).await?;
    Ok(Step::Shown { tree })
}

/// Bring the main checkout at `main` back to where `before` says, from the
/// tree it was last given. Refused, and left as it is, when it was changed
/// since.
pub async fn end(main: &Path, before: &Before, last: &str) -> Result<()> {
    if snapshot(main).await? != last {
        return Err(format!(
            "{} was changed while it was synced, so it is left as it is",
            main.display()
        ));
    }
    if let Some(branch) = &before.branch {
        let reference = format!("refs/heads/{branch}");
        let current = git(main, &["show-ref", "--verify", "--hash", &reference], None).await?;
        if current.trim_end() != before.head {
            return Err(format!(
                "{branch} moved while {} was synced, so it is left as it is",
                main.display()
            ));
        }
    }
    let to = git(
        main,
        &["rev-parse", &format!("{}^{{tree}}", before.head)],
        None,
    )
    .await?
    .trim()
    .to_owned();
    require_idle(main).await?;
    require_unstaged(main).await?;
    git(main, &["read-tree", last], None).await?;
    let _ = git(main, &["update-index", "-q", "--refresh"], None).await;
    git(main, &["read-tree", "-m", "-u", last, &to], None).await?;
    match &before.branch {
        Some(branch) => {
            git(
                main,
                &["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")],
                None,
            )
            .await?;
            git(main, &["reset", "--quiet", "--mixed"], None).await?;
        }
        None => {
            git(
                main,
                &["update-ref", "--no-deref", "HEAD", &before.head],
                None,
            )
            .await?;
            git(main, &["reset", "--quiet", "--mixed"], None).await?;
        }
    }
    Ok(())
}

async fn head(dir: &Path) -> Result<String> {
    Ok(git(dir, &["rev-parse", "HEAD"], None)
        .await?
        .trim()
        .to_owned())
}

/// An index file of its own, removed once it is dropped.
pub(crate) struct Index(PathBuf);

impl Index {
    pub(crate) async fn new(dir: &Path) -> Result<Self> {
        let git_dir = git(dir, &["rev-parse", "--absolute-git-dir"], None).await?;
        let path = Path::new(git_dir.trim()).join(format!(
            "tsumugi-sync-{}.index",
            tsumugi_model::SessionId::new()
        ));
        Ok(Self(path))
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn git(dir: &Path, args: &[&str], index: Option<&Index>) -> Result<String> {
    let mut process = git_command(dir, index);
    process.args(args).stdin(Stdio::null());
    let output = tokio::time::timeout(Duration::from_secs(60), process.output())
        .await
        .map_err(|_| "git timed out".to_owned())?
        .map_err(|error| format!("cannot start git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.first().copied().unwrap_or_default(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout).map_err(|_| "git returned invalid UTF-8".to_owned())
}

pub(crate) fn git_command(dir: &Path, index: Option<&Index>) -> tokio::process::Command {
    tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Git);
    let mut process = tokio::process::Command::new("git");
    process.current_dir(dir).kill_on_drop(true);
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        process.env_remove(key);
    }
    if let Some(index) = index {
        process.env("GIT_INDEX_FILE", &index.0);
    }
    process
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn run(dir: &Path, args: &[&str]) -> String {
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

    /// A repository with a commit, ignoring `target/`, and a worktree of it
    /// on `task` with a commit of its own and work not committed.
    fn repository(dir: &Path) -> (PathBuf, PathBuf) {
        let main = dir.join("api");
        std::fs::create_dir(&main).unwrap();
        run(&main, &["init", "-q", "-b", "main"]);
        std::fs::write(main.join(".gitignore"), "target/\n").unwrap();
        std::fs::write(main.join("a.txt"), "a").unwrap();
        std::fs::write(main.join("gone.txt"), "gone").unwrap();
        run(&main, &["add", "."]);
        run(&main, &["commit", "-q", "-m", "first"]);
        let task = dir.join("task");
        run(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "task",
                task.to_str().unwrap(),
            ],
        );
        std::fs::write(task.join("a.txt"), "committed").unwrap();
        std::fs::remove_file(task.join("gone.txt")).unwrap();
        run(&task, &["commit", "-q", "-am", "second"]);
        std::fs::write(task.join("a.txt"), "uncommitted").unwrap();
        std::fs::write(task.join("new.txt"), "untracked").unwrap();
        (main, task)
    }

    fn read(dir: &Path, file: &str) -> Option<String> {
        std::fs::read_to_string(dir.join(file)).ok()
    }

    #[tokio::test]
    async fn a_synced_main_checkout_has_the_worktree_s_commit_and_files_and_goes_back() {
        let dir = tempfile::tempdir().unwrap();
        let (main, task) = repository(dir.path());
        std::fs::create_dir(main.join("target")).unwrap();
        std::fs::write(main.join("target/build"), "cache").unwrap();
        let before = begin(&main).await.unwrap();
        assert_eq!(before.branch.as_deref(), Some("main"));

        let Step::Shown { tree } = show(&main, &task, None).await.unwrap() else {
            panic!("shown");
        };
        assert_eq!(
            run(&main, &["rev-parse", "HEAD"]),
            run(&task, &["rev-parse", "HEAD"])
        );
        assert_eq!(read(&main, "a.txt").as_deref(), Some("uncommitted"));
        assert_eq!(read(&main, "new.txt").as_deref(), Some("untracked"));
        assert_eq!(read(&main, "gone.txt"), None);
        assert_eq!(read(&main, "target/build").as_deref(), Some("cache"));
        assert!(run(&main, &["status", "--porcelain"]).contains("a.txt"));

        std::fs::write(task.join("a.txt"), "later").unwrap();
        let Step::Shown { tree } = show(&main, &task, Some(&tree)).await.unwrap() else {
            panic!("followed");
        };
        assert_eq!(read(&main, "a.txt").as_deref(), Some("later"));

        end(&main, &before, &tree).await.unwrap();
        assert_eq!(
            run(&main, &["symbolic-ref", "--short", "HEAD"]).trim(),
            "main"
        );
        assert_eq!(read(&main, "a.txt").as_deref(), Some("a"));
        assert_eq!(read(&main, "gone.txt").as_deref(), Some("gone"));
        assert_eq!(read(&main, "new.txt"), None);
        assert_eq!(read(&main, "target/build").as_deref(), Some("cache"));
        assert_eq!(run(&main, &["status", "--porcelain"]), "");
        assert_eq!(
            read(&task, "a.txt").as_deref(),
            Some("later"),
            "the worktree is left alone"
        );
    }

    #[tokio::test]
    async fn only_matching_files_and_heads_count_as_an_unchanged_sync() {
        let dir = tempfile::tempdir().unwrap();
        let (main, task) = repository(dir.path());
        let Step::Shown { tree } = show(&main, &task, None).await.unwrap() else {
            panic!("shown");
        };
        assert_eq!(
            show(&main, &task, Some(&tree)).await.unwrap(),
            Step::Unchanged
        );

        run(&task, &["commit", "--allow-empty", "-qm", "new head"]);
        assert_eq!(
            show(&main, &task, Some(&tree)).await.unwrap(),
            Step::Shown { tree }
        );
    }

    #[tokio::test]
    async fn ending_a_sync_never_rewinds_a_branch_advanced_elsewhere() {
        let dir = tempfile::tempdir().unwrap();
        let (main, task) = repository(dir.path());
        let before = begin(&main).await.unwrap();
        let Step::Shown { tree } = show(&main, &task, None).await.unwrap() else {
            panic!("shown");
        };
        run(&main, &["branch", "-f", "main", "task"]);
        assert!(end(&main, &before, &tree).await.is_err());
        assert_eq!(
            run(&main, &["rev-parse", "main"]),
            run(&task, &["rev-parse", "HEAD"])
        );
        assert_eq!(run(&main, &["branch", "--show-current"]), "");
        assert_eq!(read(&main, "a.txt").as_deref(), Some("uncommitted"));
    }

    #[tokio::test]
    async fn sync_preserves_an_edit_only_the_index_still_holds() {
        let dir = tempfile::tempdir().unwrap();
        let (main, task) = repository(dir.path());
        let before = begin(&main).await.unwrap();
        let Step::Shown { tree } = show(&main, &task, None).await.unwrap() else {
            panic!("shown");
        };
        std::fs::write(main.join("a.txt"), "only staged").unwrap();
        run(&main, &["add", "a.txt"]);
        std::fs::write(main.join("a.txt"), "uncommitted").unwrap();
        assert!(end(&main, &before, &tree).await.is_err());
        std::fs::write(task.join("a.txt"), "next").unwrap();
        assert!(show(&main, &task, Some(&tree)).await.is_err());
        assert!(end(&main, &before, &tree).await.is_err());
        assert_eq!(run(&main, &["show", ":a.txt"]), "only staged");
        // Files staged as they are lie in the snapshot too.
        run(&main, &["add", "a.txt"]);
        end(&main, &before, &tree).await.unwrap();
    }

    #[tokio::test]
    async fn a_clean_edit_stop_in_a_rebase_keeps_its_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let (main, _) = repository(dir.path());
        std::fs::create_dir(main.join(".git/rebase-merge")).unwrap();
        assert!(begin(&main).await.unwrap_err().contains("rebase"));
    }

    #[tokio::test]
    async fn a_main_checkout_with_work_of_its_own_is_not_synced() {
        let dir = tempfile::tempdir().unwrap();
        let (main, _) = repository(dir.path());
        std::fs::write(main.join("mine.txt"), "mine").unwrap();
        assert!(begin(&main).await.unwrap_err().contains("work of its own"));
        std::fs::remove_file(main.join("mine.txt")).unwrap();
        std::fs::write(main.join("a.txt"), "edited").unwrap();
        assert!(begin(&main).await.is_err());
    }

    #[tokio::test]
    async fn a_change_made_in_the_synced_main_checkout_is_kept_and_stops_the_sync() {
        let dir = tempfile::tempdir().unwrap();
        let (main, task) = repository(dir.path());
        let before = begin(&main).await.unwrap();
        let Step::Shown { tree } = show(&main, &task, None).await.unwrap() else {
            panic!("shown");
        };
        std::fs::write(main.join("a.txt"), "edited in main").unwrap();
        assert_eq!(
            show(&main, &task, Some(&tree)).await.unwrap(),
            Step::Changed
        );
        assert_eq!(read(&main, "a.txt").as_deref(), Some("edited in main"));
        assert!(end(&main, &before, &tree).await.is_err());
        assert_eq!(read(&main, "a.txt").as_deref(), Some("edited in main"));
    }
}
