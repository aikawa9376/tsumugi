//! Share discovery between the periodic watcher and on-demand port listings.
//! The shell close check always refreshes, even directly after a reading.

use std::collections::HashMap;
use std::os::unix::fs::DirEntryExt;
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use super::{HashSet, Pid, ProcessRefreshKind, ProcessesToUpdate, Sampler, Target};

// Below the watcher's own two seconds, or a tick a moment early would
// read the old sample again.
const REUSE: Duration = Duration::from_millis(1500);
const DISCOVER: Duration = Duration::from_secs(60);
const FIND_ROOT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Schedule {
    full: Option<Instant>,
    searched: Option<Instant>,
    inodes: HashMap<Pid, u64>,
    last: Option<Instant>,
    targets: Vec<Target>,
    selected: Option<HashSet<Pid>>,
}

impl Schedule {
    fn full_due(&self, now: Instant) -> bool {
        self.full
            .is_none_or(|at| now.duration_since(at) >= DISCOVER)
    }

    fn covers(&self, now: Instant, targets: &[Target]) -> bool {
        self.last.is_some_and(|at| now.duration_since(at) < REUSE)
            && targets.iter().all(|t| self.targets.contains(t))
    }

    fn record(&mut self, now: Instant, targets: &[Target]) {
        self.last = Some(now);
        self.targets = targets.to_vec();
    }

    pub(super) fn includes(&self, pid: Pid) -> bool {
        self.selected.as_ref().is_none_or(|set| set.contains(&pid))
    }
}

// The directory entry identifies a PID incarnation without opening status
// and stat for every unrelated process. Retry omitted or failed entries.
fn census() -> std::io::Result<HashMap<Pid, u64>> {
    let mut entries = HashMap::new();
    for entry in std::fs::read_dir("/proc")? {
        let entry = entry?;
        if let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() {
            entries.insert(Pid::from_u32(pid), entry.ino());
        }
    }
    Ok(entries)
}

fn changed(
    previous: &HashMap<Pid, u64>,
    current: &HashMap<Pid, u64>,
    known: impl Iterator<Item = Pid>,
) -> HashSet<Pid> {
    let mut refresh: HashSet<_> = current.keys().copied().collect();
    for pid in known {
        match current.get(&pid) {
            Some(inode) if previous.get(&pid) == Some(inode) => {
                refresh.remove(&pid);
            }
            None => {
                refresh.insert(pid);
            }
            _ => {}
        }
    }
    refresh
}

fn descendants(root: &Path, roots: impl IntoIterator<Item = u32>) -> HashSet<Pid> {
    let mut stack: Vec<_> = roots.into_iter().collect();
    let mut seen = HashSet::new();
    while let Some(pid) = stack.pop() {
        if !seen.insert(Pid::from_u32(pid)) {
            continue;
        }
        let Ok(threads) = std::fs::read_dir(root.join(pid.to_string()).join("task")) else {
            continue;
        };
        for thread in threads.flatten() {
            if let Ok(children) = std::fs::read_to_string(thread.path().join("children")) {
                stack.extend(
                    children
                        .split_ascii_whitespace()
                        .filter_map(|s| s.parse::<u32>().ok()),
                );
            }
        }
    }
    seen
}

