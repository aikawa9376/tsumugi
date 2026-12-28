//! Deleting a worktree: what it would lose, and taking it away without
//! losing what the person did not agree to lose.

use std::path::{Path, PathBuf};

use tsumugi_model::{BranchFate, KeptBranch, WorktreeRemoved, WorktreeStanding};

use super::{Result, canonical, command, output};

const PIN_REASON: &str = "Tsumugi: pinned for cleanup";

/// One worktree of `git worktree list --porcelain -z`.
pub(super) struct Listed {
    pub(super) path: PathBuf,
    pub(super) branch: Option<String>,
    pub(super) lock: Option<String>,
}

/// Every worktree of the repository `at` belongs to, the main checkout first.
pub(super) async fn listed(at: &Path) -> Result<Vec<Listed>> {
    let out = command(
        at,
        "git",
        &[
            "worktree".as_ref(),
            "list".as_ref(),
            "--porcelain".as_ref(),
            "-z".as_ref(),
        ],
    )
    .await?;
    Ok(out
        .split("\0\0")
        .filter_map(|entry| {
            let mut found = Listed {
                path: PathBuf::new(),
                branch: None,
                lock: None,
            };
            for line in entry.split('\0') {
                if let Some(path) = line.strip_prefix("worktree ") {
                    found.path = path.into();
                } else if let Some(branch) = line.strip_prefix("branch ") {
                    found.branch =
                        Some(branch.strip_prefix("refs/heads/").unwrap_or(branch).into());
                } else if let Some(reason) = line.strip_prefix("locked ") {
                    found.lock = Some(reason.into());
                } else if line == "locked" {
                    found.lock = Some(String::new());
                }
            }
            (!found.path.as_os_str().is_empty()).then_some(found)
        })
        .collect())
}

/// The worktree of `path` among the repository's, and the main checkout.
async fn find(path: &Path) -> Result<(Listed, PathBuf)> {
    let path = canonical(path)?;
    let all = listed(&path).await?;
    let main = all
        .first()
        .map(|w| canonical(&w.path).unwrap_or_else(|_| w.path.clone()))
        .ok_or("git lists no worktree here")?;
    // `path` may be a directory inside a worktree; only a worktree's own
    // directory stands for it.
    let found = all
        .into_iter()
        .find(|w| canonical(&w.path).is_ok_and(|p| p == path))
        .ok_or_else(|| format!("{} is not a worktree", path.display()))?;
    Ok((found, main))
}

async fn count(dir: &Path, args: &[&str]) -> Result<usize> {
    let mut args: Vec<&std::ffi::OsStr> = args.iter().map(|a| a.as_ref()).collect();
    args.push("--".as_ref());
    command(dir, "git", &args)
        .await?
        .trim()
        .parse()
        .map_err(|_| "git did not report a commit count".into())
}

/// Whether `revision` names a commit in `dir`; a branch without one, as a
/// new orphan's, does not.
async fn resolves(dir: &Path, revision: &str) -> bool {
    let args = ["rev-parse", "--verify", "--quiet", revision].map(AsRef::as_ref);
    command(dir, "git", &args).await.is_ok()
}

/// How the worktree at `path` stands, as far as deleting it can lose work.
pub async fn standing(path: &Path) -> Result<WorktreeStanding> {
    let (found, main) = find(path).await?;
    let is_main = canonical(&found.path).is_ok_and(|p| p == main);
    let changed = crate::git::changes(&found.path)
        .await
        .map_err(|error| error.to_string())?
        .len();
    let mut standing = WorktreeStanding {
        branch: found.branch.clone(),
        changed,
        locked: found.lock.is_some(),
        pinned: found.lock.as_deref() == Some(PIN_REASON),
        main: is_main,
        ..WorktreeStanding::default()
    };
    let Some(branch) = &found.branch else {
        return Ok(standing);
    };
    let reference = format!("refs/heads/{branch}");
    if !resolves(&found.path, &reference).await {
        return Ok(standing);
    }
    let upstream = "@{upstream}";
    let tracks = resolves(&found.path, upstream).await;
    let remotes = !command(&found.path, "git", &["remote".as_ref()])
        .await
        .unwrap_or_default()
        .trim()
        .is_empty();
    let range = format!("{upstream}..{reference}");
    standing.unpushed = if tracks {
        count(&found.path, &["rev-list", "--count", &range]).await?
    } else if remotes {
        count(
            &found.path,
            &["rev-list", "--count", &reference, "--not", "--remotes"],
        )
        .await?
    } else {
        0
    };
    // What `git branch -d` weighs: the branch's upstream when it has one,
    // else the commit the main checkout is at.
    standing.unmerged = if is_main {
        0
    } else if tracks {
        standing.unpushed
    } else if resolves(&main, "HEAD").await {
        count(&main, &["rev-list", "--count", &reference, "--not", "HEAD"]).await?
    } else {
        count(&main, &["rev-list", "--count", &reference]).await?
    };
    Ok(standing)
}

