//! Taking away the folders the work host keeps for tasks once nothing in them
//! is to be kept: the folder of a task that is over or deleted goes when
//! every worktree in it can be cleared away without losing work, and those
//! worktrees go through git first, so their repositories stay consistent.
//! The same rule as a cleanup weighs each worktree; a folder holding one
//! that would lose work, a repository Tsumugi cannot weigh, a session or
//! terminal, or the place of a task that is not over stays, and why is told.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use tsumugi_model::{BranchFate, LocalIssue};

use super::Why;

/// Why a task's folder stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "why")]
pub(crate) enum Stays {
    /// A task that is not over, saved, queued or at work, is kept in it.
    TaskNotOver { task: String },
    /// A session or a terminal works in it.
    InUse,
    /// A worktree in it would lose work if it went.
    Worktree { path: PathBuf, kept: Vec<String> },
    /// A repository in it that is not a worktree git lists, so what it would
    /// lose cannot be told.
    Unknown { path: PathBuf },
    /// Taking something in it away failed.
    Failed { error: String },
}

impl Stays {
    pub(crate) fn text(&self) -> String {
        match self {
            Self::TaskNotOver { task } => format!("its task {task} is not over"),
            Self::InUse => "a session or terminal works in it".into(),
            Self::Worktree { path, kept } => {
                format!("{} stays: {}", path.display(), kept.join(", "))
            }
            Self::Unknown { path } => {
                format!(
                    "{} is a repository that is not a listed worktree",
                    path.display()
                )
            }
            Self::Failed { error } => error.clone(),
        }
    }
}

/// How one task's folder was weighed, and what came of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Folder {
    pub path: PathBuf,
    /// The worktrees in it that can be cleared away.
    pub worktrees: Vec<PathBuf>,
    /// What keeps it; empty for a folder that can go.
    pub stays: Vec<Stays>,
    /// Whether it went.
    pub removed: bool,
}

impl Folder {
    pub(crate) fn removable(&self) -> bool {
        self.stays.is_empty()
    }
}

/// The folders of tasks under `root`, the folder tasks are kept in, as
/// `<project>/tasks/<task>`.
pub(crate) fn task_folders(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(projects) = std::fs::read_dir(root) else {
        return found;
    };
    for project in projects.flatten() {
        let Ok(tasks) = std::fs::read_dir(project.path().join("tasks")) else {
            continue;
        };
        for task in tasks.flatten() {
            if task.file_type().is_ok_and(|t| t.is_dir()) {
                found.push(task.path());
            }
        }
    }
    found.sort();
    found
}

/// The task kept in `folder` that is not over, if one is: the task named
/// after the folder, or any issue whose directory is in it. A task that no
/// longer exists keeps nothing.
pub(crate) fn not_over<'a>(folder: &Path, issues: &'a [LocalIssue]) -> Option<&'a LocalIssue> {
    let folder = canonical(folder);
    let name = folder.file_name();
    issues.iter().filter(|i| !over(i.state)).find(|i| {
        name.is_some_and(|n| n == i.id.as_str()) || canonical(&i.dir).starts_with(&folder)
    })
}

/// Whether a task standing as `state` is over: done, closed, failed or
/// cancelled. One over can be started again, and its folder is made anew.
fn over(state: tsumugi_model::LocalIssueState) -> bool {
    use tsumugi_model::LocalIssueState::{Cancelled, Closed, Done, Failed};
    matches!(state, Done | Closed | Failed | Cancelled)
}

/// Whether a session or a terminal, working in one of `busy`, works in
/// `folder`.
pub(crate) fn in_use(folder: &Path, busy: &[PathBuf]) -> bool {
    let folder = canonical(folder);
    busy.iter().any(|dir| canonical(dir).starts_with(&folder))
}

/// The repositories in `folder`: each directory holding a `.git`, which is
/// not looked into further. Links are not followed.
pub(crate) fn repositories(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        if dir != folder && std::fs::symlink_metadata(dir.join(".git")).is_ok() {
            found.push(dir);
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                pending.push(entry.path());
            }
        }
    }
    found.sort();
    found
}

/// Weigh the task folder `folder`: what keeps it, and the worktrees to clear
/// away before it goes. `issues` are every issue as it stands, `busy` the
/// directories sessions and terminals work in.
pub(crate) async fn weigh(folder: &Path, issues: &[LocalIssue], busy: &[PathBuf]) -> Folder {
    let mut weighed = Folder {
        path: folder.to_path_buf(),
        worktrees: Vec::new(),
        stays: Vec::new(),
        removed: false,
    };
    if let Some(task) = not_over(folder, issues) {
        weighed.stays.push(Stays::TaskNotOver {
            task: task.id.clone(),
        });
        return weighed;
    }
    if in_use(folder, busy) {
        weighed.stays.push(Stays::InUse);
        return weighed;
    }
    for repository in repositories(folder) {
        match weigh_worktree(&repository).await {
            Ok(kept) if kept.is_empty() => weighed.worktrees.push(repository),
            Ok(kept) => weighed.stays.push(Stays::Worktree {
                path: repository,
                kept: kept.iter().map(Why::text).collect(),
            }),
            Err(()) => weighed.stays.push(Stays::Unknown { path: repository }),
        }
    }
    weighed
}