impl Sampler {
    pub(super) fn discover(&mut self, targets: &[Target]) {
        let now = Instant::now();
        let mut roots: HashSet<_> = targets.iter().filter_map(|t| t.pid).collect();
        let wanted: HashSet<_> = targets
            .iter()
            .map(|t| t.id.as_str())
            .filter(|id| !id.is_empty())
            .collect();
        let mut found = HashSet::new();
        for (&(pid, _), owner) in &self.owners {
            if let Some(id) = owner.as_deref()
                && wanted.contains(id)
            {
                found.insert(id);
                roots.insert(pid.as_u32());
            }
        }
        // Terminals have no daemon PID. A newly opened shell can appear
        // between two readings, before the usual detached-process scan.
        let unknown = targets
            .iter()
            .any(|t| t.pid.is_none() && !found.contains(t.id.as_str()));
        let find_root = unknown
            && self
                .schedule
                .searched
                .is_some_and(|at| now.duration_since(at) >= FIND_ROOT);
        let full = self.schedule.full_due(now);
        let caller = if full {
            "discovery"
        } else if find_root {
            "find_root"
        } else {
            "descendants"
        };
        self.schedule.selected = None;
        let mut selected = if full || find_root {
            self.schedule.searched = Some(now);
            match census() {
                Ok(current) => {
                    let known = self.system.processes().keys().copied();
                    let refresh = if full {
                        self.schedule.full = Some(now);
                        current.keys().copied().chain(known).collect()
                    } else {
                        changed(&self.schedule.inodes, &current, known)
                    };
                    self.schedule.inodes = current;
                    refresh
                }
                Err(_) => {
                    self.schedule.inodes.clear();
                    self.scan(ProcessRefreshKind::nothing());
                    self.schedule.full = Some(now);
                    self.schedule.record(now, targets);
                    tracing::debug!(caller = "fallback", processes = self.system.processes().len(), elapsed = ?now.elapsed(), "process discovery");
                    return;
                }
            }
        } else {
            HashSet::new()
        };
        if !full {
            // A known child can exit or change parent even when its PID
            // directory survives. Follow every thread between censuses.
            roots.extend(
                self.groups(targets)
                    .into_iter()
                    .flatten()
                    .map(|(pid, _)| pid.as_u32()),
            );
            if find_root {
                selected.extend(roots.into_iter().map(Pid::from_u32));
            } else {
                selected = descendants(Path::new("/proc"), roots);
            }
        }
        let pids: Vec<_> = selected.iter().copied().collect();
        if !full && !find_root {
            self.schedule.selected = Some(selected);
        }
        let processes = self.system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing().without_tasks(),
        );
        self.refresh_owners();
        tracing::debug!(caller, processes, requested = pids.len(), elapsed = ?now.elapsed(), "process discovery");
        self.schedule.record(now, targets);
    }
}

static SHARED: LazyLock<Mutex<Sampler>> = LazyLock::new(Default::default);

pub(super) fn shared(fresh: bool) -> std::sync::MutexGuard<'static, Sampler> {
    let mut sampler = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if fresh {
        sampler.schedule = Schedule::default();
    }
    sampler
}

pub(super) fn reusable(sampler: &Sampler, targets: &[Target]) -> bool {
    sampler.schedule.covers(Instant::now(), targets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_search_skips_stable_processes_but_checks_new_reused_and_missing_pids() {
        let [stable, new, reused, gone, failed] = [1, 2, 3, 4, 5].map(Pid::from_u32);
        let previous = HashMap::from([(stable, 11), (reused, 33), (gone, 44)]);
        let current = HashMap::from([(stable, 11), (new, 22), (reused, 34), (failed, 55)]);
        let known = [stable, reused, gone, failed].into_iter();
        assert_eq!(
            changed(&previous, &current, known),
            HashSet::from([new, reused, gone, failed])
        );
    }

    #[test]
    fn all_threads_contribute_children_and_a_missing_list_keeps_known_processes() {
        let dir = tempfile::tempdir().unwrap();
        for (thread, children) in [("1/task/1", "2 3"), ("1/task/4", "5"), ("5/task/5", "6 1")] {
            let path = dir.path().join(thread);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("children"), children).unwrap();
        }
        assert_eq!(
            descendants(dir.path(), [1, 7]),
            [1, 2, 3, 5, 6, 7].map(Pid::from_u32).into_iter().collect()
        );
    }

    #[test]
    fn only_recent_samples_cover_a_second_reader_and_discovery_is_periodic() {
        let now = Instant::now();
        let a = Target {
            id: "a".into(),
            ..Default::default()
        };
        let b = Target {
            id: "b".into(),
            ..Default::default()
        };
        let mut schedule = Schedule::default();
        assert!(schedule.full_due(now));
        schedule.full = Some(now);
        schedule.record(now, &[a.clone(), b]);
        assert!(schedule.covers(now, std::slice::from_ref(&a)));
        assert!(!schedule.covers(now, &[Target::default()]));
        assert!(!schedule.covers(now + REUSE, &[a]));
        assert!(!schedule.full_due(now + REUSE));
        assert!(schedule.full_due(now + DISCOVER));
    }
}
