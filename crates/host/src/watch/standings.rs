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
    let mut last = None;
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
        if let Some(change) = changed(&mut last, standings) {
            watched.record([change]);
        }
        watched.wait(Duration::from_secs(3), |_| ()).await;
    }
}

fn changed(
    last: &mut Option<BTreeMap<PathBuf, Standing>>,
    standings: BTreeMap<PathBuf, Standing>,
) -> Option<TreeChange> {
    if last.as_ref() == Some(&standings) {
        return None;
    }
    *last = Some(standings.clone());
    Some(TreeChange::Standings { standings })
}

pub(super) struct Reading {
    snapshot: Snapshot,
    index: branch::TotalsIndex,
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
            branch::refresh_totals(path, standing, &mut last.index).await?;
            last.edits = now;
        }
        return Some(standing.clone());
    }
    let mut index = cache
        .remove(path)
        .map(|last| last.index)
        .unwrap_or_default();
    let standing = branch::standing(path, &mut index).await;
    cache.insert(
        path.to_owned(),
        Reading {
            snapshot,
            index,
            edits: now,
            standing: standing.clone(),
        },
    );
    standing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_read_and_a_worktree_removal_are_each_sent_once() {
        let mut last = None;
        let one = BTreeMap::from([(PathBuf::from("/r"), Standing::default())]);
        assert!(changed(&mut last, one.clone()).is_some());
        assert!(changed(&mut last, one).is_none());
        assert_eq!(
            changed(&mut last, BTreeMap::new()),
            Some(TreeChange::Standings {
                standings: BTreeMap::new()
            })
        );
        assert!(changed(&mut last, BTreeMap::new()).is_none());
    }
}
