//! Syncing a task with the main checkouts of its repositories, so what the
//! user runs there runs the task's work, and following its worktrees as
//! they change, until the user stops.
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tsumugi_model::project::Sync;
use tsumugi_protocol::TreeChange;
use tsumugi_vcs::worktree::sync::{self, Step};

use crate::delegation::app::{root, with_store};
use crate::delegation::{Code, Error};
use crate::watch::Watched;

pub(crate) async fn publish(watched: &Watched) -> Result<(), String> {
    let syncs = with_store(&root(), |store| store.syncs())
        .await
        .map_err(|e| e.to_string())?;
    watched.record([TreeChange::Syncs { syncs }]);
    Ok(())
}

/// Sync the main checkout of each repository the task `selector` has a
/// worktree of with that worktree. A repository synced with another task is
/// moved to this one; one whose main checkout holds work of its own is left
/// out, and why is told. What is synced is answered.
pub(crate) async fn start(
    watched: &Watched,
    selector: String,
) -> crate::delegation::Result<Vec<Sync>> {
    let (task, project) = with_store(&root(), move |store| {
        let (_, task) = store.local_issue_named(&selector)?;
        let project = task
            .project
            .clone()
            .ok_or_else(|| Error::new(Code::Invalid, "This local issue is no task of a project"))?;
        Ok((task.clone(), store.project(&project)?))
    })
    .await?;
    let ready: Vec<_> = task.members.iter().filter(|m| m.ready).collect();
    if ready.is_empty() {
        return Err(Error::new(
            Code::Refused,
            "The task has no worktree yet, so there is nothing to sync",
        ));
    }
    let mut refused = Vec::new();
    for member in ready {
        let Some(repository) = project.member(&member.alias).map(|m| m.path.clone()) else {
            refused.push(format!(
                "{} is no longer a repository of the project",
                member.alias
            ));
            continue;
        };
        let kept = with_store(&root(), {
            let repository = repository.clone();
            move |store| store.sync_of(&repository)
        })
        .await?;
        let (before, last) = match kept {
            Some(kept) if kept.task == task.id && kept.error.is_none() => continue,
            Some(kept) if kept.error.is_none() => (kept.before.clone(), kept.tree.clone()),
            Some(_) | None => match sync::begin(&repository).await {
                Ok(before) => (before, None),
                Err(error) => {
                    refused.push(error);
                    continue;
                }
            },
        };
        let shown = sync::show(&repository, &member.path, last.as_deref()).await;
        let (tree, error) = match shown {
            Ok(Step::Unchanged) => (last, None),
            Ok(Step::Shown { tree }) => (Some(tree), None),
            Ok(Step::Changed) => (
                last.clone(),
                Some(format!(
                    "{} was changed while it was synced",
                    repository.display()
                )),
            ),
            Err(error) => (last.clone(), Some(error)),
        };
        if let Some(error) = &error {
            refused.push(error.clone());
        }
        let sync = Sync {
            repository,
            task: task.id.clone(),
            alias: member.alias.clone(),
            worktree: member.path.clone(),
            before,
            tree,
            error,
        };
        with_store(&root(), move |store| store.keep_sync(&sync)).await?;
    }
    publish(watched).await.map_err(Error::storage)?;
    let syncs = with_store(&root(), |store| store.syncs()).await?;
    let ours: Vec<Sync> = syncs.into_iter().filter(|s| s.task == task.id).collect();
    if ours.is_empty() {
        return Err(Error::new(Code::Refused, refused.join("; ")));
    }
    Ok(ours)
}

/// Stop syncing the task `selector`: each main checkout goes back to the
/// branch and commit it had, unless it was changed while synced, when it is
/// left as it is and that is told.
pub(crate) async fn stop(
    watched: &Watched,
    selector: String,
) -> crate::delegation::Result<Vec<String>> {
    let id = with_store(&root(), move |store| {
        store.local_issue_named(&selector).map(|(_, t)| t.id)
    })
    .await?;
    let syncs = with_store(&root(), |store| store.syncs()).await?;
    let mut left = Vec::new();
    for kept in syncs.into_iter().filter(|s| s.task == id) {
        if kept.error.is_none()
            && let Some(tree) = &kept.tree
            && let Err(error) = sync::end(&kept.repository, &kept.before, tree).await
        {
            left.push(error);
        }
        let repository = kept.repository.clone();
        with_store(&root(), move |store| store.drop_sync(&repository)).await?;
    }
    publish(watched).await.map_err(Error::storage)?;
    Ok(left)
}

