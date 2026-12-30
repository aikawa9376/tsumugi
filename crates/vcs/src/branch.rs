//! Where a worktree's branch stands: what HEAD is, what Git began in it and
//! has not finished, and how the branch compares with its base, the branch
//! it will be merged into.

use std::path::Path;

use tsumugi_model::StartPoint;
use tsumugi_model::repository::{Branch, Compared, Comparison, Head, Operation, Rev, Standing};

use crate::Error;
use crate::git::{UNQUOTED, git_long_read, git_read, git_write, parse_name_status};

/// The refs tried as the base, in order, when none was chosen and the remote
/// does not say which branch is its default.
pub(crate) const DEFAULT_BASES: [&str; 4] = ["origin/main", "origin/master", "main", "master"];

/// What HEAD is: the branch checked out, or else the commit.
pub async fn head(path: &Path) -> Result<Head, Error> {
    if let Ok(branch) = git_read(path, &["symbolic-ref", "--quiet", "--short", "HEAD"]).await {
        return Ok(Head::Branch(branch.trim().to_string()));
    }
    let short = git_read(path, &["rev-parse", "--short", "HEAD"]).await?;
    Ok(Head::Detached(short.trim().to_string()))
}

/// What Git began in the worktree and has not finished. The directories of a
/// rebase outlive the moments its `REBASE_HEAD` is there, so they tell it.
pub async fn operation(path: &Path) -> Option<Operation> {
    let dir = git_read(path, &["rev-parse", "--absolute-git-dir"])
        .await
        .ok()?;
    let dir = Path::new(dir.trim());
    let there = |name: &str| dir.join(name).exists();
    if there("MERGE_HEAD") {
        Some(Operation::Merge)
    } else if there("rebase-merge") || there("rebase-apply") {
        Some(Operation::Rebase)
    } else if there("CHERRY_PICK_HEAD") {
        Some(Operation::CherryPick)
    } else if there("REVERT_HEAD") {
        Some(Operation::Revert)
    } else {
        None
    }
}

/// Switches the checkout at `path` to the branch `to` names: a local
/// branch, or a remote's, checked out as the local branch of its name, made
/// to track it where there is none. Refused while the checkout has
/// uncommitted changes or an operation Git has not finished, so nothing in
/// it is carried over or lost; Git refuses a branch another worktree has
/// checked out.
pub async fn switch(path: &Path, to: &StartPoint) -> Result<(), String> {
    if let Some(operation) = operation(path).await {
        return Err(format!(
            "a {} is unfinished here; finish or abort it first",
            operation.name()
        ));
    }
    let changed = git_long_read(path, &["status", "--porcelain", "--untracked-files=no"])
        .await
        .map_err(|e| e.to_string())?;
    if !changed.trim().is_empty() {
        return Err("there are uncommitted changes here; commit or stash them first".into());
    }
    let args: Vec<String> = match to {
        StartPoint::Local { branch } => vec![branch.clone()],
        StartPoint::Remote { remote, branch } => {
            let local = format!("refs/heads/{branch}");
            if git_read(path, &["show-ref", "--verify", "--quiet", &local])
                .await
                .is_ok()
            {
                vec![branch.clone()]
            } else {
                vec!["--track".into(), format!("{remote}/{branch}")]
            }
        }
        StartPoint::Head | StartPoint::Rev { .. } => {
            return Err(format!("{} is not a branch", to.name()));
        }
    };
    let mut all = vec!["switch", "--quiet"];
    all.extend(args.iter().map(String::as_str));
    git_write(path, &all)
        .await
        .map(drop)
        .map_err(|e| e.to_string())
}

/// The base the user chose for `branch`.
pub async fn chosen(path: &Path, branch: &str) -> Option<String> {
    let key = base_key(branch);
    git_read(path, &["config", "--get", &key])
        .await
        .ok()
        .map(|base| base.trim().to_string())
        .filter(|base| !base.is_empty())
}

/// The configuration key that keeps the base chosen for `branch`.
pub(crate) fn base_key(branch: &str) -> String {
    format!("branch.{branch}.tsumugiBase")
}

/// The configuration key that keeps what the worktree on `branch` was made
/// from, apart from the base chosen, which clearing goes back to.
pub(crate) fn origin_key(branch: &str) -> String {
    format!("branch.{branch}.tsumugiOriginBase")
}

/// Whether `rev` names a commit of the repository.
pub(crate) async fn resolves(path: &Path, rev: &str) -> bool {
    if rev.starts_with('-') {
        return false;
    }
    let commit = format!("{rev}^{{commit}}");
    git_read(path, &["rev-parse", "--verify", "--quiet", &commit])
        .await
        .is_ok()
}

/// Where the worktree on `branch` was made from, when Tsumugi recorded it
/// and it is still there.
async fn made_from(path: &Path, branch: &str) -> Option<String> {
    let key = origin_key(branch);
    let origin = git_read(path, &["config", "--get", &key]).await.ok()?;
    let origin = origin.trim();
    (!origin.is_empty() && resolves(path, origin).await).then(|| origin.to_string())
}