/// Keeps a linked worktree using Git's lock, or removes a lock made this way.
pub async fn set_pinned(path: &Path, pinned: bool) -> Result<()> {
    let (found, main) = find(path).await?;
    let path = canonical(&found.path)?;
    if path == main {
        return Err("the main checkout cannot be pinned".into());
    }
    let args: &[&std::ffi::OsStr] = match (pinned, found.lock.as_deref()) {
        (true, Some(PIN_REASON)) | (false, None) => return Ok(()),
        (true, None) => &[
            "worktree".as_ref(),
            "lock".as_ref(),
            "--reason".as_ref(),
            PIN_REASON.as_ref(),
            path.as_os_str(),
        ],
        (false, Some(PIN_REASON)) => &["worktree".as_ref(), "unlock".as_ref(), path.as_os_str()],
        (_, Some(_)) => return Err(format!("{} has a separate Git lock", path.display())),
    };
    command(&main, "git", args).await.map(|_| ())
}

/// What a cleanup weighs of a worktree besides how it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// Whether the branch holds nothing the base branch lacks.
    pub merged: bool,
    /// When the last commit was made, in seconds since the epoch.
    pub last_commit: Option<u64>,
    /// The commit checked out.
    pub head: Option<String>,
}

/// The facts of the worktree at `path`. The base branch is the remote's
/// default branch where the repository has one, else what the main checkout
/// is at.
pub async fn facts(path: &Path) -> Result<Facts> {
    let (found, main) = find(path).await?;
    let head = command(&found.path, "git", &["rev-parse".as_ref(), "HEAD".as_ref()])
        .await
        .ok()
        .map(|out| out.trim().to_string())
        .filter(|h| !h.is_empty());
    let last_commit = command(
        &found.path,
        "git",
        &["log".as_ref(), "-1".as_ref(), "--format=%ct".as_ref()],
    )
    .await
    .ok()
    .and_then(|out| out.trim().parse().ok());
    let origin = "refs/remotes/origin/HEAD";
    let base = if resolves(&main, origin).await {
        origin
    } else {
        "HEAD"
    };
    let reference = found.branch.as_ref().map(|b| format!("refs/heads/{b}"));
    let merged = match &reference {
        Some(branch) if resolves(&main, branch).await && resolves(&main, base).await => {
            count(&main, &["rev-list", "--count", branch, "--not", base]).await? == 0
        }
        _ => false,
    };
    Ok(Facts {
        merged,
        last_commit,
        head,
    })
}

/// Deletes the worktree at `path`: its directory, and its branch as `fate`
/// says. A worktree with changes is deleted only when `force` is set, which
/// the caller sets once the person has been told what it loses; the main
/// checkout and a locked worktree are never deleted. A branch git will not
/// delete is left, and said.
pub async fn delete(path: &Path, force: bool, fate: BranchFate) -> Result<WorktreeRemoved> {
    let (found, main) = find(path).await?;
    if canonical(&found.path).is_ok_and(|p| p == main) {
        return Err("the main checkout is not a worktree to delete".into());
    }
    if found.lock.is_some() {
        return Err(format!(
            "{} is locked; unlock it with git worktree unlock first",
            found.path.display()
        ));
    }
    let mut args: Vec<&std::ffi::OsStr> = vec!["worktree".as_ref(), "remove".as_ref()];
    if force {
        args.push("--force".as_ref());
    }
    args.push(found.path.as_os_str());
    command(&main, "git", &args).await?;
    let Some(branch) = found.branch.filter(|_| fate != BranchFate::Keep) else {
        return Ok(WorktreeRemoved::default());
    };
    let flag = if fate == BranchFate::DeleteUnmerged {
        "-D"
    } else {
        "-d"
    };
    let tried = output(
        &main,
        "git",
        &["branch".as_ref(), flag.as_ref(), branch.as_ref()],
    )
    .await?;
    Ok(WorktreeRemoved {
        kept: (!tried.status.success()).then(|| KeptBranch {
            name: branch,
            why: String::from_utf8_lossy(&tried.stderr).trim().to_string(),
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cleanup_counts_the_branch_even_when_a_tag_and_file_share_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("main");
        std::fs::create_dir(&main).unwrap();
        let git = |dir: &Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(dir)
                .args(["-c", "user.name=a", "-c", "user.email=a@b"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
        };
        git(&main, &["init", "-q", "-b", "main"]);
        std::fs::write(main.join("topic"), "base").unwrap();
        git(&main, &["add", "."]);
        git(&main, &["commit", "-qm", "base"]);
        let made = crate::worktree::create(&main, "topic", None).await.unwrap();
        git(&main, &["tag", "topic"]);
        git(&made.path, &["commit", "--allow-empty", "-qm", "mine"]);
        assert_eq!(standing(&made.path).await.unwrap().unmerged, 1);
        assert!(!facts(&made.path).await.unwrap().merged);
        assert!(
            count(&main, &["rev-list", "--count", "missing"])
                .await
                .is_err()
        );
        // One branch without a commit must not fail the listing of them all.
        git(&made.path, &["checkout", "-q", "--orphan", "empty"]);
        assert_eq!(standing(&made.path).await.unwrap().unmerged, 0);
        assert!(!facts(&made.path).await.unwrap().merged);
    }
}
