//! Clearing away a task's worktrees once the task ends, and with them every
//! other worktree of its repositories that is done with. The same rule as a
//! cleanup the user asks for decides what goes, so a worktree holding work
//! that would be lost stays, and why is logged; one a session still works in
//! is tried again once nothing does.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tsumugi_model::{BranchFate, LocalIssue};

use super::{Candidate, Why};

/// How long a task whose worktrees were still in use waits before its
/// worktrees are weighed again.
const AGAIN: Duration = Duration::from_secs(60);

/// The tasks of a project that were at work in `before` and are not in
/// `after`: those whose leader ended, failed or was cancelled.
pub(crate) fn ended(before: &[LocalIssue], after: &[LocalIssue]) -> Vec<LocalIssue> {
    after
        .iter()
        .filter(|now| now.project.is_some() && !now.state.is_active())
        .filter(|now| {
            before
                .iter()
                .any(|was| was.id == now.id && was.state.is_active())
        })
        .cloned()
        .collect()
}

/// What clearing away after a task came to.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Cleared {
    /// The worktrees removed.
    pub removed: Vec<PathBuf>,
    /// The task's own worktrees that stay, each with why.
    pub kept: Vec<(PathBuf, Vec<Why>)>,
    /// The worktrees of tasks that are no longer to be handed back, by the
    /// task's id and the repository's alias.
    pub forgotten: Vec<(String, String)>,
    /// Whether one of the task's own worktrees stays only because something
    /// runs in it, so it is to be weighed again later.
    pub again: bool,
}

impl Cleared {
    /// What each of `task`'s own worktrees still standing is to say of why it
    /// stayed, by its alias: why, for one left behind with work that would be
    /// lost, or none for one that only waits for what runs in it to end.
    pub(crate) fn left_behind(&self, task: &LocalIssue) -> Vec<(String, Option<String>)> {
        task.members
            .iter()
            .filter_map(|member| {
                let path = canonical(&member.path);
                if self.removed.contains(&path) {
                    return None;
                }
                if task.is_orphan() && !self.kept.iter().any(|(kept, _)| *kept == path) {
                    // An unreadable or replaced checkout has not been weighed.
                    return None;
                }
                let why = self
                    .kept
                    .iter()
                    .find(|(kept, _)| *kept == path)
                    .filter(|(_, why)| {
                        !why.is_empty() && (member.kept.is_some() || why.as_slice() != [Why::InUse])
                    })
                    .map(|(_, why)| why.iter().map(Why::text).collect::<Vec<_>>().join(", "));
                Some((member.alias.clone(), why))
            })
            .collect()
    }
}

/// The worktrees, by the task's id and their alias, that an ended task left
/// behind and that are gone since, removed by the user or a cleanup: the
/// task is no longer left with them.
pub(crate) fn gone(issues: &[LocalIssue]) -> Vec<(String, String)> {
    issues
        .iter()
        .flat_map(|issue| {
            issue
                .orphaned()
                .into_iter()
                .filter(|(member, _)| !member.path.exists())
                .map(|(member, _)| (issue.id.clone(), member.alias.clone()))
        })
        .collect()
}