/// The branch the main checkout has checked out, which the worktree on
/// `branch` is merged into.
async fn main_branch(path: &Path, branch: Option<&str>) -> Option<String> {
    let primary = crate::worktree::primary(path).await.ok()?;
    let Head::Branch(name) = head(&primary).await.ok()? else {
        return None;
    };
    (Some(name.as_str()) != branch && resolves(path, &name).await).then_some(name)
}

/// The base to compare with when none was chosen: the remote's default
/// branch, or the first of the usual names that exists.
async fn found_base(path: &Path) -> Option<String> {
    if let Ok(head) = git_read(
        path,
        &[
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
    )
    .await
    {
        let head = head.trim();
        if resolves(path, head).await {
            return Some(head.to_string());
        }
    }
    for name in DEFAULT_BASES {
        if resolves(path, name).await {
            return Some(name.to_string());
        }
    }
    None
}

/// The base of the worktree at `path`: the one chosen, else where it was made
/// from, else the branch the main checkout has, else the one found.
pub(crate) async fn base_ref(path: &Path) -> Option<String> {
    let branch = match head(path).await {
        Ok(Head::Branch(name)) => Some(name),
        _ => None,
    };
    if let Some(name) = &branch
        && let Some(base) = chosen(path, name).await
    {
        return Some(base);
    }
    default_base(path, branch.as_deref()).await
}

async fn default_base(path: &Path, branch: Option<&str>) -> Option<String> {
    if let Some(name) = branch
        && let Some(base) = made_from(path, name).await
    {
        return Some(base);
    }
    if let Some(base) = main_branch(path, branch).await {
        return Some(base);
    }
    found_base(path).await
}

fn empty(status: Compared, base: Option<String>) -> Comparison {
    Comparison {
        status,
        base,
        merge_base: None,
        ahead: 0,
        behind: 0,
        added: 0,
        removed: 0,
        files: Vec::new(),
    }
}

/// The lines added and taken out, summed over `git diff --numstat`; a binary
/// file, printed with dashes, counts none.
fn totals(numstat: &str) -> (usize, usize) {
    numstat.lines().fold((0, 0), |(added, removed), line| {
        let mut fields = line.split('\t');
        let number = |field: Option<&str>| field.and_then(|f| f.parse::<usize>().ok()).unwrap_or(0);
        (
            added + number(fields.next()),
            removed + number(fields.next()),
        )
    })
}

/// How the branch checked out compares with `base`, or with the base the
/// worktree has when none is given ([`base_ref`]): what it committed since it parted from it, and how many
/// commits each has that the other lacks. Nothing in the worktree is read,
/// so what is only edited is not counted.
pub async fn compare(path: &Path, base: Option<&str>) -> Comparison {
    let base = match base {
        Some(base) => Some(base.to_string()),
        None => base_ref(path).await,
    };
    let Some(base) = base else {
        return empty(
            Compared::NoBase(
                "no base branch was found: none is chosen, and neither origin's default branch nor main nor master exists".into(),
            ),
            None,
        );
    };
    let named = Some(base.clone());
    let base_resolves = resolves(path, &base).await;
    if git_read(path, &["rev-parse", "--verify", "--quiet", "HEAD"])
        .await
        .is_err()
    {
        // A branch with no commit has nothing to compare, but its base,
        // which is there, is not to blame.
        return if base_resolves {
            empty(Compared::Ready, named)
        } else {
            empty(Compared::Unborn, named)
        };
    }
    if !base_resolves {
        return empty(
            Compared::NoBase(format!("{base} does not name a commit in this repository")),
            named,
        );
    }
    let merge_base = match git_long_read(path, &["merge-base", &base, "HEAD"]).await {
        Ok(found) => found.trim().to_string(),
        Err(_) => {
            let shallow = git_read(path, &["rev-parse", "--is-shallow-repository"])
                .await
                .is_ok_and(|out| out.trim() == "true");
            let why = if shallow {
                format!(
                    "this branch and {base} share no commit in this shallow clone; fetch more history to compare them"
                )
            } else {
                format!("this branch and {base} share no commit")
            };
            return empty(Compared::Unrelated(why), named);
        }
    };
    match read(path, &base, &merge_base).await {
        Ok(read) => Comparison {
            status: Compared::Ready,
            base: named,
            merge_base: Some(merge_base),
            ..read
        },
        Err(e) => empty(Compared::Failed(e.to_string()), named),
    }
}

async fn counts(path: &Path, base: &str) -> Result<(usize, usize), Error> {
    let range = format!("{base}...HEAD");
    let counts = git_long_read(path, &["rev-list", "--left-right", "--count", &range]).await?;
    let mut counts = counts.split_whitespace().map(|n| n.parse().unwrap_or(0));
    let (behind, ahead) = (counts.next().unwrap_or(0), counts.next().unwrap_or(0));
    Ok((ahead, behind))
}

async fn read(path: &Path, base: &str, merge_base: &str) -> Result<Comparison, Error> {
    let (ahead, behind) = counts(path, base).await?;
    let files = git_long_read(
        path,
        &[
            "-c",
            UNQUOTED,
            "diff",
            "--name-status",
            "-z",
            "-M",
            "--no-ext-diff",
            merge_base,
            "HEAD",
            "--",
        ],
    )
    .await?;
    let numstat = git_long_read(
        path,
        &[
            "diff",
            "--numstat",
            "-M",
            "--no-ext-diff",
            merge_base,
            "HEAD",
            "--",
        ],
    )
    .await?;
    let (added, removed) = totals(&numstat);
    Ok(Comparison {
        status: Compared::Ready,
        base: None,
        merge_base: None,
        ahead,
        behind,
        added,
        removed,
        files: parse_name_status(&files),
    })
}

/// Whether `path` is the main checkout, where `.git` is the repository itself
/// and not a worktree's file in it.
pub(crate) async fn is_main(path: &Path) -> bool {
    let Ok(dirs) = git_read(
        path,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-dir",
            "--git-common-dir",
        ],
    )
    .await
    else {
        return false;
    };
    let mut dirs = dirs.lines();
    matches!((dirs.next(), dirs.next()), (Some(own), Some(common)) if own == common)
}

