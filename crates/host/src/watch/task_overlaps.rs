//! One work-host reading of concurrent task edits, shared by Details and notices.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tsumugi_model::{LocalIssue, SessionId};
use tsumugi_protocol::{TaskOverlap, TaskOverlapLevel, TaskOverlapReason, TaskOverlapSide};
use tsumugi_vcs::overlap::{Baseline, Inventory, TextEdit};

use super::Watched;
use crate::delegation::app::{root, with_store};
use crate::delegation::store::Store;

#[cfg(test)]
mod tests;

const BEAT: Duration = Duration::from_secs(5);
const PATCHES_PER_SCAN: usize = 128;

type ByFolder = BTreeMap<PathBuf, Vec<TaskOverlap>>;

pub(super) async fn watch(watched: Watched) {
    let state = Arc::new(Mutex::new(State::default()));
    loop {
        match with_store(&root(), |store| store.local_issue_records()).await {
            Ok(issues) => {
                let observation = scan(&issues).await;
                let (shown, fresh) = {
                    let mut state = super::lock(&state);
                    state.observe(observation);
                    (
                        state.shown(&issues),
                        state.entries.values().any(|entry| entry.fresh),
                    )
                };
                watched.host().task_overlaps = shown;

                let state = state.clone();
                if fresh
                    && let Err(error) = with_store(&root(), move |store| {
                        let issues = store.local_issue_records()?;
                        super::lock(&state).notify(store, &issues)
                    })
                    .await
                {
                    tracing::warn!(%error, "cannot tell tasks about shared changes");
                }
            }
            Err(error) => {
                super::lock(&state).unread();
                for warning in watched.host().task_overlaps.values_mut().flatten() {
                    mark_unread(warning);
                }
                tracing::warn!(%error, "cannot read active tasks for shared changes");
            }
        }
        tokio::time::sleep(BEAT).await;
    }
}

pub(super) fn active(issue: &LocalIssue) -> bool {
    issue.project.is_some() && issue.state.is_active()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    tasks: [String; 2],
    repository: PathBuf,
    path: String,
}

#[derive(Default)]
struct Observation {
    tasks: BTreeMap<String, TaskRead>,
    warnings: BTreeMap<Key, TaskOverlap>,
}

#[derive(Default)]
struct TaskRead {
    unread: bool,
    unread_repos: BTreeSet<PathBuf>,
    compared: BTreeSet<PathBuf>,
    changed: BTreeSet<(PathBuf, String)>,
}

impl TaskRead {
    fn absent(&self, key: &Key, side: &TaskOverlapSide) -> bool {
        if self.unread
            || self.unread_repos.contains(&key.repository)
            || self
                .changed
                .contains(&(key.repository.clone(), key.path.clone()))
        {
            return false;
        }
        if self.compared.contains(&side.worktree) {
            return true;
        }
        // A child whose .git file became unreadable can drop out of the
        // discovery result while its working directory is still there.
        std::fs::symlink_metadata(&side.worktree)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    }
}

struct Reading {
    worktree: PathBuf,
    inventory: Inventory,
}

type TasksAtPath<'a> = BTreeMap<&'a str, Vec<usize>>;
type Candidates<'a> = BTreeMap<(PathBuf, String), TasksAtPath<'a>>;