/// What keeps the worktree at `path`, as a cleanup weighs it; an error for
/// a repository that is no worktree git lists, such as a clone of its own or
/// a worktree whose repository is gone.
async fn weigh_worktree(path: &Path) -> Result<Vec<Why>, ()> {
    if !std::fs::symlink_metadata(path.join(".git")).is_ok_and(|m| m.is_file()) {
        return Err(());
    }
    let all = tsumugi_vcs::worktree::all(path).await.map_err(drop)?;
    let path = canonical(path);
    if !all.iter().any(|e| !e.main && canonical(&e.path) == path) {
        return Err(());
    }
    let main_on_branch = all.first().is_some_and(|main| main.branch.is_some());
    let standing = tsumugi_vcs::worktree::standing(&path).await.map_err(drop)?;
    Ok(super::reasons(&standing, false, main_on_branch))
}

/// Take away the folder `weighed` found could go: its worktrees through git,
/// never with force, each with its branch when merged, as a task's own
/// worktrees go, and then the folder. A folder that still holds a repository
/// once they are gone stays.
pub(crate) async fn take_away(weighed: &mut Folder) {
    if !weighed.removable() {
        return;
    }
    for worktree in &weighed.worktrees {
        if let Err(error) = tsumugi_vcs::worktree::delete(worktree, false, BranchFate::Delete).await
        {
            weighed.stays.push(Stays::Failed {
                error: format!("cannot remove {}: {error}", worktree.display()),
            });
        }
    }
    if !weighed.stays.is_empty() {
        return;
    }
    // Made since it was weighed, or not removed by git.
    if let Some(path) = repositories(&weighed.path).into_iter().next() {
        weighed.stays.push(Stays::Unknown { path });
        return;
    }
    match std::fs::remove_dir_all(&weighed.path) {
        Ok(()) => weighed.removed = true,
        Err(error) => weighed.stays.push(Stays::Failed {
            error: format!("cannot remove {}: {error}", weighed.path.display()),
        }),
    }
}

/// Weigh every task folder under `root` and, when `remove`, take away those
/// that can go.
pub(crate) async fn sweep(
    root: &Path,
    issues: &[LocalIssue],
    busy: &[PathBuf],
    remove: bool,
) -> Vec<Folder> {
    let mut swept = Vec::new();
    for folder in task_folders(root) {
        let mut weighed = weigh(&folder, issues, busy).await;
        if remove {
            take_away(&mut weighed).await;
        }
        swept.push(weighed);
    }
    swept
}

/// What a sweep is told: the folders that went or could go, and those that
/// stay with why.
pub(crate) fn told(swept: &[Folder]) -> serde_json::Value {
    let (gone, stay): (Vec<&Folder>, Vec<&Folder>) = swept.iter().partition(|f| f.removable());
    serde_json::json!({
        "removable": gone.iter().filter(|f| !f.removed).map(|f| &f.path).collect::<Vec<_>>(),
        "removed": gone.iter().filter(|f| f.removed).map(|f| &f.path).collect::<Vec<_>>(),
        "kept": stay.iter().map(|f| serde_json::json!({
            "path": f.path,
            "why": f.stays.iter().map(Stays::text).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn canonical(path: &Path) -> PathBuf {
    tsumugi_sys::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Serialises the sweeps, so two never weigh the same folders.
static SWEEPING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Sweep the task folders of this work host as it stands now, reading the
/// issues and what runs afresh; nothing goes when what runs cannot be told.
pub(crate) async fn sweep_now(remove: bool) -> Result<Vec<Folder>, String> {
    let _sweeping = SWEEPING.lock().await;
    let busy = super::busy_directories(&crate::daemon::daemon()).await?;
    let root = crate::delegation::app::root();
    let issues = crate::delegation::app::with_store(&root, |store| store.local_issues())
        .await
        .map_err(|error| error.to_string())?;
    let swept = sweep(&crate::projects::projects_root(), &issues, &busy, remove).await;
    for folder in &swept {
        if folder.removed {
            tracing::info!(folder = %folder.path.display(), "took away a task's folder done with");
        } else if remove && !folder.removable() && !is_live(folder) {
            let why: Vec<String> = folder.stays.iter().map(Stays::text).collect();
            tracing::warn!(folder = %folder.path.display(), why = %why.join("; "), "a task's folder stays");
        }
    }
    Ok(swept)
}

/// Whether a folder stays only because its task or a session uses it, which
/// is no news.
fn is_live(folder: &Folder) -> bool {
    folder
        .stays
        .iter()
        .all(|s| matches!(s, Stays::TaskNotOver { .. } | Stays::InUse))
}

/// How long after the work host starts its first sweep runs, so the sessions
/// it serves are listed first.
const FIRST: Duration = Duration::from_secs(60);

/// How often the task folders are swept again.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// Sweep the task folders in the background: once soon after the work host
/// starts, then every hour.
pub(crate) fn start() {
    crate::environment::spawn(async {
        tokio::time::sleep(FIRST).await;
        loop {
            if let Err(error) = sweep_now(true).await {
                tracing::warn!(%error, "cannot sweep the tasks' folders");
            }
            tokio::time::sleep(EVERY).await;
        }
    });
}

/// Sweep the task folders in the background now, as after a task ended or
/// was deleted.
pub(crate) fn soon() {
    crate::environment::spawn(async {
        if let Err(error) = sweep_now(true).await {
            tracing::warn!(%error, "cannot sweep the tasks' folders");
        }
    });
}

#[cfg(test)]
mod tests;
