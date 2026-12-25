//! One work-host reading of concurrent task edits, shared by Details and notices.

use super::repository::{Snapshot, listed};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

pub(super) async fn watch(mut watched: Watched) {
    let state = Arc::new(Mutex::new(State::default()));
    let mut scanner = Scanner::default();
    let mut request = watched.read_request();
    loop {
        let current = watched.read_request();
        if request != current {
            scanner.inventories.clear();
            request = current;
        }
        scanner.working = listed(&watched);
        match with_store(&root(), |store| store.local_issue_records()).await {
            Ok(issues) => {
                let observation = scan_with(&issues, &mut scanner, PATCHES_PER_SCAN).await;
                let (shown, pending) = {
                    let mut state = super::lock(&state);
                    state.observe(observation);
                    (state.shown(&issues), state.needs_delivery(&issues))
                };
                watched.host().task_overlaps = shown;

                let state = state.clone();
                if pending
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
        watched.wait(BEAT, |_| ()).await;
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
    inventory: Arc<Inventory>,
}

type Location = (PathBuf, String);
type TasksAtPath<'a> = BTreeMap<&'a str, Vec<usize>>;
type Candidates<'a> = BTreeMap<Location, TasksAtPath<'a>>;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct PatchKey {
    location: Location,
    worktree: PathBuf,
}

struct CachedInventory {
    snapshot: Snapshot,
    repository: PathBuf,
    base: Option<(bool, String)>,
    inventory: Arc<Inventory>,
}

#[derive(Default)]
struct Scanner {
    working: BTreeMap<PathBuf, bool>,
    inventories: BTreeMap<PathBuf, CachedInventory>,
    after: Option<PatchKey>,
    edits: BTreeMap<PatchKey, TextEdit>,
}

async fn scan_with(issues: &[LocalIssue], scanner: &mut Scanner, budget: usize) -> Observation {
    let mut observed = Observation::default();
    let active = active_issues(issues);
    let mut previous = std::mem::take(&mut scanner.inventories);
    if active.len() < 2 {
        scanner.after = None;
        scanner.edits.clear();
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
            let recorded = member_bases.get(worktree.as_path()).copied();
            let base = recorded
                .or(inherited)
                .map(|oid| (recorded.is_some(), oid.to_owned()));
            let snapshot = Snapshot::new(&worktree, Instant::now());
            let working = scanner.working.get(&worktree).copied().unwrap_or(false);
            let cached = match previous.remove(&worktree) {
                Some(last)
                    if last.repository == repo
                        && last.base == base
                        && last.snapshot.fresh(&snapshot, working) =>
                {
                    last
                }
                _ => {
                    let baseline = match &base {
                        Some((true, oid)) => Baseline::Recorded(oid),
                        Some((false, oid)) => Baseline::Inherited(oid),
                        None => Baseline::Unknown,
                    };
                    let Some(inventory) =
                        tsumugi_vcs::overlap::inventory(&worktree, &repo, baseline).await
                    else {
                        read.unread_repos.insert(repo);
                        continue;
                    };
                    CachedInventory {
                        snapshot,
                        repository: repo.clone(),
                        base,
                        inventory: Arc::new(inventory),
                    }
                }
            };
            let inventory = cached.inventory.clone();
            scanner.inventories.insert(worktree.clone(), cached);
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

    scanner.refresh(&readings, &candidates, budget).await;
    for (location, tasks) in candidates {
        let (repository, path) = &location;
        let mut edits = BTreeMap::new();
        for &i in tasks.values().flatten() {
            let reading = &readings[i];
            let key = reading.patch_key(&location);
            if let Some(edit) = scanner.edits.get(&key)
                && reading.inventory.still_matches(path, edit)
            {
                edits.insert(i, edit);
            }
        }
        for (index, (&left, left_trees)) in tasks.iter().enumerate() {
            for (&right, right_trees) in tasks.iter().skip(index + 1) {
                let (reason, [a, b]) = compare(path, [left_trees, right_trees], &readings, &edits);
                let warning = TaskOverlap {
                    path: path.clone(),
                    level: if reason == TaskOverlapReason::TouchingLines {
                        TaskOverlapLevel::Lines
                    } else {
                        TaskOverlapLevel::File
                    },
                    reason,
                    sides: [
                        a.side(active[left].number, path),
                        b.side(active[right].number, path),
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

impl Scanner {
    /// Keep successful edits while their worktree and base still match.
    /// Each beat resumes after the last attempt, so slow or unreadable
    /// patches cannot keep the same later paths waiting.
    async fn refresh(&mut self, readings: &[Reading], candidates: &Candidates<'_>, budget: usize) {
        let mut jobs = BTreeMap::new();
        for (location, tasks) in candidates.iter().filter(|(_, tasks)| tasks.len() > 1) {
            let mut common = BTreeMap::<_, Vec<_>>::new();
            for (&task, trees) in tasks {
                for &i in trees {
                    let inventory = &readings[i].inventory;
                    if let (Some(base), Some(preimage)) =
                        (inventory.base(), inventory.preimage(&location.1))
                    {
                        common.entry((base, preimage)).or_default().push((task, i));
                    }
                }
            }
            for group in common.into_values() {
                if group.iter().any(|(task, _)| *task != group[0].0) {
                    jobs.extend(
                        group
                            .into_iter()
                            .map(|(_, i)| (readings[i].patch_key(location), i)),
                    );
                }
            }
        }
        self.edits.retain(|key, edit| {
            jobs.get(key)
                .is_some_and(|&i| readings[i].inventory.still_matches(&key.location.1, edit))
        });
        let jobs: Vec<_> = jobs.iter().collect();
        let start = self
            .after
            .as_ref()
            .map_or(0, |after| jobs.partition_point(|(key, _)| *key <= after));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
        let mut left = budget;
        for (key, &i) in jobs[start..].iter().chain(&jobs[..start]).copied() {
            if left == 0 || tokio::time::Instant::now() >= deadline {
                break;
            }
            if self.edits.contains_key(key) {
                continue;
            }
            left -= 1;
            self.after = Some(key.clone());
            // An attempt gets the same allowance even at the end of a beat.
            if let Ok(Some(edit)) = tokio::time::timeout(
                Duration::from_secs(3),
                readings[i].inventory.text_edit(&key.location.1),
            )
            .await
            {
                self.edits.insert(key.clone(), edit);
            }
        }
    }
}

impl Reading {
    fn patch_key(&self, location: &Location) -> PatchKey {
        PatchKey {
            location: location.clone(),
            worktree: self.worktree.clone(),
        }
    }

    fn side(&self, number: u64, path: &str) -> TaskOverlapSide {
        TaskOverlapSide {
            number,
            worktree: self.worktree.clone(),
            rev: self.inventory.rev(),
            change: self.inventory.paths[path].change.clone(),
        }
    }
}

fn compare<'a>(
    path: &str,
    [left, right]: [&[usize]; 2],
    readings: &'a [Reading],
    edits: &BTreeMap<usize, &TextEdit>,
) -> (TaskOverlapReason, [&'a Reading; 2]) {
    let sides = [&readings[left[0]], &readings[right[0]]];
    let mut best = (file_reason(path, sides), sides);
    for &a in left {
        for &b in right {
            let (Some(x), Some(y)) = (edits.get(&a), edits.get(&b)) else {
                continue;
            };
            let sides = [&readings[a], &readings[b]];
            if file_reason(path, sides) != TaskOverlapReason::NoTextPatch {
                continue;
            }
            if x.touches(y) {
                return (TaskOverlapReason::TouchingLines, sides);
            }
            if left.len() == 1 && right.len() == 1 {
                best = (TaskOverlapReason::SeparateLines, sides);
            }
        }
    }
    best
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

    fn needs_delivery(&mut self, issues: &[LocalIssue]) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        let tasks = active_issues(issues);
        self.entries.iter_mut().any(|(key, entry)| {
            let Some(issues) = entry.fresh_tasks(&key.tasks, &tasks) else {
                return false;
            };
            recipients(issues)
                .into_iter()
                .any(|(holder, logical)| entry.needs_notice(holder, &logical))
        })
    }

    fn notify(
        &mut self,
        store: &mut Store,
        issues: &[LocalIssue],
    ) -> crate::delegation::Result<()> {
        let tasks = active_issues(issues);
        let mut failed = None;
        for (key, entry) in &mut self.entries {
            let Some([left, right]) = entry.fresh_tasks(&key.tasks, &tasks) else {
                continue;
            };
            let level = entry.warning.level;
            for (holder, logical) in recipients([left, right]) {
                if !entry.needs_notice(holder, &logical) {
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
                entry.remember(holder, &logical);
            }
        }
        failed.map_or(Ok(()), Err)
    }
}

type ActiveIssues<'a> = BTreeMap<&'a str, &'a LocalIssue>;

fn active_issues(issues: &[LocalIssue]) -> ActiveIssues<'_> {
    issues
        .iter()
        .filter(|issue| active(issue))
        .map(|issue| (issue.id.as_str(), issue))
        .collect()
}

fn recipients(issues: [&LocalIssue; 2]) -> BTreeMap<SessionId, BTreeSet<Recipient>> {
    let mut recipients = BTreeMap::<SessionId, BTreeSet<Recipient>>::new();
    for issue in issues {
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
    recipients
}

impl Observed {
    fn fresh_tasks<'a>(
        &self,
        ids: &[String; 2],
        tasks: &ActiveIssues<'a>,
    ) -> Option<[&'a LocalIssue; 2]> {
        if !self.fresh {
            return None;
        }
        let [left, right] = ids;
        Some([*tasks.get(left.as_str())?, *tasks.get(right.as_str())?])
    }

    fn needs_notice(&mut self, holder: SessionId, logical: &BTreeSet<Recipient>) -> bool {
        let told = |recipient: &Recipient| {
            self.told
                .get(recipient)
                .is_some_and(|&old| old >= self.warning.level)
        };
        if told(&Recipient::Session(holder)) {
            // A holder may gain another role without needing a new notice.
            self.remember(holder, logical);
            return false;
        }
        !logical.iter().all(told)
    }

    fn remember(&mut self, holder: SessionId, logical: &BTreeSet<Recipient>) {
        let level = self.warning.level;
        for recipient in logical.iter().cloned().chain([Recipient::Session(holder)]) {
            self.told
                .entry(recipient)
                .and_modify(|old| *old = (*old).max(level))
                .or_insert(level);
        }
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Recipient {
    Session(SessionId),
    Bot(String),
}