#[derive(Default)]
pub(crate) struct Checks {
    repositories: HashMap<PathBuf, (Sync, Poll)>,
}

/// How early a check may come. The listing that drives the checks comes about
/// every two seconds, and one a little early must not wait for the next.
const EARLY: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Poll {
    next: Option<(Instant, Duration)>,
}

impl Poll {
    async fn check(
        &mut self,
        now: Instant,
        show: impl Future<Output = Result<Step, String>>,
    ) -> Result<Step, String> {
        let interval = match self.next {
            Some((due, _)) if now + EARLY < due => return Ok(Step::Unchanged),
            Some((_, interval)) => interval,
            None => Duration::from_secs(2),
        };
        let step = show.await;
        let delay = if matches!(step, Ok(Step::Unchanged)) {
            (interval * 2).min(Duration::from_secs(8))
        } else {
            Duration::from_secs(2)
        };
        self.next = Some((now + delay, delay));
        step
    }
}

/// Follow each synced worktree whose check is due.
pub(crate) async fn tick(watched: &Watched, checks: &mut Checks) -> Result<(), String> {
    let syncs = with_store(&root(), |store| store.syncs())
        .await
        .map_err(|e| e.to_string())?;
    let mut previous = std::mem::take(&mut checks.repositories);
    let mut changed = false;
    for kept in syncs.into_iter().filter(|s| s.error.is_none()) {
        let mut poll = previous
            .remove(&kept.repository)
            .filter(|(old, _)| old == &kept)
            .map(|(_, poll)| poll)
            .unwrap_or_default();
        let step = poll
            .check(
                Instant::now(),
                sync::show(&kept.repository, &kept.worktree, kept.tree.as_deref()),
            )
            .await;
        let next = match step {
            Ok(Step::Shown { tree }) if kept.tree.as_ref() != Some(&tree) => Sync {
                tree: Some(tree),
                ..kept
            },
            Ok(Step::Unchanged | Step::Shown { .. }) => {
                checks
                    .repositories
                    .insert(kept.repository.clone(), (kept, poll));
                continue;
            }
            Ok(Step::Changed) => Sync {
                error: Some(format!(
                    "{} was changed while it was synced, so the sync stopped and the change is kept",
                    kept.repository.display()
                )),
                ..kept
            },
            Err(error) => Sync {
                error: Some(error),
                ..kept
            },
        };
        if next.error.is_none() {
            checks
                .repositories
                .insert(next.repository.clone(), (next.clone(), poll));
        }
        with_store(&root(), move |store| store.keep_sync(&next))
            .await
            .map_err(|e| e.to_string())?;
        changed = true;
    }
    if changed {
        publish(watched).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn checks(change_at: Option<u64>) -> Vec<u64> {
        let mut poll = Poll::default();
        let start = Instant::now();
        let mut calls = Vec::new();
        for second in (2..=22).step_by(2) {
            let now = start + Duration::from_secs(second);
            let _ = poll
                .check(now, async {
                    calls.push(second);
                    if Some(second) == change_at {
                        Ok(Step::Shown { tree: "new".into() })
                    } else {
                        Ok(Step::Unchanged)
                    }
                })
                .await;
        }
        calls
    }

    #[tokio::test]
    async fn quiet_syncs_run_git_less_often_up_to_eight_seconds_apart() {
        assert_eq!(checks(None).await, [2, 6, 14, 22]);
    }

    #[tokio::test]
    async fn a_listing_that_comes_a_little_early_does_not_skip_a_check() {
        let mut poll = Poll::default();
        let start = Instant::now();
        let mut calls = 0;
        for millis in [0, 1_900, 3_800] {
            let now = start + Duration::from_millis(millis);
            let _ = poll
                .check(now, async {
                    calls += 1;
                    Ok(Step::Shown { tree: "new".into() })
                })
                .await;
        }
        assert_eq!(calls, 3);
    }

    #[tokio::test]
    async fn a_change_returns_the_next_git_check_to_two_seconds() {
        assert_eq!(checks(Some(14)).await, [2, 6, 14, 16, 20]);
    }
}