/// The branch of the worktree, or nothing where it is to be read as its
/// uncommitted changes alone: the main checkout with no base chosen, which
/// has no base to be ahead of.
async fn based(path: &Path) -> Option<Branch> {
    let branch = branch(path).await.ok()?;
    if branch.chosen.is_none() && is_main(path).await {
        return None;
    }
    Some(branch)
}

/// How the worktree stands against its branch's base, or nothing where the
/// branch cannot be compared or is the main checkout with no base chosen.
pub async fn standing(path: &Path, index: &mut TotalsIndex) -> Option<Standing> {
    if crate::outside_git(path) {
        return None;
    }
    let branch = match head(path).await.ok()? {
        Head::Branch(name) => Some(name),
        Head::Detached(_) => None,
    };
    let chosen = match &branch {
        Some(name) => chosen(path, name).await,
        None => None,
    };
    let base = match chosen {
        Some(base) => base,
        None if is_main(path).await => return None,
        None => default_base(path, branch.as_deref()).await?,
    };
    if base.starts_with('-') {
        return None;
    }
    let merge_base = git_long_read(path, &["merge-base", &base, "HEAD"])
        .await
        .ok()?;
    let (ahead, behind) = counts(path, &base).await.ok()?;
    let mut standing = Standing {
        merge_base: merge_base.trim().to_owned(),
        ahead,
        behind,
        added: 0,
        removed: 0,
    };
    refresh_totals(path, &mut standing, index).await?;
    Some(standing)
}

/// Files written in the second the index was are read whole each time.
const SETTLED: std::time::Duration = std::time::Duration::from_secs(2);

/// Kept by the watcher for as long as it lists this worktree.
#[derive(Default)]
pub struct TotalsIndex(Option<TotalsCopy>);

struct TotalsCopy {
    stamp: crate::RepositoryStamp,
    dir: tempfile::TempDir,
    /// Refreshed late enough to serve until the repository changes.
    settled: bool,
}

impl TotalsIndex {
    async fn refreshed(&mut self, path: &Path) -> Option<std::path::PathBuf> {
        let stamp = crate::repository_stamp(path)?;
        if let Some(copy) = &self.0
            && copy.settled
            && copy.stamp == stamp
            && copy.dir.path().join("index").is_file()
        {
            return Some(copy.dir.path().join("index"));
        }
        self.0 = None;
        let source = git_read(
            path,
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        )
        .await
        .ok()?;
        let dir = tempfile::tempdir().ok()?;
        let copy = dir.path().join("index");
        let mut original = std::fs::File::open(source.trim_end()).ok()?;
        // A newer timestamp could hide a same-size edit made at checkout time
        // from Git's racy-index check.
        let modified = original.metadata().ok()?.modified().ok()?;
        let settled = modified.elapsed().is_ok_and(|age| age >= SETTLED);
        let mut file = std::fs::File::create(&copy).ok()?;
        std::io::copy(&mut original, &mut file).ok()?;
        file.set_modified(modified).ok()?;
        drop(file);

        // Resolve shared entries while the original Git directory is still
        // available. Keep subsequent reads independent of sharedindex expiry.
        let mut refresh = crate::command(
            "git",
            &[
                "-c",
                "core.splitIndex=false",
                "update-index",
                "-q",
                "--refresh",
                "--no-split-index",
            ],
            Some(path),
        );
        refresh.env("GIT_INDEX_FILE", &copy);
        crate::read_bytes("git", &mut refresh, crate::WRITE_LIMIT)
            .await
            .ok()?;
        if crate::repository_stamp(path).as_ref() != Some(&stamp) {
            return None;
        }
        self.0 = Some(TotalsCopy {
            stamp,
            dir,
            settled,
        });
        Some(copy)
    }
}

