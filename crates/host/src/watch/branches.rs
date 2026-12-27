//! The branches of the repositories the picker offers while a window shows
//! it, each read once while the picker stays open.

use std::collections::BTreeSet;
use std::path::PathBuf;

use tsumugi_protocol::{PickChange, Sight};

use super::Watched;

pub(super) async fn watch(mut watched: Watched) {
    let mut failed: BTreeSet<PathBuf> = BTreeSet::new();
    loop {
        let seen = watched.seen();
        let now = asked(seen.iter().map(|s| &s.sight));
        failed.retain(|path| now.contains(path));
        let paths = pending(now, watched.host().work().pick());
        for worktree in paths.difference(&failed).cloned().collect::<Vec<_>>() {
            match tsumugi_vcs::worktree::starts(&worktree).await {
                Ok(starts) => {
                    // The checkout's own commit is no branch to go to.
                    let branches = starts
                        .into_iter()
                        .filter(|c| c.point != tsumugi_model::StartPoint::Head)
                        .collect();
                    watched.record([PickChange::Branches { worktree, branches }]);
                }
                // A directory outside git has no branches.
                Err(error) => {
                    failed.insert(worktree);
                    tracing::debug!(%error, "git listed no branches");
                }
            }
        }
        watched.wait_picker(&seen).await;
    }
}

fn pending(mut now: BTreeSet<PathBuf>, held: &tsumugi_protocol::PickWork) -> BTreeSet<PathBuf> {
    now.retain(|path| !held.branches.contains_key(path));
    now
}

/// The worktrees whose repository's branches any window's picker offers.
fn asked<'a>(sights: impl Iterator<Item = &'a Sight>) -> BTreeSet<PathBuf> {
    sights
        .filter_map(|s| s.pick.as_ref())
        .flat_map(|pick| pick.branches.iter().cloned())
        .collect()
}

#[cfg(test)]
mod tests {
    use tsumugi_protocol::PickSight;

    use super::*;

    #[test]
    fn the_branches_every_picker_offers_are_asked_once() {
        let offering = |worktrees: &[&str]| Sight {
            pick: Some(PickSight {
                branches: worktrees.iter().map(PathBuf::from).collect(),
                ..PickSight::default()
            }),
            ..Sight::default()
        };
        let first = offering(&["/a"]);
        let mut held = tsumugi_protocol::PickWork::default();
        let initial = pending(asked(std::iter::once(&first)), &held);
        assert_eq!(initial.len(), 1);
        held.branches.insert("/a".into(), vec![]);
        let both = [first.clone(), first];
        assert!(pending(asked(both.iter()), &held).is_empty());
        let sights = [offering(&["/a"]), offering(&["/a", "/b"]), Sight::default()];
        assert_eq!(
            asked(sights.iter()),
            BTreeSet::from([PathBuf::from("/a"), PathBuf::from("/b")])
        );
        assert!(asked([Sight::default()].iter()).is_empty());
    }
}
