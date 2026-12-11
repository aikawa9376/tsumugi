use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, Weak};

use tsumugi_model::Session;
use tsumugi_model::project::TaskMember;
use tsumugi_vcs::{git, inspect, worktree};

use crate::delegation::{Result, app::with_store};
use crate::settings::{Finish, FinishSettings};

pub(crate) enum Completion {
    Merge,
    HandedOff,
    Missing(String),
}

pub(crate) type Completions = BTreeMap<String, Completion>;

/// Check the work of task leaders ending from Tsumugi before the queue can
/// treat their tasks as finished.
pub(super) async fn check_ending(
    root: &Path,
    finish: &FinishSettings,
    listed: &[Session],
) -> Result<Option<Completions>> {
    if finish.projects.is_empty() && finish.repositories.is_empty() {
        return Ok(None);
    }
    let listed = listed.to_vec();
    let ending = with_store(root, move |store| {
        store
            .ending_tasks(&listed)?
            .into_iter()
            .map(|task| {
                Ok((
                    store.project(task.project.as_deref().expect("project task"))?,
                    task,
                ))
            })
            .collect::<Result<Vec<_>>>()
    })
    .await?;
    let mut checked = BTreeMap::new();
    for (project, task) in ending {
        let id = task.id;
        let choices: BTreeMap<_, _> = project
            .repositories
            .into_iter()
            .filter(|repo| repo.environment.is_none())
            .filter_map(|repo| {
                let path = tsumugi_sys::fs::canonicalize(&repo.path).unwrap_or(repo.path);
                (finish.of(&path, Some(&project.id)) == Finish::PullRequest)
                    .then_some((repo.alias, path))
            })
            .collect();
        let mut missing = Vec::new();
        for member in task.members {
            let Some(primary) = choices.get(&member.alias) else {
                continue;
            };
            let lock = delivery_lock(primary);
            let _handoff = lock.lock().await;
            let heads = with_store(root, {
                let (id, primary, branch) = (id.clone(), primary.clone(), member.branch.clone());
                move |store| store.handed_off_heads(&id, &primary, &branch)
            })
            .await?;
            let why = match undelivered(&member, primary, &heads).await {
                Ok(why) => why.map(str::to_owned),
                Err(error) => Some(format!("cannot verify handoff: {error}")),
            };
            if let Some(why) = why {
                missing.push(format!("{} ({why})", member.alias));
            }
        }
        let outcome = if !missing.is_empty() {
            Completion::Missing(format!(
                "Missing pull request handoff: {}",
                missing.join(", ")
            ))
        } else if choices.is_empty() {
            Completion::Merge
        } else {
            Completion::HandedOff
        };
        checked.insert(id, outcome);
    }
    Ok(Some(checked))
}

async fn undelivered(
    member: &TaskMember,
    primary: &Path,
    heads: &[String],
) -> std::result::Result<Option<&'static str>, String> {
    let head = if member.path.exists() {
        let work = inspect(&member.path).await.ok_or("no Git worktree")?;
        let path =
            tsumugi_sys::fs::canonicalize(&member.path).unwrap_or_else(|_| member.path.clone());
        if work.path != path || work.repo != primary {
            return Err("the task worktree has changed repositories".into());
        }
        if !git::changes(&member.path)
            .await
            .map_err(|e| e.to_string())?
            .is_empty()
        {
            return Ok(Some("uncommitted changes"));
        }
        worktree::head(&member.path).await?
    } else {
        let Some(head) = worktree::branch_head(primary, &member.branch).await? else {
            return Ok(None);
        };
        head
    };
    if head == member.base || covers(primary, &head, heads).await {
        Ok(None)
    } else {
        Ok(Some("committed changes without a draft handoff"))
    }
}

pub(crate) async fn covers(repo: &Path, commit: &str, published: &[String]) -> bool {
    for head in published {
        if head == commit || worktree::reaches(repo, commit, head).await {
            return true;
        }
    }
    false
}

type Deliveries = Mutex<HashMap<PathBuf, Weak<tokio::sync::Mutex<()>>>>;

pub(crate) fn delivery_lock(primary: &Path) -> Arc<tokio::sync::Mutex<()>> {
    static DELIVERIES: LazyLock<Deliveries> = LazyLock::new(Mutex::default);
    let mut locks = DELIVERIES.lock().expect("the delivery map");
    locks.retain(|_, lock| lock.strong_count() > 0);
    if let Some(lock) = locks.get(primary).and_then(Weak::upgrade) {
        return lock;
    }
    let lock = Arc::new(tokio::sync::Mutex::new(()));
    locks.insert(primary.to_owned(), Arc::downgrade(&lock));
    lock
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_task_member_needs_a_handoff_only_for_work_its_draft_does_not_cover() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("api");
        let worktree = dir.path().join("worktree");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["commit", "--allow-empty", "-qm", "first"]);
        git(
            &repo,
            &["worktree", "add", "-qb", "task", worktree.to_str().unwrap()],
        );
        let base = tsumugi_vcs::worktree::head(&repo).await.unwrap();
        let member = TaskMember {
            alias: "api".into(),
            path: worktree.clone(),
            branch: "task".into(),
            base,
            ready: true,
            error: None,
            kept: None,
        };
        assert!(undelivered(&member, &repo, &[]).await.unwrap().is_none());

        std::fs::write(worktree.join("a"), "one").unwrap();
        assert_eq!(
            undelivered(&member, &repo, &[]).await.unwrap(),
            Some("uncommitted changes")
        );
        git(&worktree, &["add", "."]);
        git(&worktree, &["commit", "-qm", "work"]);
        assert!(undelivered(&member, &repo, &[]).await.unwrap().is_some());
        let delivered = vec![tsumugi_vcs::worktree::head(&worktree).await.unwrap()];
        assert!(
            undelivered(&member, &repo, &delivered)
                .await
                .unwrap()
                .is_none()
        );
        git(
            &worktree,
            &["commit", "--allow-empty", "-qm", "further work"],
        );
        assert!(
            undelivered(&member, &repo, &delivered)
                .await
                .unwrap()
                .is_some()
        );
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