pub async fn refresh_totals(
    path: &Path,
    standing: &mut Standing,
    index: &mut TotalsIndex,
) -> Option<()> {
    // Even with optional locks disabled, diff can write back stat changes.
    // Disable that also on the fallback path when no copy could be made.
    let mut diff = crate::command(
        "git",
        &[
            "-c",
            "diff.autoRefreshIndex=false",
            "diff",
            "--numstat",
            "-M",
            "--no-ext-diff",
            &standing.merge_base,
            "--",
        ],
        Some(path),
    );
    if let Some(copy) = index.refreshed(path).await {
        diff.env("GIT_INDEX_FILE", copy);
    }
    let numstat = crate::run_output_with_limit("git", &mut diff, crate::WRITE_LIMIT)
        .await
        .ok()?;
    (standing.added, standing.removed) = totals(&numstat);
    Some(())
}

/// The change a worktree is read as by default, and what to call it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Basis {
    pub rev: Rev,
    /// The base it is read against, none for the uncommitted changes alone.
    pub base: Option<String>,
}

impl Basis {
    /// What is not committed, whatever the base.
    pub fn uncommitted() -> Self {
        Self {
            rev: Rev::WorkingCopy,
            base: None,
        }
    }

    /// What to call the change: `vs <base>`, or `uncommitted`.
    pub fn label(&self) -> String {
        match &self.base {
            Some(base) => format!("vs {base}"),
            None => "uncommitted".into(),
        }
    }
}

/// The change every reader of the worktree at `path` takes by default: the
/// worktree against the commit it parted from its base at, or its
/// uncommitted changes alone where it has no base to compare with.
pub async fn basis(path: &Path) -> Basis {
    let Some(comparison) = based(path).await.map(|branch| branch.comparison) else {
        return Basis::uncommitted();
    };
    match comparison.merge_base {
        Some(merge_base) => Basis {
            rev: Rev::Base(merge_base),
            base: comparison.base,
        },
        None => Basis::uncommitted(),
    }
}

