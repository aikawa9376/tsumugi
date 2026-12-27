//! The worktree in the middle of the window: its files, which `@` in the
//! prompt offers, read each time another worktree
//! comes to the middle or the window asks for everything read again.

use std::time::Duration;

use tsumugi_protocol::{PlaceChange, PlaceRead};
use tsumugi_vcs::Repo;

use super::{Watched, distinct};

pub(super) async fn watch(mut watched: Watched) {
    loop {
        let seen = watched.seen();
        for worktree in distinct(&seen, |s| s.sight.place.clone()) {
            // Only the host's own machine can be read for now.
            let Some(path) = worktree.on_local() else {
                continue;
            };
            let repo = Repo::open(path);
            let read = PlaceRead {
                files: repo.files().await.unwrap_or_default(),
                worktree,
            };
            watched.record([PlaceChange::Read { read }]);
        }
        watched
            .wait_since(Duration::from_secs(300), &seen, |seen| {
                seen.iter()
                    .map(|s| s.sight.place.clone())
                    .collect::<Vec<_>>()
            })
            .await;
    }
}
