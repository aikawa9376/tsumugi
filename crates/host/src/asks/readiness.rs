//! The gate verdict, open review comments and task worktrees for Details.

use std::path::{Path, PathBuf};

use tsumugi_model::repository::Compared;
use tsumugi_protocol::{LocalReview, ReadinessRead, UnmergedWorktree};

use crate::watch::Watched;

pub(super) async fn read(watched: &Watched, path: PathBuf) -> ReadinessRead {
    let task = watched
        .host()
        .work()
        .tree()
        .local_issues
        .iter()
        .any(|issue| issue.project.is_some() && issue.dir == path);
    if task {
        return ReadinessRead {
            unmerged_worktrees: task_worktrees(&path).await,
            task_overlaps: watched.task_overlaps(&path),
            ..ReadinessRead::default()
        };
    }
    let (dir, kept) = (crate::paths::instance_state(), path.clone());
    let settings = crate::settings::current();
    let (gate, comments) = tokio::join!(
        crate::gate::status(&path, &settings),
        super::blocking(move || crate::review_comments::load(&dir, &kept)),
    );
    let local_review = comments.ok().map(local_review);
    ReadinessRead {
        gate,
        local_review,
        ..ReadinessRead::default()
    }
}

/// The open comments of a worktree's local review, and the first one's change.
pub(super) fn local_review(comments: Vec<tsumugi_model::review::Comment>) -> LocalReview {
    let mut open = comments.into_iter().filter(|comment| comment.is_carried());
    let first = open.next().map(|comment| comment.rev);
    LocalReview {
        open: usize::from(first.is_some()) + open.count(),
        first,
    }
}

/// A worktree a task manages, whether or not it has commits to merge.
pub(super) struct TaskWorktree {
    pub path: PathBuf,
    pub repository: PathBuf,
    pub branch: Option<String>,
    /// None when it could not be compared with its base.
    pub ahead: Option<usize>,
}

/// The task's managed worktrees are direct children of its folder, including
/// the worktrees workers leave behind when the tree is showing running work.
async fn task_worktrees(folder: &Path) -> Option<Vec<UnmergedWorktree>> {
    let (all, unread) = task_worktree_list(folder).await?;
    let unmerged: Vec<_> = all
        .into_iter()
        .filter(|worktree| worktree.ahead.is_some_and(|ahead| ahead > 0))
        .map(|worktree| UnmergedWorktree {
            path: worktree.path,
            repository: worktree.repository,
        })
        .collect();
    (!unmerged.is_empty() || !unread).then_some(unmerged)
}

/// Every managed worktree of the task, and whether one could not be read at
/// all; none when the folder cannot be listed.
pub(super) async fn task_worktree_list(folder: &Path) -> Option<(Vec<TaskWorktree>, bool)> {
    let paths = crate::projects::task_worktree_paths(folder).await.ok()?;
    let mut all = Vec::new();
    let mut unread = false;
    for path in paths {
        let Some(tree) = tsumugi_vcs::inspect(&path).await else {
            unread = true;
            continue;
        };
        if tree.is_main() {
            continue;
        }
        let (branch, ahead) = match tsumugi_vcs::branch::branch(&path).await {
            Ok(branch) => {
                let name = match &branch.head {
                    tsumugi_model::repository::Head::Branch(name) => Some(name.clone()),
                    tsumugi_model::repository::Head::Detached(_) => None,
                };
                if branch.comparison.status == Compared::Ready {
                    (name, Some(branch.comparison.ahead))
                } else {
                    unread = true;
                    (name, None)
                }
            }
            Err(_) => {
                unread = true;
                (tree.branch.clone(), None)
            }
        };
        all.push(TaskWorktree {
            path: tree.path,
            repository: tree.repo,
            branch,
            ahead,
        });
    }
    Some((all, unread))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn readiness_finds_idle_unmerged_worktrees_in_the_task_folder() {
        let root = tempfile::tempdir().unwrap();
        let primary = crate::testing::repository(root.path());
        let task = root.path().join("task");
        let sibling = root.path().join("task-other");
        std::fs::create_dir(&task).unwrap();
        std::fs::create_dir(&sibling).unwrap();
        let changed = task.join("api-worker");
        let clean = task.join("api");
        let other = sibling.join("api");
        for (path, name) in [
            (&changed, "task-worker"),
            (&clean, "task"),
            (&other, "other"),
        ] {
            tsumugi_vcs::worktree::create_at(&primary, path, name, Some("main"))
                .await
                .unwrap();
        }
        for path in [&changed, &other] {
            let status = std::process::Command::new("git")
                .args([
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    "work",
                ])
                .current_dir(path)
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
                .status()
                .unwrap();
            assert!(status.success());
        }
        assert_eq!(
            task_worktrees(&task).await,
            Some(vec![UnmergedWorktree {
                path: changed,
                repository: primary
            }])
        );
    }
}
