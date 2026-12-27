//! The files of the worktrees the picker searches while a window shows it,
//! each read once while the picker stays open.

use std::collections::BTreeSet;
use std::path::PathBuf;

use tsumugi_protocol::{PickChange, Sight};
use tsumugi_vcs::git;

use super::Watched;

pub(super) async fn watch(mut watched: Watched) {
    let mut failed: BTreeSet<PathBuf> = BTreeSet::new();
    loop {
        let seen = watched.seen();
        let now = asked(seen.iter().map(|s| &s.sight));
        failed.retain(|path| now.contains(path));
        let paths = pending(now, watched.host().work().pick());
        for worktree in paths.difference(&failed).cloned().collect::<Vec<_>>() {
            match git::files(&worktree).await {
                Ok(files) => watched.record([PickChange::Files { worktree, files }]),
                // A directory outside git has no files to search.
                Err(error) => {
                    failed.insert(worktree);
                    tracing::debug!(%error, "git listed no files");
                }
            }
        }
        watched.wait_picker(&seen).await;
    }
}

fn pending(mut now: BTreeSet<PathBuf>, held: &tsumugi_protocol::PickWork) -> BTreeSet<PathBuf> {
    now.retain(|path| !held.files.contains_key(path));
    now
}

/// The worktrees whose files any window's picker searches.
fn asked<'a>(sights: impl Iterator<Item = &'a Sight>) -> BTreeSet<PathBuf> {
    sights
        .filter_map(|s| s.pick.as_ref())
        .flat_map(|pick| pick.files.iter().cloned())
        .collect()
}

#[cfg(test)]
mod tests {
    use tsumugi_protocol::PickSight;

    use super::*;

    #[test]
    fn the_files_every_picker_searches_are_asked_once() {
        let searching = |worktrees: &[&str]| Sight {
            pick: Some(PickSight {
                files: worktrees.iter().map(PathBuf::from).collect(),
                ..PickSight::default()
            }),
            ..Sight::default()
        };
        let first = searching(&["/a"]);
        let mut held = tsumugi_protocol::PickWork::default();
        let initial = pending(asked(std::iter::once(&first)), &held);
        assert_eq!(initial.len(), 1);
        held.files.insert("/a".into(), vec![]);
        let both = [first.clone(), first];
        assert!(pending(asked(both.iter()), &held).is_empty());
        let sights = [
            searching(&["/a"]),
            searching(&["/a", "/b"]),
            Sight::default(),
        ];
        assert_eq!(
            asked(sights.iter()),
            BTreeSet::from([PathBuf::from("/a"), PathBuf::from("/b")])
        );
        assert!(asked([Sight::default()].iter()).is_empty());
    }
}