/// Where the branch of the worktree stands.
pub async fn branch(path: &Path) -> Result<Branch, Error> {
    let head = head(path).await?;
    let chosen = match &head {
        Head::Branch(name) => chosen(path, name).await,
        Head::Detached(_) => None,
    };
    let comparison = compare(path, chosen.as_deref()).await;
    Ok(Branch {
        head,
        operation: operation(path).await,
        chosen,
        comparison,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::repository::{Change, Rev};

    fn git_in(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=a", "-c", "user.email=a@b"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        git_in(dir.path(), &["init", "-q", "-b", "main"]);
        dir
    }

    fn commit(dir: &Path, name: &str, text: &str) {
        let file = dir.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
        git_in(dir, &["add", "--all"]);
        git_in(dir, &["commit", "-q", "-m", name]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn totals_only_read_stat_dirty_clean_files_once() {
        use std::fs;
        let dir = repo();
        let root = dir.path();
        git_in(root, &["config", "diff.autoRefreshIndex", "false"]);
        git_in(
            root,
            &[
                "config",
                "filter.count.clean",
                "echo read >> .git/reads && cat",
            ],
        );
        commit(root, ".gitattributes", "*.txt filter=count\n");
        commit(root, "one.txt", "one\n");
        commit(root, "two.txt", "two\n");
        for name in ["one.txt", "two.txt"] {
            fs::File::open(root.join(name))
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH)
                .unwrap();
        }
        let real = root.join(".git/index");
        let before = fs::read(&real).unwrap();
        let mut index = TotalsIndex::default();
        let mut standing = Standing {
            merge_base: "HEAD".into(),
            ..Standing::default()
        };
        let reads = root.join(".git/reads");
        fs::write(&reads, "").unwrap();
        refresh_totals(root, &mut standing, &mut index)
            .await
            .unwrap();
        assert!(fs::metadata(&reads).unwrap().len() > 0);
        assert!(
            !index.0.as_ref().unwrap().settled,
            "the index is just written"
        );
        let old = std::time::SystemTime::now() - 2 * SETTLED;
        fs::File::open(&real).unwrap().set_modified(old).unwrap();
        refresh_totals(root, &mut standing, &mut index)
            .await
            .unwrap();
        fs::write(&reads, "").unwrap();
        refresh_totals(root, &mut standing, &mut index)
            .await
            .unwrap();
        assert_eq!(fs::read(&reads).unwrap().len(), 0);
        assert_eq!((standing.added, standing.removed), (0, 0));
        assert_eq!(fs::read(&real).unwrap(), before);

        fs::write(root.join("one.txt"), "one\nmore\n").unwrap();
        refresh_totals(root, &mut standing, &mut index)
            .await
            .unwrap();
        assert_eq!(standing.added, 1);
        git_in(root, &["rm", "--cached", "two.txt"]);
        refresh_totals(root, &mut standing, &mut index)
            .await
            .unwrap();
        assert_eq!((standing.added, standing.removed), (1, 1));
    }

    /// `main` with a commit of its own after `feature` branched, and
    /// `feature` two commits on, checked out.
    fn diverged() -> tempfile::TempDir {
        let dir = repo();
        commit(dir.path(), "shared.txt", "one\n");
        git_in(dir.path(), &["switch", "-q", "-c", "feature"]);
        commit(dir.path(), "a.txt", "1\n2\n3\n");
        commit(dir.path(), "shared.txt", "one\ntwo\n");
        git_in(dir.path(), &["switch", "-q", "main"]);
        commit(dir.path(), "main-only.txt", "m\n");
        git_in(dir.path(), &["switch", "-q", "feature"]);
        dir
    }

    fn current(dir: &Path) -> String {
        let out = std::process::Command::new("git")
            .args(["branch", "--show-current"])
            .current_dir(dir)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    fn local(branch: &str) -> StartPoint {
        StartPoint::Local {
            branch: branch.into(),
        }
    }

    #[tokio::test]
    async fn a_clean_checkout_is_switched_to_a_local_branch() {
        let dir = diverged();

        switch(dir.path(), &local("main")).await.unwrap();

        assert_eq!(current(dir.path()), "main");
    }

    #[tokio::test]
    async fn a_checkout_with_uncommitted_changes_is_not_switched() {
        let dir = diverged();
        std::fs::write(dir.path().join("a.txt"), "edited\n").unwrap();

        let refused = switch(dir.path(), &local("main")).await.unwrap_err();

        assert!(refused.contains("uncommitted"), "{refused}");
        assert_eq!(current(dir.path()), "feature");
    }

    #[tokio::test]
    async fn a_checkout_with_an_operation_unfinished_is_not_switched() {
        let dir = diverged();
        let git_dir = dir.path().join(".git");
        std::fs::write(
            git_dir.join("MERGE_HEAD"),
            "0000000000000000000000000000000000000000\n",
        )
        .unwrap();

        let refused = switch(dir.path(), &local("main")).await.unwrap_err();

        assert!(refused.contains("merge"), "{refused}");
        assert_eq!(current(dir.path()), "feature");
    }

    #[tokio::test]
    async fn a_remote_branch_is_switched_to_as_a_local_branch_tracking_it() {
        let origin = diverged();
        let dir = tempfile::tempdir().unwrap();
        let clone = dir.path().join("clone");
        git_in(
            dir.path(),
            &[
                "clone",
                "-q",
                "-b",
                "main",
                origin.path().to_str().unwrap(),
                clone.to_str().unwrap(),
            ],
        );

        switch(
            &clone,
            &StartPoint::Remote {
                remote: "origin".into(),
                branch: "feature".into(),
            },
        )
        .await
        .unwrap();

        assert_eq!(current(&clone), "feature");
    }

    fn change(status: &str, path: &str) -> Change {
        Change {
            status: status.into(),
            path: path.into(),
            from: None,
        }
    }

    #[tokio::test]
    async fn the_branch_is_compared_from_where_it_parted_from_its_base() {
        let dir = diverged();
        let found = compare(dir.path(), None).await;
        assert_eq!(found.status, Compared::Ready);
        assert_eq!(found.base.as_deref(), Some("main"));
        assert_eq!((found.ahead, found.behind), (2, 1));
        assert_eq!((found.added, found.removed), (4, 0));
        let mut files = found.files;
        files.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(files, [change("A", "a.txt"), change("M", "shared.txt")]);
        let main = git_read(dir.path(), &["rev-parse", "main~1"])
            .await
            .unwrap();
        assert_eq!(found.merge_base.as_deref(), Some(main.trim()));
    }

    #[tokio::test]
    async fn what_is_only_edited_in_the_worktree_is_not_counted() {
        let dir = diverged();
        std::fs::write(dir.path().join("a.txt"), "changed\n").unwrap();
        std::fs::write(dir.path().join("loose.txt"), "x\n").unwrap();
        let found = compare(dir.path(), None).await;
        assert_eq!(found.files.len(), 2);
        assert_eq!(found.added, 4);
    }

    #[tokio::test]
    async fn a_worktree_stands_against_its_base_with_what_is_only_edited_counted() {
        let dir = diverged();
        // The checkout is the main one, which has a base only when it is chosen.
        git_in(dir.path(), &["config", &base_key("feature"), "main"]);
        std::fs::write(dir.path().join("a.txt"), "1\n2\n3\n4\n").unwrap();
        let stood = standing(dir.path(), &mut TotalsIndex::default())
            .await
            .unwrap();
        let parted = git_read(dir.path(), &["rev-parse", "main~1"])
            .await
            .unwrap();
        assert_eq!(
            stood,
            Standing {
                merge_base: parted.trim().to_string(),
                ahead: 2,
                behind: 1,
                added: 5,
                removed: 0
            }
        );
        let lone = repo();
        commit(lone.path(), "a.txt", "x\n");
        git_in(lone.path(), &["switch", "-q", "--orphan", "other"]);
        commit(lone.path(), "b.txt", "y\n");
        assert_eq!(
            standing(lone.path(), &mut TotalsIndex::default()).await,
            None,
            "no commit shared"
        );
    }

    #[tokio::test]
    async fn a_chosen_base_is_compared_with_instead_of_the_one_found() {
        let dir = diverged();
        git_in(dir.path(), &["branch", "release", "main~1"]);
        let found = compare(dir.path(), Some("release")).await;
        assert_eq!(found.base.as_deref(), Some("release"));
        assert_eq!((found.ahead, found.behind), (2, 0));
    }

    #[tokio::test]
    async fn the_remotes_default_branch_is_the_base_found_before_the_usual_names() {
        let origin = tempfile::tempdir().unwrap();
        git_in(origin.path(), &["init", "-q", "-b", "trunk"]);
        commit(origin.path(), "a.txt", "1\n");
        let dir = tempfile::tempdir().unwrap();
        let url = origin.path().to_str().unwrap();
        git_in(dir.path(), &["clone", "-q", url, "."]);
        git_in(dir.path(), &["switch", "-q", "-c", "work"]);
        let found = compare(dir.path(), None).await;
        assert_eq!(found.base.as_deref(), Some("origin/trunk"));
        assert_eq!(found.status, Compared::Ready);
    }

    #[tokio::test]
    async fn a_base_that_does_not_exist_is_said_not_to() {
        let dir = diverged();
        let found = compare(dir.path(), Some("nowhere")).await;
        assert!(matches!(found.status, Compared::NoBase(ref why) if why.contains("nowhere")));
        assert_eq!(found.base.as_deref(), Some("nowhere"));
        assert!(found.files.is_empty());
        let flag = compare(dir.path(), Some("--output=x")).await;
        assert!(matches!(flag.status, Compared::NoBase(_)));
        assert!(!dir.path().join("x").exists());
    }

    #[tokio::test]
    async fn a_repository_with_no_base_to_find_says_so() {
        let dir = repo();
        commit(dir.path(), "a.txt", "1\n");
        git_in(dir.path(), &["switch", "-q", "-c", "topic"]);
        git_in(dir.path(), &["branch", "-q", "-m", "main", "other"]);
        let found = compare(dir.path(), None).await;
        assert!(matches!(found.status, Compared::NoBase(_)), "{found:?}");
        assert_eq!(found.base, None);
    }

    #[tokio::test]
    async fn a_branch_with_no_commit_has_nothing_to_compare() {
        let dir = repo();
        let unborn = compare(dir.path(), Some("main")).await;
        assert_eq!(unborn.status, Compared::Unborn);
        let also = compare(dir.path(), None).await;
        assert!(matches!(also.status, Compared::NoBase(_)));
    }

    #[tokio::test]
    async fn a_shallow_clone_that_cannot_reach_the_merge_base_says_it_is_shallow() {
        let origin = repo();
        commit(origin.path(), "a.txt", "1\n");
        git_in(origin.path(), &["switch", "-q", "-c", "feature"]);
        commit(origin.path(), "b.txt", "2\n");
        git_in(origin.path(), &["switch", "-q", "main"]);
        commit(origin.path(), "c.txt", "3\n");
        let dir = tempfile::tempdir().unwrap();
        let url = format!("file://{}", origin.path().display());
        git_in(
            dir.path(),
            &[
                "clone",
                "-q",
                "--depth",
                "1",
                "--no-single-branch",
                &url,
                ".",
            ],
        );
        git_in(dir.path(), &["switch", "-q", "feature"]);
        let found = compare(dir.path(), Some("origin/main")).await;
        let Compared::Unrelated(why) = found.status else {
            panic!("{:?}", found.status);
        };
        assert!(why.contains("shallow"), "{why}");
        assert!(found.files.is_empty());
    }

    #[tokio::test]
    async fn head_is_the_branch_or_else_the_commit() {
        let dir = diverged();
        assert_eq!(
            head(dir.path()).await.unwrap(),
            Head::Branch("feature".into())
        );
        git_in(dir.path(), &["checkout", "-q", "--detach"]);
        let Head::Detached(short) = head(dir.path()).await.unwrap() else {
            panic!("on a branch");
        };
        let expected = git_read(dir.path(), &["rev-parse", "--short", "HEAD"])
            .await
            .unwrap();
        assert_eq!(short, expected.trim());
    }

    fn conflicting() -> tempfile::TempDir {
        let dir = repo();
        commit(dir.path(), "f.txt", "base\n");
        git_in(dir.path(), &["switch", "-q", "-c", "feature"]);
        commit(dir.path(), "f.txt", "feature\n");
        git_in(dir.path(), &["switch", "-q", "main"]);
        commit(dir.path(), "f.txt", "main\n");
        dir
    }

    #[tokio::test]
    async fn an_unfinished_operation_is_told_by_what_git_leaves() {
        let dir = conflicting();
        assert_eq!(operation(dir.path()).await, None);
        let merge = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=a",
                "-c",
                "user.email=a@b",
                "merge",
                "feature",
            ])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(!merge.status.success());
        assert_eq!(operation(dir.path()).await, Some(Operation::Merge));
        git_in(dir.path(), &["merge", "--abort"]);

        git_in(dir.path(), &["switch", "-q", "feature"]);
        let rebase = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=a",
                "-c",
                "user.email=a@b",
                "rebase",
                "main",
            ])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(!rebase.status.success());
        assert_eq!(operation(dir.path()).await, Some(Operation::Rebase));
        git_in(dir.path(), &["rebase", "--abort"]);

        let pick = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=a",
                "-c",
                "user.email=a@b",
                "cherry-pick",
                "main",
            ])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(!pick.status.success());
        assert_eq!(operation(dir.path()).await, Some(Operation::CherryPick));
    }

    /// A linked worktree of `primary` on the new branch `name`, made from
    /// `from`, beside a directory that is kept while the returned guard lives.
    fn linked(primary: &Path, name: &str, from: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        git_in(
            primary,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                name,
                path.to_str().unwrap(),
                from,
            ],
        );
        (dir, path)
    }

    fn rev(dir: &Path, what: &str) -> String {
        let out = std::process::Command::new("git")
            .args(["rev-parse", what])
            .current_dir(dir)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// A clone whose `main` has a commit the remote has not.
    fn ahead_of_origin() -> (tempfile::TempDir, tempfile::TempDir) {
        let origin = repo();
        commit(origin.path(), "a.txt", "1\n");
        let clone = tempfile::tempdir().unwrap();
        git_in(
            clone.path(),
            &["clone", "-q", origin.path().to_str().unwrap(), "."],
        );
        commit(clone.path(), "unpushed.txt", "u\n");
        (origin, clone)
    }

    #[tokio::test]
    async fn a_worktree_with_nothing_recorded_is_compared_with_the_main_checkouts_branch() {
        let (_origin, clone) = ahead_of_origin();
        let (_keep, work) = linked(clone.path(), "work", "main");
        commit(&work, "mine.txt", "m\n");

        let found = compare(&work, None).await;

        assert_eq!(found.base.as_deref(), Some("main"));
        assert_eq!(
            found.files,
            [change("A", "mine.txt")],
            "unpushed.txt is main's"
        );
    }

    #[tokio::test]
    async fn the_main_checkouts_branch_is_the_one_the_main_checkout_has_now() {
        let (_origin, clone) = ahead_of_origin();
        git_in(clone.path(), &["switch", "-q", "-c", "release"]);
        let (_keep, work) = linked(clone.path(), "work", "release");

        let found = compare(&work, None).await;

        assert_eq!(found.base.as_deref(), Some("release"));
    }

    #[tokio::test]
    async fn where_a_worktree_was_made_from_is_compared_with_before_the_main_checkouts_branch() {
        let dir = repo();
        commit(dir.path(), "a.txt", "1\n");
        git_in(dir.path(), &["switch", "-q", "-c", "parent"]);
        commit(dir.path(), "p.txt", "p\n");
        git_in(dir.path(), &["switch", "-q", "main"]);
        let (_keep, work) = linked(dir.path(), "work", "parent");
        git_in(&work, &["config", &origin_key("work"), "parent"]);
        commit(&work, "mine.txt", "m\n");

        let found = compare(&work, None).await;

        assert_eq!(found.base.as_deref(), Some("parent"));
        assert_eq!(found.files, [change("A", "mine.txt")]);
    }

    #[tokio::test]
    async fn a_branch_a_worktree_was_made_from_is_followed_after_it_moves_on() {
        let dir = repo();
        commit(dir.path(), "a.txt", "1\n");
        git_in(dir.path(), &["switch", "-q", "-c", "parent"]);
        let (_keep, work) = linked(dir.path(), "work", "parent");
        git_in(&work, &["config", &origin_key("work"), "parent"]);
        commit(&work, "mine.txt", "m\n");
        commit(dir.path(), "later.txt", "l\n");

        let found = compare(&work, None).await;

        assert_eq!((found.ahead, found.behind), (1, 1));
        assert_eq!(
            found.merge_base.as_deref(),
            Some(rev(dir.path(), "HEAD~1").as_str())
        );
    }

    #[tokio::test]
    async fn a_chosen_base_is_compared_with_before_where_a_worktree_was_made_from() {
        let dir = repo();
        commit(dir.path(), "a.txt", "1\n");
        git_in(dir.path(), &["branch", "parent"]);
        let (_keep, work) = linked(dir.path(), "work", "main");
        git_in(&work, &["config", &origin_key("work"), "parent"]);
        git_in(&work, &["config", &base_key("work"), "main"]);

        assert_eq!(compare(&work, None).await.base.as_deref(), Some("main"));
        assert_eq!(branch(&work).await.unwrap().chosen.as_deref(), Some("main"));
    }

    #[tokio::test]
    async fn a_commit_a_worktree_was_made_from_is_compared_with_as_it_is() {
        let dir = repo();
        commit(dir.path(), "a.txt", "1\n");
        let start = rev(dir.path(), "HEAD");
        commit(dir.path(), "b.txt", "2\n");
        let (_keep, work) = linked(dir.path(), "work", &start);
        git_in(&work, &["config", &origin_key("work"), &start]);

        let found = compare(&work, None).await;

        assert_eq!(found.base.as_deref(), Some(start.as_str()));
        assert_eq!(found.merge_base.as_deref(), Some(start.as_str()));
    }

    #[tokio::test]
    async fn a_branch_a_worktree_was_made_from_that_is_gone_leaves_the_next_base() {
        let dir = repo();
        commit(dir.path(), "a.txt", "1\n");
        let (_keep, work) = linked(dir.path(), "work", "main");
        git_in(&work, &["config", &origin_key("work"), "deleted"]);

        assert_eq!(compare(&work, None).await.base.as_deref(), Some("main"));
    }

    #[tokio::test]
    async fn the_remotes_default_is_the_base_only_where_the_main_checkout_has_no_branch() {
        let (_origin, clone) = ahead_of_origin();
        git_in(clone.path(), &["checkout", "-q", "--detach"]);
        let (_keep, work) = linked(clone.path(), "work", "main");

        assert_eq!(
            compare(&work, None).await.base.as_deref(),
            Some("origin/main")
        );
    }

    #[tokio::test]
    async fn the_main_checkout_with_no_base_chosen_is_read_as_its_uncommitted_changes_alone() {
        let (_origin, clone) = ahead_of_origin();

        let basis = basis(clone.path()).await;

        assert_eq!(basis.rev, Rev::WorkingCopy);
        assert_eq!(basis.label(), "uncommitted");
        assert_eq!(
            standing(clone.path(), &mut TotalsIndex::default()).await,
            None
        );
    }

    #[tokio::test]
    async fn the_main_checkout_with_a_base_chosen_is_read_against_it() {
        let (_origin, clone) = ahead_of_origin();
        git_in(clone.path(), &["config", &base_key("main"), "origin/main"]);

        let basis = basis(clone.path()).await;

        assert_eq!(basis.rev, Rev::Base(rev(clone.path(), "origin/main")));
        assert_eq!(basis.label(), "vs origin/main");
        assert!(
            standing(clone.path(), &mut TotalsIndex::default())
                .await
                .is_some()
        );
    }

    #[tokio::test]
    async fn a_worktree_is_read_against_where_it_parted_from_its_base_and_says_which() {
        let (_origin, clone) = ahead_of_origin();
        let (_keep, work) = linked(clone.path(), "work", "main");

        let basis = basis(&work).await;

        assert_eq!(basis.rev, Rev::Base(rev(clone.path(), "main")));
        assert_eq!(basis.label(), "vs main");
        assert_eq!(Basis::uncommitted().rev, Rev::WorkingCopy);
        assert_eq!(Basis::uncommitted().label(), "uncommitted");
    }

    #[tokio::test]
    async fn a_worktree_that_cannot_be_compared_is_read_as_its_uncommitted_changes() {
        let dir = repo();
        commit(dir.path(), "a.txt", "1\n");
        git_in(dir.path(), &["branch", "-q", "-m", "main", "other"]);
        let (_keep, work) = linked(dir.path(), "work", "other");
        git_in(dir.path(), &["checkout", "-q", "--detach"]);
        assert_eq!(basis(&work).await.rev, Rev::WorkingCopy, "no base is found");

        git_in(&work, &["config", &base_key("work"), "nowhere"]);

        assert_eq!(
            basis(&work).await.rev,
            Rev::WorkingCopy,
            "the base is no commit"
        );
    }

    #[tokio::test]
    async fn the_branch_gathers_head_operation_chosen_base_and_comparison() {
        let dir = diverged();
        git_in(dir.path(), &["config", &base_key("feature"), "main"]);
        let found = branch(dir.path()).await.unwrap();
        assert_eq!(found.head, Head::Branch("feature".into()));
        assert_eq!(found.operation, None);
        assert_eq!(found.chosen.as_deref(), Some("main"));
        assert_eq!(found.comparison.ahead, 2);
    }
}