/// Remove the worktrees of the task `task` and the other worktrees of its
/// repositories that are done with. `issues` are every issue as it stands,
/// `busy` the directories sessions and terminals work in, `skip` the
/// worktrees that are not the user's, `tasks` the folder tasks are kept in,
/// whose branches are the tasks' own and go with their worktrees, and
/// `branches` whether any other merged branch goes with its worktree.
pub(crate) async fn clear(
    task: &LocalIssue,
    issues: &[LocalIssue],
    busy: &[PathBuf],
    skip: &Path,
    tasks: &Path,
    branches: bool,
) -> Cleared {
    // The folders of the tasks at work keep their worktrees, even one no
    // session has reached yet.
    let held: Vec<PathBuf> = issues
        .iter()
        .filter(|i| i.project.is_some() && i.state.is_active() && i.id != task.id)
        .map(|i| canonical(&i.dir))
        .collect();
    // Known by where git keeps them, as it lists them, before they go.
    let members: Vec<(PathBuf, String, String)> = issues
        .iter()
        .flat_map(|i| {
            i.members
                .iter()
                .map(|m| (canonical(&m.path), i.id.clone(), m.alias.clone()))
        })
        .collect();
    let own: Vec<PathBuf> = task.members.iter().map(|m| canonical(&m.path)).collect();
    // A later check must never sweep unrelated worktrees in the repository.
    let only = task.is_orphan().then(|| {
        task.orphaned()
            .into_iter()
            .map(|(m, _)| (canonical(&m.path), m.branch.clone()))
            .collect::<Vec<_>>()
    });
    let tasks = canonical(tasks);
    let mut cleared = Cleared::default();
    let mut seen = HashSet::new();
    for member in task.members.iter().filter(|m| m.path.exists()) {
        let Some(repository) = tsumugi_vcs::common_dir(&member.path).await else {
            continue;
        };
        if !seen.insert(repository) {
            continue;
        }
        let found = match super::scan_for(&member.path, busy, &held, skip, only.as_deref()).await {
            Ok(found) => found,
            Err(error) => {
                tracing::warn!(%error, task = %task.id, "cannot list the worktrees to clear away");
                continue;
            }
        };
        let swept = super::sweep_as(&found, |c: &Candidate| {
            if branches || c.path.starts_with(&tasks) {
                BranchFate::Delete
            } else {
                BranchFate::Keep
            }
        })
        .await;
        for removed in swept {
            match removed.error {
                None => {
                    if let Some(kept) = &removed.branch_kept {
                        tracing::info!(branch = %kept, "a branch stays with its worktree gone");
                    }
                    cleared.forgotten.extend(
                        members
                            .iter()
                            .filter(|(path, _, _)| *path == removed.path)
                            .map(|(_, id, alias)| (id.clone(), alias.clone())),
                    );
                    cleared.removed.push(removed.path);
                }
                Some(error) => {
                    tracing::warn!(%error, worktree = %removed.path.display(), "cannot clear away a worktree");
                }
            }
        }
        for candidate in found.iter().filter(|c| own.contains(&c.path)) {
            if candidate.removable() {
                continue;
            }
            if candidate.kept == [Why::InUse] {
                cleared.again = true;
            }
            cleared
                .kept
                .push((candidate.path.clone(), candidate.kept.clone()));
        }
    }
    cleared
}

fn canonical(path: &Path) -> PathBuf {
    tsumugi_sys::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The tasks whose own worktrees were still in use, with when they were
/// last weighed.
static AGAIN_LATER: Mutex<Vec<(String, Instant)>> = Mutex::new(Vec::new());

/// Whether a clearing away runs, so that two never weigh the same worktrees.
static RUNNING: Mutex<bool> = Mutex::new(false);

fn rechecks(after: &[LocalIssue], now: Instant, last: &mut Option<Instant>) -> Vec<LocalIssue> {
    if last.is_some_and(|at| now.duration_since(at) < AGAIN) {
        return Vec::new();
    }
    *last = Some(now);
    after
        .iter()
        .filter(|task| task.is_orphan())
        .cloned()
        .collect()
}

/// The tasks to clear away after now: those in `ended`, and those waiting to
/// be weighed again whose time has come and that are not at work again.
fn due(ended: Vec<LocalIssue>, after: &[LocalIssue], now: Instant) -> Vec<LocalIssue> {
    let mut later = AGAIN_LATER.lock().unwrap_or_else(|e| e.into_inner());
    later.retain(|(id, _)| after.iter().any(|i| i.id == *id && !i.state.is_active()));
    let mut due = ended;
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    for task in rechecks(after, now, &mut last) {
        if !due.iter().any(|t| t.id == task.id) {
            due.push(task);
        }
    }
    for (id, at) in later.iter_mut() {
        if now.duration_since(*at) < AGAIN || due.iter().any(|t| t.id == *id) {
            continue;
        }
        if let Some(task) = after.iter().find(|i| i.id == *id) {
            *at = now;
            due.push(task.clone());
        }
    }
    later.retain(|(id, _)| !due.iter().any(|t| t.id == *id));
    due
}

/// Clear away, in the background, after the tasks that ended between
/// `before` and `after` and those waiting to be weighed again.
pub(crate) fn follow(before: &[LocalIssue], after: &[LocalIssue]) {
    let due = due(ended(before, after), after, Instant::now());
    if due.is_empty() {
        return;
    }
    {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        if *running {
            // Weighed again on a later turn.
            let mut later = AGAIN_LATER.lock().unwrap_or_else(|e| e.into_inner());
            later.extend(
                due.iter()
                    .filter(|task| !task.is_orphan())
                    .map(|t| (t.id.clone(), Instant::now() - AGAIN)),
            );
            return;
        }
        *running = true;
    }
    let issues = after.to_vec();
    tokio::spawn(async move {
        run(&due, &issues).await;
        *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) = false;
    });
}

