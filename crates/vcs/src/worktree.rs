//! New Git worktrees for sessions to work in.
use std::{
    ffi::OsStr,
    path::{Component, Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use tsumugi_model::repository::Head;
use tsumugi_model::{NewWorktree, StartPoint};

use crate::Backend;

mod gating;
mod listing;
mod placing;
mod removal;
mod starts;
pub mod sync;

pub use gating::{branch_head, head, place_gate, reaches};
pub use listing::{Entry, all};
pub use placing::{included, place, relative};
pub use removal::{Facts, delete, facts, set_pinned, standing};
pub use starts::starts;

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    /// The full commit the worktree starts from.
    pub base: String,
    root: PathBuf,
    /// The branch git made for it, which goes with it.
    branch: Option<String>,
}

/// Makes a worktree named `name` of the repository holding `source`, starting
/// from `base`, or from `source`'s current commit when none is given.
pub async fn create(source: &Path, name: &str, base: Option<&str>) -> Result<Worktree> {
    let start = base.map_or(StartPoint::Head, |rev| StartPoint::Rev { rev: rev.into() });
    create_new(
        source,
        &NewWorktree {
            name: name.into(),
            start,
            branch: None,
            checkout: false,
        },
    )
    .await
}

/// Makes the worktree `new` asks for in the repository holding `source`. A
/// request that cannot be met, for a branch that exists, a start that is no
/// revision or a remote that cannot be fetched, makes nothing: git makes
/// the directory and the branch together or neither.
pub async fn create_new(source: &Path, new: &NewWorktree) -> Result<Worktree> {
    if new.checkout {
        return check_out(source, &new.start).await;
    }
    if let Some(branch) = &new.branch {
        valid_branch(source, branch).await?;
    }
    let spot = Spot::find(
        source,
        &new.name,
        new.branch.as_deref().map_or(Branch::Derived, Branch::New),
    )
    .await?;
    if let StartPoint::Remote { remote, branch } = &new.start {
        fetch(&spot.root, remote, branch).await?;
    }
    let base = revision(&spot.source, &new.start.name()).await?;
    let branch = spot.branch.clone();
    let mut args: Vec<&OsStr> = Vec::new();
    // A branch made from a remote's would otherwise push to it.
    if matches!(new.start, StartPoint::Remote { .. }) {
        args.push("--no-track".as_ref());
    }
    args.extend([
        "-b".as_ref(),
        branch.as_ref(),
        spot.path.as_os_str(),
        base.as_ref(),
    ]);
    spot.git(&args).await?;
    let origin = match &new.start {
        StartPoint::Local { branch } => branch.clone(),
        StartPoint::Remote { remote, branch } => format!("{remote}/{branch}"),
        StartPoint::Head => checked_out(&spot.source, &base).await,
        StartPoint::Rev { .. } => base.clone(),
    };
    record_origin(&spot.root, &branch, &origin).await;
    Ok(spot.with(base, Some(branch)))
}

/// The branch checked out at `source`, or else `commit`, for a worktree made
/// from where `source` is.
async fn checked_out(source: &Path, commit: &str) -> String {
    match crate::branch::head(source).await {
        Ok(Head::Branch(name)) => name,
        _ => commit.to_string(),
    }
}

/// Keeps what the worktree on `branch` was made from, for its change to be
/// read against. A worktree that cannot keep it is read as one with nothing
/// recorded, which is no reason to undo a worktree that was made.
async fn record_origin(root: &Path, branch: &str, origin: &str) {
    let key = crate::branch::origin_key(branch);
    let _ = command(
        root,
        "git",
        &["config".as_ref(), key.as_ref(), origin.as_ref()],
    )
    .await;
}

/// Makes a worktree of the repository holding `source` at `path`, on the
/// new branch `branch`, starting from `base`, or from the primary checkout's
/// current commit when none is given. A path that is there already, or a
/// branch that exists, is refused and nothing is made: the caller chose both,
/// and neither is taken from another's work.
pub async fn create_at(
    source: &Path,
    path: &Path,
    branch: &str,
    base: Option<&str>,
) -> Result<Worktree> {
    valid_branch(source, branch).await?;
    let source = canonical(source)?;
    let (root, _) = identify(&source).await?;
    if branch_exists(&root, branch).await {
        return Err(format!("the branch {branch} already exists"));
    }
    if exists(path)? {
        return Err(format!("{} is there already", path.display()));
    }
    let primary = primary(&source).await?;
    let origin = match base {
        Some(_) => None,
        None => Some(checked_out(&primary, &revision(&primary, "HEAD").await?).await),
    };
    let base = revision(&primary, base.unwrap_or("HEAD")).await?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    let spot = Spot {
        source,
        root,
        path: path.to_path_buf(),
        branch: branch.to_string(),
    };
    spot.git(&[
        "-b".as_ref(),
        branch.as_ref(),
        spot.path.as_os_str(),
        base.as_ref(),
    ])
    .await?;
    record_origin(&spot.root, branch, origin.as_deref().unwrap_or(&base)).await;
    Ok(spot.with(base, Some(branch.to_string())))
}

/// `branch` as a name git can give a branch.
async fn valid_branch(source: &Path, branch: &str) -> Result<()> {
    let checked = output(
        source,
        "git",
        &[
            "check-ref-format".as_ref(),
            "--branch".as_ref(),
            branch.as_ref(),
        ],
    )
    .await?;
    // `--branch` also understands `@{-1}`, which names no new branch.
    if !checked.status.success() || branch.starts_with('@') || branch.starts_with('-') {
        return Err(format!("{branch} is not a valid branch name"));
    }
    Ok(())
}

/// `branch` of `remote` fetched into the repository at `root`, so a worktree
/// starts where the remote is now.
async fn fetch(root: &Path, remote: &str, branch: &str) -> Result<()> {
    let spec = format!("+refs/heads/{branch}:refs/remotes/{remote}/{branch}");
    command(
        root,
        "git",
        &[
            "fetch".as_ref(),
            "--quiet".as_ref(),
            remote.as_ref(),
            spec.as_ref(),
        ],
    )
    .await
    .map(drop)
    .map_err(|error| format!("cannot fetch {branch} from {remote}: {error}"))
}

async fn branch_exists(root: &Path, branch: &str) -> bool {
    let local = format!("refs/heads/{branch}");
    command(
        root,
        "git",
        &[
            "show-ref".as_ref(),
            "--verify".as_ref(),
            "--quiet".as_ref(),
            local.as_ref(),
        ],
    )
    .await
    .is_ok()
}

/// Makes a worktree of the repository holding `source` on its branch
/// `branch`, as `remote` has it: checks the branch out there, made to
/// track `remote`'s when there is none yet.
pub async fn create_on_branch(source: &Path, branch: &str, remote: &str) -> Result<Worktree> {
    let spot = Spot::find(source, branch, Branch::Existing(branch)).await?;
    let tracked = format!("{remote}/{branch}");
    let local = format!("refs/heads/{branch}");
    let base = revision(&spot.source, &tracked).await?;
    let has = command(
        &spot.root,
        "git",
        &[
            "show-ref".as_ref(),
            "--verify".as_ref(),
            "--quiet".as_ref(),
            local.as_ref(),
        ],
    )
    .await
    .is_ok();
    if has {
        spot.git(&[spot.path.as_os_str(), branch.as_ref()]).await?;
        Ok(spot.with(base, None))
    } else {
        spot.git(&[
            "--track".as_ref(),
            "-b".as_ref(),
            branch.as_ref(),
            spot.path.as_os_str(),
            tracked.as_ref(),
        ])
        .await?;
        Ok(spot.with(base, Some(branch.to_string())))
    }
}

/// Makes a worktree of the repository holding `source` that checks out the
/// branch `start` names, as it is: a local branch, or a remote's, fetched and
/// checked out as the local branch of its name, made to track it where there
/// is none. Git refuses a branch another worktree has checked out.
async fn check_out(source: &Path, start: &StartPoint) -> Result<Worktree> {
    match start {
        StartPoint::Local { branch } => {
            let spot = Spot::find(source, branch, Branch::Existing(branch)).await?;
            let base = revision(&spot.source, branch).await?;
            spot.git(&[spot.path.as_os_str(), branch.as_ref()]).await?;
            Ok(spot.with(base, None))
        }
        StartPoint::Remote { remote, branch } => {
            let (root, _) = identify(&canonical(source)?).await?;
            fetch(&root, remote, branch).await?;
            create_on_branch(source, branch, remote).await
        }
        StartPoint::Head | StartPoint::Rev { .. } => Err(format!(
            "{} is not a branch, so there is nothing to check out",
            start.name()
        )),
    }
}

/// The branch a worktree is made on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Branch<'a> {
    /// One named after its directory, numbered along with it when a branch
    /// has the name.
    Derived,
    /// A new one by this name, which no branch may have.
    New(&'a str),
    /// One that is there, which the worktree checks out.
    Existing(&'a str),
}

/// Where a new worktree goes: a free directory named after it beside the
/// repository's others.
struct Spot {
    source: PathBuf,
    root: PathBuf,
    path: PathBuf,
    /// The branch it is made on.
    branch: String,
}

impl Spot {
    /// A free place for the worktree `name`, with the branch `branch` says.
    async fn find(source: &Path, name: &str, branch: Branch<'_>) -> Result<Self> {
        let source = canonical(source)?;
        let (root, repository) = identify(&source).await?;
        if let Branch::New(branch) = branch
            && branch_exists(&root, branch).await
        {
            return Err(format!("the branch {branch} already exists"));
        }
        let slug = slug(name);
        let parent = destination(&base_directory(&root, &repository).await?)?;
        let mut n = 1;
        let (path, native) = loop {
            let native = match n {
                1 => slug.clone(),
                n => format!("{slug}-{n}"),
            };
            let path = parent.join(&native);
            let free = !exists(&path)?
                && (branch != Branch::Derived || !branch_exists(&root, &native).await);
            if free {
                break (path, native);
            }
            n += 1;
        };
        std::fs::create_dir_all(&parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        Ok(Self {
            source,
            root,
            path,
            branch: match branch {
                Branch::New(branch) | Branch::Existing(branch) => branch.to_string(),
                Branch::Derived => native,
            },
        })
    }

    async fn git(&self, args: &[&OsStr]) -> Result<()> {
        let all: Vec<&OsStr> = ["worktree".as_ref(), "add".as_ref()]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        command(&self.root, "git", &all).await?;
        Ok(())
    }

    fn with(self, base: String, branch: Option<String>) -> Worktree {
        Worktree {
            path: self.path,
            base,
            root: self.root,
            branch,
        }
    }
}

/// Undoes `create` for a worktree nothing has worked in yet: the directory,
/// the worktree, and the branch made for it.
pub async fn remove(worktree: &Worktree) -> Result<()> {
    command(
        &worktree.root,
        "git",
        &[
            "worktree".as_ref(),
            "remove".as_ref(),
            "--force".as_ref(),
            worktree.path.as_os_str(),
        ],
    )
    .await?;
    if let Some(branch) = &worktree.branch {
        command(
            &worktree.root,
            "git",
            &["branch".as_ref(), "-D".as_ref(), branch.as_ref()],
        )
        .await?;
    }

    Ok(())
}

/// Lower-case words joined by dashes, so a session's name can name a directory.
/// `name` as one word of lower case letters and digits joined by hyphens.
pub fn slug(name: &str) -> String {
    let words: Vec<String> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    if words.is_empty() {
        "session".into()
    } else {
        words.join("-")
    }
}

/// The primary checkout of the repository holding `source`: the directory
/// holding its `.git`, which every worktree of it was made from. A bare
/// repository has none, and `source`'s own top directory stands for it.
pub async fn primary(source: &Path) -> Result<PathBuf> {
    let (top, common) = identify(&canonical(source)?).await?;
    Ok(match common.file_name() {
        Some(name) if name == ".git" => common.parent().map_or(top, Path::to_path_buf),
        _ => top,
    })
}

async fn identify(source: &Path) -> Result<(PathBuf, PathBuf)> {
    match Backend::of(source) {
        Some(Backend::Git) => {
            let reported = command(
                source,
                "git",
                &[
                    "rev-parse".as_ref(),
                    "--path-format=absolute".as_ref(),
                    "--show-toplevel".as_ref(),
                    "--git-common-dir".as_ref(),
                ],
            )
            .await?;
            let lines: Vec<_> = reported.lines().collect();
            let [top, common] = lines.as_slice() else {
                return Err("Git did not report its worktree and repository".into());
            };
            Ok((canonical(Path::new(top))?, canonical(Path::new(common))?))
        }
        None => Err(format!(
            "{} is not under version control, so no worktree can be made of it",
            source.display()
        )),
    }
}

async fn output(dir: &Path, program: &str, args: &[&OsStr]) -> Result<std::process::Output> {
    let mut process = tokio::process::Command::new(program);
    process
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        process.env_remove(key);
    }
    tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::program(program));
    tokio::time::timeout(Duration::from_secs(30), process.output())
        .await
        .map_err(|_| format!("{program} timed out"))?
        .map_err(|error| format!("cannot start {program}: {error}"))
}

async fn command(dir: &Path, program: &str, args: &[&OsStr]) -> Result<String> {
    let output = output(dir, program, args).await?;
    if !output.status.success() {
        return Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout).map_err(|_| format!("{program} returned invalid UTF-8"))
}

/// Where new worktrees go: Git's `wt.basedir` when set, otherwise a sibling
/// of the repository named after it.
async fn base_directory(root: &Path, repository: &Path) -> Result<PathBuf> {
    let anchor = (repository.file_name().is_some_and(|name| name == ".git"))
        .then(|| repository.parent())
        .flatten()
        .unwrap_or(root);
    if exists(&root.join(".git"))? {
        let configured = output(
            root,
            "git",
            &[
                "config".as_ref(),
                "--path".as_ref(),
                "--get".as_ref(),
                "wt.basedir".as_ref(),
            ],
        )
        .await?;
        if configured.status.success() {
            let configured = String::from_utf8(configured.stdout)
                .map_err(|_| "the configured worktree base is not UTF-8")?;
            let configured = configured.trim_end_matches('\n');
            if configured.is_empty() || configured.lines().count() != 1 {
                return Err("the configured worktree base must be one nonempty path".into());
            }
            let configured = Path::new(configured);
            return Ok(if configured.is_absolute() {
                configured.into()
            } else {
                anchor.join(configured)
            });
        }
        if configured.status.code() != Some(1) {
            return Err("cannot read the configured worktree base".into());
        }
    }
    Ok(anchor
        .parent()
        .ok_or("the repository has no parent directory")?
        .join(format!(
            "{}-wt",
            anchor.file_name().unwrap_or_default().to_string_lossy()
        )))
}

async fn revision(dir: &Path, requested: &str) -> Result<String> {
    let output = command(
        dir,
        "git",
        &[
            "rev-parse".as_ref(),
            "--verify".as_ref(),
            format!("{requested}^{{commit}}").as_ref(),
        ],
    )
    .await?;
    let values: Vec<_> = output.lines().collect();
    match values.as_slice() {
        [value]
            if matches!(value.len(), 40 | 64)
                && value.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
        {
            Ok((*value).into())
        }
        _ => Err(format!("{requested} does not name exactly one revision")),
    }
}

fn exists(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!("cannot inspect {}: {error}", path.display())),
    }
}