async fn scan(issues: &[LocalIssue]) -> Observation {
    let mut observed = Observation::default();
    let active: BTreeMap<_, _> = issues
        .iter()
        .filter(|issue| active(issue))
        .map(|issue| (issue.id.as_str(), issue))
        .collect();
    if active.len() < 2 {
        observed.tasks = active
            .keys()
            .map(|id| (id.to_string(), TaskRead::default()))
            .collect();
        return observed;
    }
    let mut readings = Vec::new();
    let mut candidates = Candidates::new();
    for (&id, task) in &active {
        let read = observed.tasks.entry(id.into()).or_default();
        let worktrees = match crate::projects::task_worktree_paths(&task.dir).await {
            Ok(worktrees) => worktrees,
            Err(_) => {
                read.unread = true;
                continue;
            }
        };
        let mut member_bases: BTreeMap<&Path, &str> = BTreeMap::new();
        for member in &task.members {
            if !worktrees.contains(&member.path) {
                // A member that was never created contributes no changes.
                if member.ready
                    && !std::fs::symlink_metadata(&member.path)
                        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
                {
                    read.unread = true;
                }
                continue;
            }
            member_bases.insert(&member.path, &member.base);
        }
        let mut sources = Vec::new();
        let mut repo_bases: BTreeMap<PathBuf, BTreeSet<&str>> = BTreeMap::new();
        for worktree in worktrees {
            let Some(repo) = tsumugi_vcs::linked_worktree_common_dir(&worktree) else {
                read.unread = true;
                continue;
            };
            if let Some(&base) = member_bases.get(worktree.as_path()) {
                repo_bases.entry(repo.clone()).or_default().insert(base);
            }
            sources.push((worktree, repo));
        }
        for (worktree, repo) in sources {
            let inherited = repo_bases
                .get(&repo)
                .filter(|bases| bases.len() == 1)
                .and_then(BTreeSet::first)
                .copied();
            let baseline = match (member_bases.get(worktree.as_path()), inherited) {
                (Some(base), _) => Baseline::Recorded(base),
                (None, Some(base)) => Baseline::Inherited(base),
                _ => Baseline::Unknown,
            };
            let Some(inventory) = tsumugi_vcs::overlap::inventory(&worktree, &repo, baseline).await
            else {
                read.unread_repos.insert(repo);
                continue;
            };
            if !inventory.complete {
                read.unread_repos.insert(repo.clone());
            }
            read.compared.insert(worktree.clone());
            for path in inventory.paths.keys() {
                let location = (repo.clone(), path.clone());
                read.changed.insert(location.clone());
                candidates
                    .entry(location)
                    .or_default()
                    .entry(id)
                    .or_default()
                    .push(readings.len());
            }
            readings.push(Reading {
                worktree,
                inventory,
            });
        }
    }

    let mut patches = Patches {
        readings: &readings,
        left: PATCHES_PER_SCAN,
        deadline: tokio::time::Instant::now() + Duration::from_secs(4),
    };
    for ((repository, path), tasks) in candidates {
        let mut edits = BTreeMap::new();
        for (index, (&left, left_trees)) in tasks.iter().enumerate() {
            for (&right, right_trees) in tasks.iter().skip(index + 1) {
                let (reason, [a, b]) = patches
                    .compare(&path, [left_trees, right_trees], &mut edits)
                    .await;
                let warning = TaskOverlap {
                    path: path.clone(),
                    level: if reason == TaskOverlapReason::TouchingLines {
                        TaskOverlapLevel::Lines
                    } else {
                        TaskOverlapLevel::File
                    },
                    reason,
                    sides: [
                        a.side(active[left].number, &path),
                        b.side(active[right].number, &path),
                    ],
                };
                observed.warnings.insert(
                    Key {
                        tasks: [left.into(), right.into()],
                        repository: repository.clone(),
                        path: path.clone(),
                    },
                    warning,
                );
            }
        }
    }
    observed
}

impl Reading {
    fn side(&self, number: u64, path: &str) -> TaskOverlapSide {
        TaskOverlapSide {
            number,
            worktree: self.worktree.clone(),
            rev: self.inventory.rev(),
            change: self.inventory.paths[path].change.clone(),
        }
    }
}

struct Patches<'a> {
    readings: &'a [Reading],
    left: usize,
    deadline: tokio::time::Instant,
}

impl<'a> Patches<'a> {
    async fn compare(
        &mut self,
        path: &str,
        [left, right]: [&[usize]; 2],
        edits: &mut BTreeMap<usize, Option<TextEdit>>,
    ) -> (TaskOverlapReason, [&'a Reading; 2]) {
        let sides = [&self.readings[left[0]], &self.readings[right[0]]];
        let mut best = (file_reason(path, sides), sides);
        if self.left == 0 && edits.is_empty() {
            return best;
        }
        for &a in left {
            for &b in right {
                let (first, second) = (&self.readings[a], &self.readings[b]);
                if file_reason(path, [first, second]) != TaskOverlapReason::NoTextPatch
                    || !self.patch(a, path, edits).await
                    || !self.patch(b, path, edits).await
                {
                    continue;
                }
                let (Some(x), Some(y)) = (&edits[&a], &edits[&b]) else {
                    continue;
                };
                if !first.inventory.still_matches(path, x)
                    || !second.inventory.still_matches(path, y)
                {
                    continue;
                }
                if x.touches(y) {
                    return (TaskOverlapReason::TouchingLines, [first, second]);
                }
                if left.len() == 1 && right.len() == 1 {
                    best = (TaskOverlapReason::SeparateLines, [first, second]);
                }
            }
        }
        best
    }

    async fn patch(
        &mut self,
        i: usize,
        path: &str,
        edits: &mut BTreeMap<usize, Option<TextEdit>>,
    ) -> bool {
        use std::collections::btree_map::Entry;
        let edit = match edits.entry(i) {
            Entry::Occupied(kept) => kept.into_mut(),
            Entry::Vacant(slot) => {
                if self.left == 0 || tokio::time::Instant::now() >= self.deadline {
                    return false;
                }
                self.left -= 1;
                slot.insert(
                    tokio::time::timeout_at(
                        self.deadline,
                        self.readings[i].inventory.text_edit(path),
                    )
                    .await
                    .ok()
                    .flatten(),
                )
            }
        };
        edit.is_some()
    }
}

fn file_reason(path: &str, [first, second]: [&Reading; 2]) -> TaskOverlapReason {
    let (a, b) = (&first.inventory, &second.inventory);
    if !a.paths[path].is_regular_edit() || !b.paths[path].is_regular_edit() {
        TaskOverlapReason::Path
    } else if a.base() != b.base()
        || !a
            .preimage(path)
            .is_some_and(|old| b.preimage(path) == Some(old))
    {
        TaskOverlapReason::NoCommonBase
    } else {
        TaskOverlapReason::NoTextPatch
    }
}

#[derive(Default)]
struct State {
    entries: BTreeMap<Key, Observed>,
}

struct Observed {
    warning: TaskOverlap,
    fresh: bool,
    told: BTreeMap<Recipient, TaskOverlapLevel>,
}

fn mark_unread(warning: &mut TaskOverlap) {
    warning.level = TaskOverlapLevel::File;
    warning.reason = TaskOverlapReason::Unread;
}

impl State {
    fn observe(&mut self, next: Observation) {
        self.entries.retain(|key, observed| {
            if next.warnings.contains_key(key) {
                return true;
            }
            for (task, side) in key.tasks.iter().zip(&observed.warning.sides) {
                if next
                    .tasks
                    .get(task)
                    .is_none_or(|read| read.absent(key, side))
                {
                    return false;
                }
            }
            observed.fresh = false;
            mark_unread(&mut observed.warning);
            true
        });
        for (key, warning) in next.warnings {
            self.entries
                .entry(key)
                .and_modify(|entry| {
                    entry.warning = warning.clone();
                    entry.fresh = true;
                })
                .or_insert_with(|| Observed {
                    warning,
                    fresh: true,
                    told: BTreeMap::new(),
                });
        }
    }

