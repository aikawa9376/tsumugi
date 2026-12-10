//! A worktree's repository, as the details panel's changes and log list it:
//! read only while one of those is shown.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tsumugi_protocol::DetailsChange;
use tsumugi_vcs::{RepositoryStamp, Spot, repository_stamp as stamp};

use super::Watched;

const TICK: Duration = Duration::from_secs(2);
const REFRESH: Duration = Duration::from_secs(10);

#[derive(Clone)]
struct Sample {
    at: Instant,
    stamp: Option<RepositoryStamp>,
    sights: Vec<u64>,
    again: u64,
}

fn needs_load(last: Option<&Sample>, now: &Sample) -> bool {
    last.is_none_or(|last| {
        last.stamp != now.stamp
            || last.sights != now.sights
            || last.again != now.again
            || now.at.duration_since(last.at) >= REFRESH
    })
}

pub(super) async fn watch(mut watched: Watched) {
    let mut loaded = HashMap::new();
    loop {
        let seen = watched.seen();
        let again = watched.read_request();
        let mut spots = HashMap::<(PathBuf, Spot), Vec<u64>>::new();
        for window in &seen {
            for spot in &window.sight.repositories {
                let sights = spots
                    .entry((spot.worktree.clone(), spot.spot.clone()))
                    .or_default();
                if sights.last() != Some(&window.repository_sight) {
                    sights.push(window.repository_sight);
                }
            }
        }
        loaded.retain(|spot, _| spots.contains_key(spot));
        let mut stamps = HashMap::new();
        for (spot, sights) in spots {
            let (worktree, view) = &spot;
            let mut sample = Sample {
                at: Instant::now(),
                stamp: stamps
                    .entry(worktree.clone())
                    .or_insert_with(|| stamp(worktree))
                    .clone(),
                sights,
                again,
            };
            if !needs_load(loaded.get(&spot), &sample) {
                continue;
            }
            let read = crate::details::load(view.clone(), worktree).await;
            sample.at = Instant::now();
            watched.record([DetailsChange::Repository {
                worktree: worktree.clone(),
                read,
            }]);
            loaded.insert(spot, sample);
        }
        // A plain edit leaves Git's metadata alone. Allow the last part of
        // the beat to be shorter so it need not wait an extra two seconds.
        let wait = loaded
            .values()
            .map(|sample| REFRESH.saturating_sub(sample.at.elapsed()))
            .fold(TICK, Duration::min);
        watched
            .wait_since(wait, &seen, |seen| {
                seen.iter()
                    .filter(|s| !s.sight.repositories.is_empty())
                    .map(|s| s.repository_sight)
                    .collect::<Vec<_>>()
            })
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_is_loaded_for_a_changed_stamp_or_sight_and_at_ten_seconds() {
        let start = Instant::now();
        let mut last = Sample {
            at: start,
            stamp: None,
            sights: vec![1],
            again: 0,
        };
        assert!(needs_load(None, &last));
        let mut now = Sample {
            at: start + Duration::from_secs(9),
            ..last.clone()
        };
        assert!(!needs_load(Some(&last), &now));
        now.sights.push(2);
        assert!(needs_load(Some(&last), &now));
        now.sights.pop();
        now.again += 1;
        assert!(needs_load(Some(&last), &now));
        now.again -= 1;
        now.at = start + Duration::from_secs(10);
        assert!(needs_load(Some(&last), &now));

        let dir = tempfile::tempdir().unwrap();
        let git = dir.path().join(".git");
        std::fs::create_dir(&git).unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        last.stamp = stamp(dir.path());
        assert!(last.stamp.is_some());
        std::fs::write(git.join("index"), "staged").unwrap();
        now.stamp = stamp(dir.path());
        now.at = start;
        assert_ne!(last.stamp, now.stamp);
        assert!(needs_load(Some(&last), &now));
    }

    #[test]
    fn linked_worktree_stamps_follow_their_index_and_the_shared_refs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let common = root.join("main/.git");
        let git = common.join("worktrees/linked");
        let linked = root.join("linked");
        for folder in [&git, &common.join("refs/heads"), &linked] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(
            linked.join(".git"),
            "gitdir: ../main/.git/worktrees/linked\n",
        )
        .unwrap();
        std::fs::write(git.join("commondir"), "../..\n").unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/topic\n").unwrap();
        let first = stamp(&linked).unwrap();
        assert_eq!(stamp(&linked), Some(first.clone()));
        std::fs::write(linked.join("unstaged.txt"), "work in progress").unwrap();
        assert_eq!(stamp(&linked), Some(first.clone()));
        std::fs::write(git.join("index"), "staged").unwrap();
        let staged = stamp(&linked).unwrap();
        assert_ne!(staged, first);
        std::fs::write(common.join("refs/heads/topic"), "loose ref\n").unwrap();
        let branch = stamp(&linked).unwrap();
        assert_ne!(branch, staged);
        std::fs::write(common.join("packed-refs"), "packed ref\n").unwrap();
        assert_ne!(stamp(&linked).unwrap(), branch);
    }
}