fn canonical(path: &Path) -> Result<PathBuf> {
    tsumugi_sys::fs::canonicalize(path)
        .map_err(|error| format!("cannot resolve {}: {error}", path.display()))
}

/// `path` with its existing part resolved, refused inside VCS metadata.
fn destination(path: &Path) -> Result<PathBuf> {
    let inside_metadata = |path: &Path| {
        path.components()
            .any(|part| matches!(part, Component::Normal(name) if name == ".git" || name == ".jj"))
    };
    if !path.is_absolute() || inside_metadata(path) {
        return Err(format!("{} cannot hold worktrees", path.display()));
    }
    let mut parent = path;
    let mut suffix = Vec::new();
    while !exists(parent)? {
        suffix.push(
            parent
                .file_name()
                .ok_or("the destination has no name")?
                .to_owned(),
        );
        parent = parent.parent().ok_or("the destination has no parent")?;
    }
    let mut resolved = canonical(parent)?;
    for component in suffix.into_iter().rev() {
        resolved.push(component);
    }
    if inside_metadata(&resolved) {
        return Err(format!("{} cannot hold worktrees", resolved.display()));
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use tsumugi_model::{BranchFate, NewWorktree, StartPoint, WorktreeRemoved, WorktreeStanding};

    fn run(dir: &Path, program: &str, args: &[&str]) -> String {
        let output = Command::new(program)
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

    fn git_repository(dir: &Path) -> PathBuf {
        let source = dir.join("api");
        std::fs::create_dir(&source).unwrap();
        run(&source, "git", &["init", "-q", "-b", "main"]);
        std::fs::write(source.join("a.txt"), "a").unwrap();
        run(&source, "git", &["add", "a.txt"]);
        run(&source, "git", &["commit", "-q", "-m", "first"]);
        source
    }

    #[tokio::test]
    async fn a_git_repository_gets_a_worktree_where_git_keeps_them_named_after_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        run(&source, "git", &["config", "wt.basedir", "../trees"]);
        let head = run(&source, "git", &["rev-parse", "HEAD"]);

        let made = create(&source, "Fix the flaky login test", None)
            .await
            .unwrap();

        let trees = tsumugi_sys::fs::canonicalize(dir.path())
            .unwrap()
            .join("trees");
        assert_eq!(made.path, trees.join("fix-the-flaky-login-test"));
        assert_eq!(made.base, head.trim());
        assert!(made.path.join("a.txt").is_file());
    }

    #[tokio::test]
    async fn a_worktree_is_made_where_and_on_the_branch_it_is_asked_for_from_the_primary_checkout()
    {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let head = run(&source, "git", &["rev-parse", "HEAD"]);
        std::fs::write(source.join("a.txt"), "uncommitted").unwrap();
        let at = dir.path().join("task/api");

        let made = create_at(&source, &at, "tsumugi/edit-1a2b", None)
            .await
            .unwrap();

        assert_eq!(made.base, head.trim());
        assert_eq!(made.branch.as_deref(), Some("tsumugi/edit-1a2b"));
        assert_eq!(std::fs::read_to_string(at.join("a.txt")).unwrap(), "a");
        let again = create_at(
            &source,
            &dir.path().join("other"),
            "tsumugi/edit-1a2b",
            None,
        )
        .await;
        assert!(again.unwrap_err().contains("already exists"));
        let taken = create_at(&source, &at, "tsumugi/other", None).await;
        assert!(taken.unwrap_err().contains("there already"));
        assert!(
            create_at(&source, &dir.path().join("x"), "bad..name", None)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_second_worktree_of_the_same_name_gets_a_number() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());

        let first = create(&source, "review", None).await.unwrap();
        let second = create(&source, "review", None).await.unwrap();

        assert_ne!(first.path, second.path);
        assert!(second.path.ends_with("review-2"));
    }

    #[tokio::test]
    async fn colocated_metadata_does_not_change_git_worktree_creation_or_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        std::fs::create_dir(source.join(".jj")).unwrap();
        let head = run(&source, "git", &["rev-parse", "HEAD"]);

        let made = create(&source, "review", None).await.unwrap();

        assert_eq!(made.base, head.trim());
        assert!(made.path.join(".git").is_file());
        remove(&made).await.unwrap();
        assert!(!made.path.exists());
        assert!(
            run(&source, "git", &["branch", "--list", "review"])
                .trim()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_worktree_starts_from_the_revision_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let first = run(&source, "git", &["rev-parse", "HEAD"]);
        std::fs::write(source.join("b.txt"), "b").unwrap();
        run(&source, "git", &["add", "b.txt"]);
        run(&source, "git", &["commit", "-q", "-m", "second"]);

        let made = create(&source, "continue", Some(first.trim()))
            .await
            .unwrap();

        assert_eq!(made.base, first.trim());
        assert!(!made.path.join("b.txt").exists());
    }

    #[tokio::test]
    async fn a_git_worktree_taken_back_leaves_no_directory_worktree_or_branch() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let made = create(&source, "review", None).await.unwrap();

        remove(&made).await.unwrap();

        assert!(!made.path.exists());
        let worktrees = run(&source, "git", &["worktree", "list"]);
        assert!(!worktrees.contains("review"), "{worktrees}");
        let branches = run(&source, "git", &["branch", "--list", "review"]);
        assert!(branches.trim().is_empty(), "{branches}");
    }

    #[tokio::test]
    async fn a_directory_outside_version_control_gets_no_worktree() {
        let dir = crate::testing::outside_repository();

        let refused = create(dir.path(), "anything", None).await.unwrap_err();

        assert!(refused.contains("not under version control"), "{refused}");
    }

    #[test]
    fn a_name_in_words_becomes_a_directory_name() {
        assert_eq!(slug("Review the API!"), "review-the-api");
        assert_eq!(slug("ログイン修正"), "session");
    }

    fn commit_file(dir: &Path, name: &str) {
        std::fs::write(dir.join(name), name).unwrap();
        run(dir, "git", &["add", name]);
        run(dir, "git", &["commit", "-q", "-m", name]);
    }

    fn branch_list(source: &Path) -> String {
        run(source, "git", &["branch", "--format=%(refname:short)"])
    }

    fn worktree_count(source: &Path) -> usize {
        run(source, "git", &["worktree", "list"]).lines().count()
    }

    fn new(name: &str) -> NewWorktree {
        NewWorktree {
            name: name.into(),
            ..NewWorktree::default()
        }
    }

    #[tokio::test]
    async fn a_branch_is_merged_when_the_base_holds_all_its_commits() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let done = create_new(&source, &new("done")).await.unwrap();
        commit_file(&done.path, "d.txt");
        run(
            &source,
            "git",
            &["merge", "-q", "--no-ff", "-m", "m", "done"],
        );
        let open = create_new(&source, &new("open")).await.unwrap();
        commit_file(&open.path, "o.txt");

        let merged = facts(&done.path).await.unwrap();
        let unmerged = facts(&open.path).await.unwrap();

        assert!(merged.merged);
        assert!(!unmerged.merged);
        assert_eq!(
            unmerged.head.as_deref(),
            Some(run(&open.path, "git", &["rev-parse", "HEAD"]).trim())
        );
        assert!(unmerged.last_commit.is_some_and(|t| t > 1_000_000_000));
    }

    #[tokio::test]
    async fn a_branch_is_weighed_against_the_remotes_default_branch_when_it_has_one() {
        let dir = tempfile::tempdir().unwrap();
        let (_, clone) = cloned_with_newer_remote_branch(dir.path());
        let made = create_new(&clone, &new("topic-work")).await.unwrap();
        commit_file(&made.path, "t.txt");
        // The checkout's own branch moves on, which says nothing of the
        // remote's default branch.
        run(&clone, "git", &["merge", "-q", "--ff-only", "topic-work"]);

        assert!(!facts(&made.path).await.unwrap().merged);
    }

    #[tokio::test]
    async fn a_branch_with_no_commit_of_its_own_is_merged() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let made = create_new(&source, &new("fresh")).await.unwrap();

        assert!(facts(&made.path).await.unwrap().merged);
    }

    #[tokio::test]
    async fn a_branch_named_for_the_worktree_is_made_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let mut asked = new("Fix login");
        asked.branch = Some("feat/login".into());

        let made = create_new(&source, &asked).await.unwrap();

        assert!(made.path.ends_with("fix-login"));
        assert!(branch_list(&source).lines().any(|b| b == "feat/login"));
        let head = run(&made.path, "git", &["branch", "--show-current"]);
        assert_eq!(head.trim(), "feat/login");
    }

    #[tokio::test]
    async fn a_branch_that_exists_is_refused_and_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        run(&source, "git", &["branch", "taken"]);
        let mut asked = new("review");
        asked.branch = Some("taken".into());

        let refused = create_new(&source, &asked).await.unwrap_err();

        assert!(refused.contains("already exists"), "{refused}");
        assert_eq!(worktree_count(&source), 1);
        let parent = tsumugi_sys::fs::canonicalize(dir.path()).unwrap();
        assert!(!parent.join("api-wt").join("review").exists());
    }

    #[tokio::test]
    async fn a_branch_name_git_cannot_hold_is_refused_before_anything_is_made() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        for bad in ["a b", "x..y", "-dash", "ends.lock", "/lead"] {
            let mut asked = new("review");
            asked.branch = Some(bad.into());
            let refused = create_new(&source, &asked).await.unwrap_err();
            assert!(
                refused.contains("not a valid branch name"),
                "{bad}: {refused}"
            );
        }
        assert_eq!(worktree_count(&source), 1);
    }

    #[tokio::test]
    async fn the_branch_made_for_a_name_is_numbered_when_a_branch_has_it_already() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        run(&source, "git", &["branch", "review"]);

        let made = create_new(&source, &new("review")).await.unwrap();

        assert!(made.path.ends_with("review-2"));
        let head = run(&made.path, "git", &["branch", "--show-current"]);
        assert_eq!(head.trim(), "review-2");
    }

    #[tokio::test]
    async fn a_local_branch_is_where_a_worktree_starts_when_it_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        run(&source, "git", &["branch", "older"]);
        commit_file(&source, "b.txt");
        let mut asked = new("from-older");
        asked.start = StartPoint::Local {
            branch: "older".into(),
        };

        let made = create_new(&source, &asked).await.unwrap();

        assert!(!made.path.join("b.txt").exists());
        assert!(made.path.join("a.txt").exists());
    }

    /// A clone of a repository `origin`, which has `feature` one commit
    /// ahead of what the clone knows.
    fn cloned_with_newer_remote_branch(dir: &Path) -> (PathBuf, PathBuf) {
        let origin = git_repository(dir);
        run(&origin, "git", &["branch", "feature"]);
        let clone = dir.join("clone");
        run(
            dir,
            "git",
            &[
                "clone",
                "-q",
                origin.to_str().unwrap(),
                clone.to_str().unwrap(),
            ],
        );
        run(&origin, "git", &["checkout", "-q", "feature"]);
        commit_file(&origin, "feature.txt");
        run(&origin, "git", &["checkout", "-q", "main"]);
        (origin, clone)
    }

    #[tokio::test]
    async fn a_remote_branch_is_fetched_before_a_worktree_starts_there_and_is_not_tracked() {
        let dir = tempfile::tempdir().unwrap();
        let (origin, clone) = cloned_with_newer_remote_branch(dir.path());
        let tip = run(&origin, "git", &["rev-parse", "feature"]);
        let mut asked = new("try-feature");
        asked.start = StartPoint::Remote {
            remote: "origin".into(),
            branch: "feature".into(),
        };

        let made = create_new(&clone, &asked).await.unwrap();

        assert_eq!(made.base, tip.trim());
        assert!(made.path.join("feature.txt").exists());
        let upstream = Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "try-feature@{upstream}"])
            .current_dir(&made.path)
            .output()
            .unwrap();
        assert!(
            !upstream.status.success(),
            "it must not push to the remote's branch"
        );
    }

    #[tokio::test]
    async fn a_remote_branch_that_cannot_be_fetched_makes_no_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let mut asked = new("nowhere");
        asked.start = StartPoint::Remote {
            remote: "origin".into(),
            branch: "feature".into(),
        };

        let refused = create_new(&source, &asked).await.unwrap_err();

        assert!(refused.contains("fetch"), "{refused}");
        assert_eq!(worktree_count(&source), 1);
        assert_eq!(branch_list(&source).trim(), "main");
    }

    #[tokio::test]
    async fn a_start_that_is_no_revision_makes_no_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let mut asked = new("nowhere");
        asked.start = StartPoint::Rev {
            rev: "not-a-commit".into(),
        };

        assert!(create_new(&source, &asked).await.is_err());
        assert_eq!(worktree_count(&source), 1);
        assert_eq!(branch_list(&source).trim(), "main");
    }

    #[tokio::test]
    async fn the_places_a_worktree_may_start_list_head_then_local_then_remote_branches() {
        let dir = tempfile::tempdir().unwrap();
        let (_, clone) = cloned_with_newer_remote_branch(dir.path());
        run(&clone, "git", &["branch", "topic"]);

        let listed = starts(&clone).await.unwrap();

        let points: Vec<_> = listed.iter().map(|c| c.point.clone()).collect();
        assert_eq!(points[0], StartPoint::Head);
        let local = |b: &str| StartPoint::Local { branch: b.into() };
        let remote = |b: &str| StartPoint::Remote {
            remote: "origin".into(),
            branch: b.into(),
        };
        assert!(points.contains(&local("main")));
        assert!(points.contains(&local("topic")));
        assert!(points.contains(&remote("feature")));
        // origin/HEAD only points at another branch.
        assert!(!points.contains(&remote("HEAD")));
        let first_remote = points
            .iter()
            .position(|p| matches!(p, StartPoint::Remote { .. }));
        let last_local = points
            .iter()
            .rposition(|p| matches!(p, StartPoint::Local { .. }));
        assert!(last_local < first_remote);
        assert_eq!(listed[0].subject, "first");
    }

    #[tokio::test]
    async fn a_clean_worktree_stands_with_nothing_to_lose() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let made = create_new(&source, &new("clean")).await.unwrap();

        let standing = standing(&made.path).await.unwrap();

        assert_eq!(
            standing,
            WorktreeStanding {
                branch: Some("clean".into()),
                ..WorktreeStanding::default()
            }
        );
        assert!(!standing.dirty());
    }

    #[tokio::test]
    async fn changed_and_untracked_files_and_unmerged_commits_are_counted() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let made = create_new(&source, &new("busy")).await.unwrap();
        std::fs::write(made.path.join("a.txt"), "changed").unwrap();
        std::fs::write(made.path.join("new.txt"), "new").unwrap();
        commit_file(&made.path, "c.txt");

        let standing = standing(&made.path).await.unwrap();

        assert_eq!(standing.changed, 2);
        assert_eq!(standing.unmerged, 1);
        assert!(standing.dirty());
        assert!(!standing.main);
    }

    #[tokio::test]
    async fn commits_no_remote_has_are_unpushed_where_a_remote_exists() {
        let dir = tempfile::tempdir().unwrap();
        let (_, clone) = cloned_with_newer_remote_branch(dir.path());
        let made = create_new(&clone, &new("local-work")).await.unwrap();
        commit_file(&made.path, "c.txt");

        let standing = standing(&made.path).await.unwrap();

        assert_eq!(standing.unpushed, 1);
    }

    #[tokio::test]
    async fn the_main_checkout_stands_as_main() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());

        assert!(standing(&source).await.unwrap().main);
    }

    #[tokio::test]
    async fn a_clean_worktree_is_deleted_with_its_merged_branch() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let made = create_new(&source, &new("done")).await.unwrap();

        let removed = delete(&made.path, false, BranchFate::Delete).await.unwrap();

        assert_eq!(removed, WorktreeRemoved::default());
        assert!(!made.path.exists());
        assert_eq!(worktree_count(&source), 1);
        assert_eq!(branch_list(&source).trim(), "main");
    }

    #[tokio::test]
    async fn a_branch_with_unmerged_commits_is_left_when_deleting_it_would_lose_them() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let made = create_new(&source, &new("wip")).await.unwrap();
        commit_file(&made.path, "c.txt");

        let removed = delete(&made.path, false, BranchFate::Delete).await.unwrap();

        assert!(!made.path.exists());
        let kept = removed.kept.expect("the branch stays");
        assert_eq!(kept.name, "wip");
        assert!(kept.why.contains("not fully merged"), "{}", kept.why);
        assert!(branch_list(&source).lines().any(|b| b == "wip"));
    }

    #[tokio::test]
    async fn a_branch_is_kept_when_asked_and_deleted_whole_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let kept = create_new(&source, &new("kept")).await.unwrap();
        let gone = create_new(&source, &new("gone")).await.unwrap();
        commit_file(&gone.path, "c.txt");

        let first = delete(&kept.path, false, BranchFate::Keep).await.unwrap();
        let second = delete(&gone.path, false, BranchFate::DeleteUnmerged)
            .await
            .unwrap();

        assert_eq!(first.kept, None);
        assert_eq!(second.kept, None);
        let branches = branch_list(&source);
        assert!(branches.lines().any(|b| b == "kept"));
        assert!(!branches.lines().any(|b| b == "gone"));
    }

    #[tokio::test]
    async fn a_dirty_worktree_is_not_deleted_unless_forced() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let made = create_new(&source, &new("dirty")).await.unwrap();
        std::fs::write(made.path.join("work.txt"), "precious").unwrap();

        let refused = delete(&made.path, false, BranchFate::Keep)
            .await
            .unwrap_err();

        assert!(refused.contains("force"), "{refused}");
        assert_eq!(
            std::fs::read_to_string(made.path.join("work.txt")).unwrap(),
            "precious"
        );
        delete(&made.path, true, BranchFate::Keep).await.unwrap();
        assert!(!made.path.exists());
    }

    #[tokio::test]
    async fn the_main_checkout_is_never_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());

        let refused = delete(&source, true, BranchFate::DeleteUnmerged)
            .await
            .unwrap_err();

        assert!(refused.contains("main checkout"), "{refused}");
        assert!(source.join("a.txt").exists());
        assert_eq!(branch_list(&source).trim(), "main");
    }

    #[tokio::test]
    async fn a_locked_worktree_is_not_deleted_even_when_forced() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let made = create_new(&source, &new("locked")).await.unwrap();
        run(
            &source,
            "git",
            &["worktree", "lock", made.path.to_str().unwrap()],
        );

        let refused = delete(&made.path, true, BranchFate::Delete)
            .await
            .unwrap_err();

        assert!(refused.contains("locked"), "{refused}");
        assert!(made.path.exists());
    }

    #[tokio::test]
    async fn a_pin_is_a_git_lock_that_survives_until_unpinned() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let made = create_new(&source, &new("keep")).await.unwrap();

        set_pinned(&made.path, true).await.unwrap();
        set_pinned(&made.path, true).await.unwrap();
        let pinned = standing(&made.path).await.unwrap();
        assert!(pinned.locked && pinned.pinned);
        assert!(all(&source).await.unwrap()[1].locked);
        assert!(delete(&made.path, true, BranchFate::Keep).await.is_err());

        set_pinned(&made.path, false).await.unwrap();
        set_pinned(&made.path, false).await.unwrap();
        let unpinned = standing(&made.path).await.unwrap();
        assert!(!unpinned.locked && !unpinned.pinned);
        delete(&made.path, false, BranchFate::Keep).await.unwrap();
    }

    #[tokio::test]
    async fn pinning_does_not_replace_or_remove_an_independent_git_lock() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let made = create_new(&source, &new("external-lock")).await.unwrap();
        let path = made.path.to_str().unwrap();
        run(
            &source,
            "git",
            &["worktree", "lock", "--reason", "offline\nreview", path],
        );

        assert!(set_pinned(&made.path, true).await.is_err());
        assert!(set_pinned(&made.path, false).await.is_err());
        let exterior = standing(&made.path).await.unwrap();
        assert!(exterior.locked && !exterior.pinned);
        assert!(set_pinned(&source, true).await.is_err());
    }

    fn checking_out(start: StartPoint) -> NewWorktree {
        NewWorktree {
            name: start.name(),
            start,
            checkout: true,
            ..NewWorktree::default()
        }
    }

    fn branch_of(path: &Path) -> String {
        run(path, "git", &["branch", "--show-current"])
            .trim()
            .to_string()
    }

    /// What was recorded as where the worktree on `branch` was made from.
    fn origin_of(dir: &Path, branch: &str) -> Option<String> {
        let out = Command::new("git")
            .args(["config", "--get", &crate::branch::origin_key(branch)])
            .current_dir(dir)
            .output()
            .unwrap();
        out.status
            .success()
            .then(|| String::from_utf8(out.stdout).unwrap().trim().to_string())
    }

    #[tokio::test]
    async fn a_worktree_made_from_a_local_branch_records_the_branch_it_was_made_from() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        run(&source, "git", &["branch", "parent"]);
        let mut asked = new("child");
        asked.start = StartPoint::Local {
            branch: "parent".into(),
        };

        let made = create_new(&source, &asked).await.unwrap();

        assert_eq!(origin_of(&source, "child").as_deref(), Some("parent"));
        assert_eq!(branch_of(&made.path), "child");
    }

    #[tokio::test]
    async fn a_worktree_made_from_a_checkout_on_a_branch_records_that_branch() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        run(&source, "git", &["switch", "-q", "-c", "task"]);

        create_new(&source, &new("child")).await.unwrap();

        assert_eq!(origin_of(&source, "child").as_deref(), Some("task"));
    }

    #[tokio::test]
    async fn a_worktree_made_from_a_detached_checkout_or_a_revision_records_the_commit() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let first = run(&source, "git", &["rev-parse", "HEAD"]);
        commit_file(&source, "b.txt");
        let mut asked = new("by-rev");
        asked.start = StartPoint::Rev {
            rev: "main~1".into(),
        };
        create_new(&source, &asked).await.unwrap();
        run(&source, "git", &["checkout", "-q", "--detach"]);

        create_new(&source, &new("detached")).await.unwrap();

        assert_eq!(origin_of(&source, "by-rev").as_deref(), Some(first.trim()));
        let head = run(&source, "git", &["rev-parse", "HEAD"]);
        assert_eq!(origin_of(&source, "detached").as_deref(), Some(head.trim()));
    }

    #[tokio::test]
    async fn a_worktree_made_from_a_remote_branch_records_the_remote_branch() {
        let dir = tempfile::tempdir().unwrap();
        let (_origin, clone) = cloned_with_newer_remote_branch(dir.path());
        let mut asked = new("try-feature");
        asked.start = StartPoint::Remote {
            remote: "origin".into(),
            branch: "feature".into(),
        };

        create_new(&clone, &asked).await.unwrap();

        assert_eq!(
            origin_of(&clone, "try-feature").as_deref(),
            Some("origin/feature")
        );
    }

    #[tokio::test]
    async fn a_worktree_made_at_a_path_records_where_it_was_made_from() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        let head = run(&source, "git", &["rev-parse", "HEAD"]);
        create_at(&source, &dir.path().join("one"), "one", None)
            .await
            .unwrap();
        create_at(&source, &dir.path().join("two"), "two", Some(head.trim()))
            .await
            .unwrap();

        assert_eq!(origin_of(&source, "one").as_deref(), Some("main"));
        assert_eq!(origin_of(&source, "two").as_deref(), Some(head.trim()));
    }

    #[tokio::test]
    async fn a_branch_checked_out_as_it_is_records_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        run(&source, "git", &["branch", "topic"]);

        create_new(
            &source,
            &checking_out(StartPoint::Local {
                branch: "topic".into(),
            }),
        )
        .await
        .unwrap();

        assert_eq!(origin_of(&source, "topic"), None);
    }

    #[tokio::test]
    async fn a_local_branch_is_checked_out_in_a_worktree_of_its_own_without_a_new_branch() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        run(&source, "git", &["branch", "topic"]);
        let before = run(&source, "git", &["branch", "--list"]);

        let made = create_new(
            &source,
            &checking_out(StartPoint::Local {
                branch: "topic".into(),
            }),
        )
        .await
        .unwrap();

        assert_eq!(branch_of(&made.path), "topic");
        assert_eq!(
            run(&source, "git", &["branch", "--list"]).lines().count(),
            before.lines().count()
        );
        assert_eq!(
            made.branch, None,
            "the branch it checked out is not its own to remove"
        );
    }

    #[tokio::test]
    async fn a_remote_branch_is_checked_out_as_a_local_one_that_tracks_it() {
        let dir = tempfile::tempdir().unwrap();
        let (origin, clone) = cloned_with_newer_remote_branch(dir.path());
        let tip = run(&origin, "git", &["rev-parse", "feature"]);

        let made = create_new(
            &clone,
            &checking_out(StartPoint::Remote {
                remote: "origin".into(),
                branch: "feature".into(),
            }),
        )
        .await
        .unwrap();

        assert_eq!(branch_of(&made.path), "feature");
        assert_eq!(run(&made.path, "git", &["rev-parse", "HEAD"]), tip);
        assert_eq!(
            run(
                &made.path,
                "git",
                &["rev-parse", "--abbrev-ref", "@{upstream}"]
            )
            .trim(),
            "origin/feature"
        );
    }

    #[tokio::test]
    async fn a_branch_checked_out_elsewhere_or_a_commit_gets_no_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());

        let taken = create_new(
            &source,
            &checking_out(StartPoint::Local {
                branch: "main".into(),
            }),
        )
        .await;
        let commit = create_new(&source, &checking_out(StartPoint::Head)).await;

        assert!(taken.is_err());
        assert!(commit.is_err());
        assert_eq!(
            run(&source, "git", &["worktree", "list"]).lines().count(),
            1
        );
    }

    #[tokio::test]
    async fn the_branches_listed_say_where_each_local_one_is_checked_out() {
        let dir = tempfile::tempdir().unwrap();
        let source = git_repository(dir.path());
        run(&source, "git", &["branch", "topic"]);
        let made = create_new(&source, &new("other")).await.unwrap();

        let listed = starts(&source).await.unwrap();
        let at = |branch: &str| {
            listed
                .iter()
                .find(|c| {
                    c.point
                        == StartPoint::Local {
                            branch: branch.into(),
                        }
                })
                .map(|c| c.checked_out.clone().map(|p| p.canonicalize().unwrap()))
        };

        assert_eq!(at("main"), Some(Some(source.canonicalize().unwrap())));
        assert_eq!(at("other"), Some(Some(made.path.canonicalize().unwrap())));
        assert_eq!(at("topic"), Some(None));
    }

    #[tokio::test]
    async fn a_directory_that_is_no_worktree_is_not_deleted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("keep.txt"), "x").unwrap();

        assert!(delete(dir.path(), true, BranchFate::Delete).await.is_err());
        assert!(dir.path().join("keep.txt").exists());
    }
}
