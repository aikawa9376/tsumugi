//! What Git says of the files of each worktree whose files the tree
//! lists.

use super::repository::{Snapshot, listed};
use std::time::{Duration, Instant};

use tsumugi_protocol::TreeChange;
use tsumugi_vcs::Repo;

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use super::Watched;
use crate::work::Seen;

pub(super) async fn watch(mut watched: Watched) {
    let mut cache = HashMap::<PathBuf, (Snapshot, tsumugi_model::repository::Marks)>::new();
    let mut request = watched.read_request();
    loop {
        let current = watched.read_request();
        if request != current {
            cache.clear();
            request = current;
        }
        let active = listed(&watched);
        let paths = marked(&watched.seen());
        cache.retain(|path, _| paths.contains(path));
        let mut read = Vec::new();
        for worktree in paths {
            let snapshot = Snapshot::new(&worktree, Instant::now());
            let working = active.get(&worktree).copied().unwrap_or(false);
            let marks = match cache.get(&worktree) {
                // The stamp does not move with an edit, and these files are looked at.
                Some((last, marks)) if !working && last.fresh(&snapshot, true) => marks.clone(),
                _ => {
                    let marks = Repo::open(&worktree).marks().await;
                    cache.insert(worktree.clone(), (snapshot, marks.clone()));
                    marks
                }
            };
            read.push(TreeChange::Marks { worktree, marks });
        }
        watched.record(read);
        watched.wait(Duration::from_secs(2), marked).await;
    }
}

/// Every worktree whose files a window lists.
fn marked(seen: &[Seen]) -> BTreeSet<PathBuf> {
    seen.iter()
        .flat_map(|s| s.sight.tree.marked.iter().cloned())
        .collect()
}
