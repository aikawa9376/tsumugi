//! How each listed worktree stands against its branch's base.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::repository::{REFRESH, Snapshot, listed};
use tsumugi_model::repository::Standing;
use tsumugi_protocol::TreeChange;
use tsumugi_vcs::branch;

use super::Watched;

pub(super) async fn watch(mut watched: Watched) {
    let mut cache = HashMap::new();
    let mut request = watched.read_request();
    loop {
        let current = watched.read_request();
        if current != request {
            cache.clear();
            request = current;
        }
        let mut standings = BTreeMap::new();
        let paths = listed(&watched);
        cache.retain(|path, _| paths.contains_key(path));
        for (path, working) in paths {
            if let Some(standing) = read(&mut cache, &path, working, Instant::now()).await {
                standings.insert(path, standing);
            }
        }
        watched.record([TreeChange::Standings { standings }]);
        watched.wait(Duration::from_secs(3), |_| ()).await;
    }
}

pub(super) struct Reading {
    snapshot: Snapshot,
    edits: Instant,
    standing: Option<Standing>,
}

pub(super) async fn read(
    cache: &mut HashMap<PathBuf, Reading>,
    path: &Path,
    working: bool,
    now: Instant,
) -> Option<Standing> {
    let snapshot = Snapshot::new(path, now);
    // The base's loose ref and included Git configuration can move independently.
    if let Some(last) = cache.get_mut(path)
        && last.snapshot.fresh(&snapshot, false)
    {
        let standing = last.standing.as_mut()?;
        if working && now.duration_since(last.edits) >= REFRESH {
            branch::refresh_totals(path, standing).await?;
            last.edits = now;
        }
        return Some(standing.clone());
    }
    let standing = branch::standing(path).await;
    cache.insert(
        path.to_owned(),
        Reading {
            snapshot,
            edits: now,
            standing: standing.clone(),
        },
    );
    standing
}
