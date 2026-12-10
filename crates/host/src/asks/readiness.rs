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
            ..ReadinessRead::default()
        };
    }
    let (dir, kept) = (crate::paths::instance_state(), path.clone());
    let settings = crate::settings::current();
    let (gate, comments) = tokio::join!(
        crate::gate::status(&path, &settings),
        super::blocking(move || crate::review_comments::load(&dir, &kept)),
    );
    let local_review = comments.ok().map(|comments| {
        let mut open = comments.into_iter().filter(|comment| comment.is_carried());
        let first = open.next().map(|comment| comment.rev);
        LocalReview {
            open: usize::from(first.is_some()) + open.count(),
            first,
        }
    });
    ReadinessRead {
        gate,
        local_review,
        unmerged_worktrees: None,
    }
}

/// The task's managed worktrees are direct children of its folder, including
/// the worktrees workers leave behind when the tree is showing running work.
async fn task_worktrees(folder: &Path) -> Option<Vec<UnmergedWorktree>> {
    let folder = folder.to_path_buf();
    let paths = crate::environment::spawn_blocking(move || -> std::io::Result<_> {
        let mut paths = Vec::new();
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() && path.join(".git").is_file() {
                paths.push(path);
            }
        }
        paths.sort();
        Ok(paths)
    })
    .await
    .ok()?
    .ok()?;
    let mut unmerged = Vec::new();
    let mut unread = false;
    for path in paths {
        let Some(tree) = tsumugi_vcs::inspect(&path).await else {
            unread = true;
            continue;
        };
        if tree.is_main() {
            continue;
        }
        match tsumugi_vcs::branch::branch(&path).await {
            Ok(branch) if branch.comparison.status == Compared::Ready => {
                if branch.comparison.ahead > 0 {
                    unmerged.push(UnmergedWorktree {
                        path: tree.path,
                        repository: tree.repo,
                    });
                }
            }
            _ => unread = true,
        }
    }
    (!unmerged.is_empty() || !unread).then_some(unmerged)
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