async fn run(due: &[LocalIssue], issues: &[LocalIssue]) {
    let daemon = crate::daemon::daemon();
    let settings = crate::settings::current();
    let busy = match super::busy_directories(&daemon).await {
        Ok(busy) => busy,
        Err(error) => {
            tracing::warn!(%error, "cannot tell what runs, so no worktree is cleared away");
            return;
        }
    };
    let tasks = crate::projects::projects_root();
    for task in due {
        let mut cleared = clear(
            task,
            issues,
            &busy,
            &crate::gate::folder(),
            &tasks,
            settings.governor.cleanup_branches,
        )
        .await;
        for path in &cleared.removed {
            tracing::info!(task = %task.id, worktree = %path.display(), "cleared away a worktree done with");
        }
        for (path, why) in &cleared.kept {
            let why: Vec<String> = why.iter().map(Why::text).collect();
            if !task.is_orphan() {
                tracing::warn!(task = %task.id, worktree = %path.display(), why = %why.join(", "), "a task's worktree stays");
            }
        }
        for (path, reasons) in &mut cleared.kept {
            if reasons.iter().any(|why| matches!(why, Why::Unmerged(_)))
                && let Some(member) = task.members.iter().find(|m| canonical(&m.path) == *path)
                && handed_off(task, member).await
            {
                // What is shown beside the task is the PR stage for the
                // delivered commits. The removal checks above still apply.
                reasons.retain(|why| !matches!(why, Why::Unmerged(_)));
            }
        }
        let mut left = cleared.left_behind(task);
        left.retain(|(alias, why)| {
            !task
                .members
                .iter()
                .any(|m| m.alias == *alias && m.kept == *why)
        });
        if cleared.again && !task.is_orphan() {
            AGAIN_LATER
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((task.id.clone(), Instant::now()));
        }
        let forgotten = cleared.forgotten;
        let id = task.id.clone();
        let root = crate::delegation::app::root();
        if let Err(error) = crate::delegation::app::with_store(&root, move |store| {
            for (id, alias) in &forgotten {
                store.forget_task_member(id, alias)?;
            }
            for (alias, why) in &left {
                store.keep_task_member(&id, alias, why.as_deref())?;
            }
            Ok(())
        })
        .await
        {
            tracing::warn!(%error, "cannot record the worktrees cleared away and left behind");
        }
        // The next listing publishes what changed.
    }
    // The folders of the tasks whose worktrees all went go with them.
    if due.iter().any(|task| !task.is_orphan())
        && let Err(error) = super::folders::sweep_now(true).await
    {
        tracing::warn!(%error, "cannot sweep the tasks' folders");
    }
}

async fn handed_off(task: &LocalIssue, member: &tsumugi_model::project::TaskMember) -> bool {
    let Some(tree) = tsumugi_vcs::inspect(&member.path).await else {
        return false;
    };
    if tree.branch.as_deref() != Some(&member.branch) {
        return false;
    }
    let Ok(head) = tsumugi_vcs::worktree::head(&member.path).await else {
        return false;
    };
    let primary = tree.repo.clone();
    let branch = member.branch.clone();
    let id = task.id.clone();
    let heads = crate::delegation::app::with_store(&crate::delegation::app::root(), move |store| {
        store.handed_off_heads(&id, &primary, &branch)
    })
    .await
    .unwrap_or_default();
    crate::local_issues::pulls::covers(&tree.repo, &head, &heads).await
}

#[cfg(test)]
mod tests;