    fn unread(&mut self) {
        for entry in self.entries.values_mut() {
            entry.fresh = false;
            mark_unread(&mut entry.warning);
        }
    }

    fn shown(&self, issues: &[LocalIssue]) -> ByFolder {
        let folders: BTreeMap<_, _> = issues
            .iter()
            .filter(|issue| active(issue))
            .map(|issue| (&issue.id, &issue.dir))
            .collect();
        let mut shown = ByFolder::new();
        for (key, entry) in &self.entries {
            for task in &key.tasks {
                if let Some(&folder) = folders.get(task) {
                    shown
                        .entry(folder.clone())
                        .or_default()
                        .push(entry.warning.clone());
                }
            }
        }
        shown
    }

    fn notify(
        &mut self,
        store: &mut Store,
        issues: &[LocalIssue],
    ) -> crate::delegation::Result<()> {
        let tasks: BTreeMap<_, _> = issues
            .iter()
            .filter(|issue| active(issue))
            .map(|issue| (&issue.id, issue))
            .collect();
        let mut failed = None;
        for (key, entry) in &mut self.entries {
            if !entry.fresh {
                continue;
            }
            let [Some(left), Some(right)] = key.tasks.each_ref().map(|id| tasks.get(id).copied())
            else {
                continue;
            };
            let level = entry.warning.level;
            let mut recipients = BTreeMap::<SessionId, BTreeSet<Recipient>>::new();
            for issue in [left, right] {
                if let Some(leader) = issue.record {
                    recipients
                        .entry(leader)
                        .or_default()
                        .insert(Recipient::Session(leader));
                }
                if let Some(requester) = &issue.requester
                    && let Some(holder) = requester.holder
                {
                    let logical = match &requester.bot {
                        Some(id) => Recipient::Bot(id.clone()),
                        None => Recipient::Session(requester.session),
                    };
                    recipients.entry(holder).or_default().insert(logical);
                }
            }
            for (holder, logical) in recipients {
                let actual = Recipient::Session(holder);
                let told = |recipient| entry.told.get(recipient).is_some_and(|&old| old >= level);
                if !told(&actual) {
                    if logical.iter().all(told) {
                        continue;
                    }
                    let body = format!(
                        "task_overlap\nTasks #{} and #{} change {:?} in {:?}. {}",
                        left.number,
                        right.number,
                        key.path,
                        key.repository,
                        if level == TaskOverlapLevel::Lines {
                            "The changed lines overlap or touch."
                        } else {
                            "Both tasks change the same path."
                        }
                    );
                    if let Err(error) = store.notice(holder, &body) {
                        failed = Some(error);
                        continue;
                    }
                }
                for recipient in logical.into_iter().chain([actual]) {
                    entry
                        .told
                        .entry(recipient)
                        .and_modify(|old| *old = (*old).max(level))
                        .or_insert(level);
                }
            }
        }
        failed.map_or(Ok(()), Err)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Recipient {
    Session(SessionId),
    Bot(String),
}
