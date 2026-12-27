//! What GitHub holds open of each repository the tree lists: which of them
//! are on GitHub, asked of git now and then, and the listings a window has
//! open, asked of `gh` once a minute while they stay open, and how many of
//! each are open, asked every few minutes whether or not they are.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tsumugi_model::github::{Counts, LinkedPull, Listing, PullKey, Read, Repository};
use tsumugi_model::{PullState, Tree};
use tsumugi_protocol::TreeChange;
use tsumugi_vcs::github;

use super::Watched;
use crate::work::Seen;

/// How long what was read of GitHub stands before it is read again.
const STANDS: Duration = Duration::from_secs(60);

/// How long a count of what is open stands while no listing of its
/// repository is open: longer than a listing's read, as a folded heading is
/// glanced at, not read.
const COUNTED: Duration = Duration::from_secs(5 * 60);

/// How often the watcher looks whether a listing was opened or what it read
/// has stood long enough.
const LOOKS: Duration = Duration::from_secs(5);

pub(super) async fn watch(mut watched: Watched) {
    let mut kept = Kept::default();
    loop {
        let (roots, links, visible) = {
            let host = watched.host();
            let tree = host.work().tree();
            let links = tree
                .linked_pulls
                .values()
                .flatten()
                .cloned()
                .collect::<Vec<_>>();
            let visible = tree
                .local_issues
                .iter()
                .filter(|issue| !issue.hidden)
                .filter_map(|issue| tree.linked_pulls.get(&issue.id))
                .flatten()
                .cloned()
                .collect::<Vec<_>>();
            (repositories(tree.tree()), links, visible)
        };
        let seen = watched.seen();
        let open = open(&seen);
        let now = Instant::now();
        for root in &roots {
            let stale = kept
                .remotes
                .get(root)
                .is_none_or(|(_, at)| now.duration_since(*at) >= STANDS);
            if stale {
                let remote = github::remote(root).await;
                kept.set_remote(root, remote, now);
            }
        }
        kept.remotes.retain(|root, _| roots.contains(root));
        if kept.probe_due(now) {
            kept.gh = Some((github::installed().await, now));
        }
        let installed = kept.gh.is_some_and(|(installed, _)| installed);
        let dirty = std::mem::take(&mut super::lock(&watched.linked_pulls).dirty);
        kept.read.retain(|(root, listing), _| {
            *listing != Listing::Pulls
                || !kept.remotes.get(root).is_some_and(|(remote, _)| {
                    remote.as_ref().is_some_and(|r| {
                        dirty
                            .iter()
                            .any(|key| key.repository.eq_ignore_ascii_case(&r.slug))
                    })
                })
        });
        let mut listed = BTreeSet::new();
        for (root, listing) in due(&open, &kept.read, &kept.open, now) {
            let Some((Some(remote), _)) = kept.remotes.get(&root) else {
                continue;
            };
            if !installed {
                continue;
            }
            let started = Instant::now();
            let read = github::list(&root, &remote.slug, listing).await;
            if listing == Listing::Pulls
                && let Ok(items) = &read
            {
                let mut kept = super::lock(&watched.linked_pulls);
                for item in items.iter().filter(|item| {
                    links.iter().any(|link| {
                        link.key.repository.eq_ignore_ascii_case(&remote.slug)
                            && link.key.number == item.number
                    })
                }) {
                    let key = PullKey {
                        repository: remote.slug.clone(),
                        number: item.number,
                    };
                    kept.keep(
                        key.clone(),
                        Some(LinkedPull {
                            key,
                            title: item.title.clone(),
                            url: item.url.clone(),
                            stage: item.pull_stage(PullState::Open),
                            stale: false,
                        }),
                        started,
                    );
                }
            }
            listed.insert(root.clone());
            kept.read.insert((root, listing), (read, Instant::now()));
        }
        kept.read.retain(|(root, _), _| roots.contains(root));
        let on_github: BTreeSet<PathBuf> = kept
            .remotes
            .iter()
            .filter(|(_, (remote, _))| installed && remote.is_some())
            .map(|(root, _)| root.clone())
            .collect();
        for root in counts_due(&on_github, &kept.counted, &listed, now) {
            let Some((Some(remote), _)) = kept.remotes.get(&root) else {
                continue;
            };
            let counted = github::count(&root, &remote.slug).await;
            kept.counted.insert(root, (counted, Instant::now()));
        }
        kept.counted.retain(|root, _| on_github.contains(root));
        kept.open = open;
        let changes = kept.changes(installed, &roots);
        if !changes.is_empty() {
            watched.record(changes);
        }
        refresh_linked(&watched, &seen, &links, &visible).await;
        let changed = watched.github_changed.clone();
        tokio::select! {
            _ = watched.wait_since(LOOKS, &seen, |seen| (self::open(seen), linked_sight(seen))) => {}
            _ = changed.notified() => {}
        }
    }
}

/// Stage reads shared by listings, tabs and views of linked pull requests.
#[derive(Default)]
pub(super) struct LinkedReads {
    read: HashMap<PullKey, Instant>,
    pending: BTreeMap<PullKey, Arc<LinkedObservation>>,
    dirty: BTreeSet<PullKey>,
}

struct LinkedObservation {
    read: Option<LinkedPull>,
    started: Instant,
    finished_ms: u64,
}

impl LinkedReads {
    pub(super) fn keep(&mut self, key: PullKey, read: Option<LinkedPull>, started: Instant) {
        let key = normalized(key);
        if self
            .read
            .get(&key)
            .is_none_or(|current| *current <= started)
        {
            let finished_ms = tsumugi_model::time::now_ms();
            self.read.insert(key.clone(), started);
            self.pending.insert(
                key,
                Arc::new(LinkedObservation {
                    read,
                    started,
                    finished_ms,
                }),
            );
        }
    }

    fn saved(&mut self, snapshot: &BTreeMap<PullKey, Arc<LinkedObservation>>) {
        self.pending.retain(|key, current| {
            snapshot
                .get(key)
                .is_none_or(|saved| !Arc::ptr_eq(current, saved))
        });
    }

    pub(super) fn invalidate(&mut self, key: PullKey) {
        let key = normalized(key);
        self.read.remove(&key);
        self.dirty.insert(key);
    }

    fn due(&self, key: &PullKey, now: Instant) -> bool {
        self.read
            .get(&normalized(key.clone()))
            .is_none_or(|at| now.saturating_duration_since(*at) >= STANDS)
    }
}

fn normalized(mut key: PullKey) -> PullKey {
    key.repository.make_ascii_lowercase();
    key
}

fn linked_sight(seen: &[Seen]) -> (BTreeSet<PullKey>, bool) {
    let mut sights = seen.iter().map(|s| &s.sight.linked_pulls);
    (
        sights
            .clone()
            .flat_map(|s| s.pulls.iter().cloned().map(normalized))
            .collect(),
        sights.any(|s| s.overview),
    )
}

fn wanted_pulls(
    (explicit, overview): &(BTreeSet<PullKey>, bool),
    all: &[LinkedPull],
    visible: &[LinkedPull],
) -> BTreeSet<PullKey> {
    all.iter()
        .filter(|link| explicit.contains(&normalized(link.key.clone())))
        .chain(
            visible
                .iter()
                .filter(|link| *overview && link.stage.is_none_or(|s| s.awaits_review())),
        )
        .map(|link| normalized(link.key.clone()))
        .collect()
}

async fn refresh_linked(
    watched: &Watched,
    seen: &[Seen],
    links: &[LinkedPull],
    visible: &[LinkedPull],
) {
    for key in wanted_pulls(&linked_sight(seen), links, visible) {
        if !wanted_pulls(&linked_sight(&watched.seen()), links, visible).contains(&key) {
            continue;
        }
        let started = Instant::now();
        if super::lock(&watched.linked_pulls).due(&key, started) {
            let read = github::read_linked_pull(&key).await.ok();
            super::lock(&watched.linked_pulls).keep(key, read, started);
        }
    }
    let changes = {
        let mut kept = super::lock(&watched.linked_pulls);
        let linked: BTreeSet<_> = links
            .iter()
            .map(|link| normalized(link.key.clone()))
            .collect();
        kept.read.retain(|key, _| linked.contains(key));
        kept.pending.retain(|key, _| linked.contains(key));
        kept.pending.clone()
    };
    if changes.is_empty() {
        return;
    }
    let root = crate::delegation::app::root();
    let saved = crate::delegation::app::with_store(&root, move |store| {
        let changed = store.observe_linked_pulls(
            changes
                .iter()
                .map(|(key, read)| (key, read.read.as_ref(), read.started, read.finished_ms)),
        )?;
        Ok((changed, changes))
    })
    .await;
    match saved {
        Ok((changed, snapshot)) => {
            super::lock(&watched.linked_pulls).saved(&snapshot);
            if changed && let Err(error) = crate::local_issues::publish_at(watched, &root).await {
                tracing::warn!(%error, "cannot publish linked pull request stages");
            }
        }
        Err(error) => tracing::warn!(%error, "cannot save linked pull request stages"),
    }
}

/// What the watcher holds between its looks.
#[derive(Default)]
struct Kept {
    /// Whether `gh` can be run, and when that was asked.
    gh: Option<(bool, Instant)>,
    /// Each repository's remote on GitHub, if it has one, and when git was
    /// asked.
    remotes: HashMap<PathBuf, (Option<github::Remote>, Instant)>,
    /// What was last read of each listing, and when.
    read: HashMap<(PathBuf, Listing), (Read, Instant)>,
    /// How many each repository has open, or why GitHub could not say, and
    /// when that was asked.
    counted: HashMap<PathBuf, (Result<Counts, String>, Instant)>,
    /// The listings open at the last look.
    open: BTreeSet<(PathBuf, Listing)>,
    /// What was last recorded, so a repository gone is said to be.
    told: BTreeMap<PathBuf, Repository>,
}

impl Kept {
    fn probe_due(&self, now: Instant) -> bool {
        self.gh
            .is_none_or(|(_, at)| now.duration_since(at) >= STANDS)
            && self.remotes.values().any(|(remote, _)| remote.is_some())
    }

    fn set_remote(&mut self, root: &std::path::Path, remote: Option<github::Remote>, now: Instant) {
        if let Some((Some(old), _)) = self.remotes.get(root)
            && remote.as_ref().is_none_or(|new| new.slug != old.slug)
        {
            self.read.retain(|(path, _), _| path != root);
            self.counted.remove(root);
        }
        self.remotes.insert(root.to_owned(), (remote, now));
    }

    /// What every window is told of `roots`: each on GitHub with what was
    /// read of it, while `gh` can be run; and each no longer listed, or no
    /// longer on GitHub, as none.
    fn changes(&mut self, installed: bool, roots: &BTreeSet<PathBuf>) -> Vec<TreeChange> {
        let mut changes = Vec::new();
        for root in roots {
            let slug = self
                .remotes
                .get(root)
                .and_then(|(remote, _)| remote.as_ref())
                .filter(|_| installed)
                .map(|r| &r.slug);
            let Some(slug) = slug else {
                if self.told.remove(root).is_some() {
                    changes.push(TreeChange::GitHub {
                        repository: root.clone(),
                        github: None,
                    });
                }
                continue;
            };
            let read = |listing| {
                self.read
                    .get(&(root.clone(), listing))
                    .map(|(read, _)| read)
            };
            let pulls = read(Listing::Pulls);
            let issues = read(Listing::Issues);
            let open = self
                .counted
                .get(root)
                .and_then(|(counted, _)| counted.as_ref().ok())
                .copied();
            if self.told.get(root).is_some_and(|last| {
                &last.slug == slug
                    && last.open == open
                    && last.pulls.as_ref() == pulls
                    && last.issues.as_ref() == issues
            }) {
                continue;
            }
            let repository = Repository {
                slug: slug.clone(),
                pulls: pulls.cloned(),
                issues: issues.cloned(),
                open,
            };
            self.told.insert(root.clone(), repository.clone());
            changes.push(TreeChange::GitHub {
                repository: root.clone(),
                github: Some(Box::new(repository)),
            });
        }
        let gone: Vec<PathBuf> = self
            .told
            .keys()
            .filter(|root| !roots.contains(*root))
            .cloned()
            .collect();
        for root in gone {
            self.told.remove(&root);
            changes.push(TreeChange::GitHub {
                repository: root,
                github: None,
            });
        }
        changes
    }
}

/// The roots of the git repositories `tree` lists.
fn repositories(tree: &Tree) -> BTreeSet<PathBuf> {
    tree.workspaces
        .iter()
        .filter(|ws| ws.git && !ws.scratch)
        .map(|ws| ws.root.clone())
        .collect()
}

/// Every listing a window has open.
fn open(seen: &[Seen]) -> BTreeSet<(PathBuf, Listing)> {
    seen.iter()
        .flat_map(|s| s.sight.tree.github.iter().cloned())
        .collect()
}

/// The listings of `open` to read now: those opened since the last look,
/// those never read, and those whose read has stood its while.
fn due(
    open: &BTreeSet<(PathBuf, Listing)>,
    read: &HashMap<(PathBuf, Listing), (Read, Instant)>,
    was_open: &BTreeSet<(PathBuf, Listing)>,
    now: Instant,
) -> Vec<(PathBuf, Listing)> {
    open.iter()
        .filter(|l| {
            !was_open.contains(*l)
                || read
                    .get(*l)
                    .is_none_or(|(_, at)| now.duration_since(*at) >= STANDS)
        })
        .cloned()
        .collect()
}

/// The repositories of `on_github` to count now: those never counted, those
/// whose count has stood its while, and those `listed` at this look, so an
/// open heading's count keeps up with its listing.
fn counts_due(
    on_github: &BTreeSet<PathBuf>,
    counted: &HashMap<PathBuf, (Result<Counts, String>, Instant)>,
    listed: &BTreeSet<PathBuf>,
    now: Instant,
) -> Vec<PathBuf> {
    on_github
        .iter()
        .filter(|root| {
            listed.contains(*root)
                || counted
                    .get(*root)
                    .is_none_or(|(_, at)| now.duration_since(*at) >= COUNTED)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(root: &str, listing: Listing) -> (PathBuf, Listing) {
        (root.into(), listing)
    }

    #[test]
    fn overlapping_views_share_one_demand_and_leaving_ends_it() {
        use tsumugi_model::github::PullStage;
        let link = LinkedPull {
            key: PullKey {
                repository: "org/repo".into(),
                number: 1,
            },
            title: "Draft".into(),
            url: "https://github.com/org/repo/pull/1".into(),
            stage: Some(PullStage::Draft),
            stale: false,
        };
        let all = [link.clone()];
        let wanted = [link.key.clone()].into();
        let demand = (wanted, true);
        assert_eq!(wanted_pulls(&demand, &all, &all), [link.key.clone()].into());
        assert!(wanted_pulls(&Default::default(), &all, &all).is_empty());
        let mut reads = LinkedReads::default();
        let now = Instant::now();
        assert!(reads.due(&link.key, now));
        reads.keep(link.key.clone(), Some(link.clone()), now);
        assert!(!reads.due(&link.key, now + LOOKS));
        reads.keep(link.key.clone(), None, now + STANDS);
        assert!(!reads.due(&link.key, now + STANDS));
        assert_eq!(reads.pending.len(), 1);
        assert!(reads.pending[&link.key].read.is_none());
    }

    #[test]
    fn saving_a_snapshot_keeps_the_latest_read_of_each_pull_that_changed() {
        let mut reads = LinkedReads::default();
        let key = PullKey {
            repository: "org/repo".into(),
            number: 1,
        };
        let other = PullKey {
            number: 2,
            ..key.clone()
        };
        let now = Instant::now();
        reads.keep(key.clone(), None, now);
        reads.keep(other, None, now);
        let saving = reads.pending.clone();
        let mut alias = key.clone();
        alias.repository.make_ascii_uppercase();
        for n in 1..=10 {
            reads.keep(alias.clone(), None, now + LOOKS * n);
        }
        reads.keep(key.clone(), None, now);
        assert_eq!(reads.pending.len(), 2);
        reads.saved(&saving);
        assert_eq!(reads.pending.len(), 1);
        assert_eq!(reads.pending[&key].started, now + LOOKS * 10);
    }

    #[test]
    fn a_listing_is_read_once_opened_and_again_once_its_read_has_stood_a_minute() {
        let start = Instant::now();
        let pulls = listing("/r", Listing::Pulls);
        let open = BTreeSet::from([pulls.clone()]);
        let mut read = HashMap::new();
        // Opened at this look: read, whatever was read before.
        assert_eq!(
            due(&open, &read, &BTreeSet::new(), start),
            vec![pulls.clone()]
        );
        read.insert(pulls.clone(), (Ok(Vec::new()), start));
        assert_eq!(
            due(&open, &read, &BTreeSet::new(), start),
            vec![pulls.clone()],
            "opened again"
        );
        // Open since the last look: read only once it stood.
        assert!(due(&open, &read, &open, start + LOOKS).is_empty());
        assert_eq!(due(&open, &read, &open, start + STANDS), [pulls]);
    }

    #[test]
    fn a_listing_no_window_has_open_is_not_read() {
        let read = HashMap::new();
        let was = BTreeSet::from([listing("/r", Listing::Issues)]);
        assert!(due(&BTreeSet::new(), &read, &was, Instant::now()).is_empty());
    }

    #[test]
    fn a_repository_is_counted_once_on_github_again_after_a_while_and_with_its_listings() {
        let start = Instant::now();
        let r = PathBuf::from("/r");
        let on = BTreeSet::from([r.clone()]);
        let mut counted = HashMap::new();
        let none = BTreeSet::new();
        assert_eq!(
            counts_due(&on, &counted, &none, start),
            std::slice::from_ref(&r)
        );
        counted.insert(r.clone(), (Ok(Counts::default()), start));
        assert!(counts_due(&on, &counted, &none, start + STANDS).is_empty());
        assert_eq!(
            counts_due(&on, &counted, &on, start + LOOKS),
            std::slice::from_ref(&r),
            "listed"
        );
        assert_eq!(counts_due(&on, &counted, &none, start + COUNTED), [r]);
        assert!(counts_due(&none, &counted, &none, start + COUNTED).is_empty());
    }

    #[test]
    fn gh_is_only_probed_for_a_github_remote() {
        let mut kept = Kept::default();
        let now = Instant::now();
        assert!(!kept.probe_due(now));
        let root = PathBuf::from("/r");
        kept.set_remote(&root, None, now);
        assert!(!kept.probe_due(now));
        let remote = github::Remote {
            name: "origin".into(),
            slug: "o/r".into(),
        };
        kept.set_remote(&root, Some(remote), now);
        assert!(kept.probe_due(now));
        kept.gh = Some((false, now));
        assert!(!kept.probe_due(now + LOOKS));
        assert!(kept.probe_due(now + STANDS));
        kept.set_remote(&root, None, now + STANDS);
        assert!(!kept.probe_due(now + STANDS));
    }

    #[test]
    fn changing_the_remote_drops_old_listings_and_counts() {
        let mut kept = Kept::default();
        let now = Instant::now();
        let root = PathBuf::from("/r");
        let remote = |slug: &str| {
            Some(github::Remote {
                name: "origin".into(),
                slug: slug.into(),
            })
        };
        kept.set_remote(&root, remote("old/repo"), now);
        kept.read
            .insert(listing("/r", Listing::Pulls), (Ok(vec![]), now));
        kept.counted
            .insert(root.clone(), (Ok(Counts::default()), now));
        kept.set_remote(&root, remote("old/repo"), now);
        assert_eq!(kept.read.len(), 1);
        assert_eq!(kept.counted.len(), 1);
        kept.set_remote(&root, remote("new/repo"), now);
        assert!(kept.read.is_empty());
        assert!(kept.counted.is_empty());
    }

    #[test]
    fn a_repository_is_told_while_on_github_and_gh_runs_and_told_gone_once() {
        let now = Instant::now();
        let mut kept = Kept::default();
        let remote = github::Remote {
            name: "origin".into(),
            slug: "o/r".into(),
        };
        kept.remotes
            .insert("/r".into(), (Some(remote.clone()), now));
        kept.remotes.insert("/plain".into(), (None, now));
        kept.read.insert(
            listing("/r", Listing::Issues),
            (Err("gh is not logged in".into()), now),
        );
        let open = Counts {
            pulls: 3,
            issues: 0,
        };
        kept.counted.insert("/r".into(), (Ok(open), now));
        kept.counted
            .insert("/plain".into(), (Err("not on GitHub".into()), now));
        let roots = BTreeSet::from(["/r".into(), "/plain".into()]);
        let told = kept.changes(true, &roots);
        assert_eq!(
            told,
            [TreeChange::GitHub {
                repository: "/r".into(),
                github: Some(Box::new(Repository {
                    slug: "o/r".into(),
                    pulls: None,
                    issues: Some(Err("gh is not logged in".into())),
                    open: Some(open),
                })),
            }]
        );
        assert!(kept.changes(true, &roots).is_empty());
        for kind in Listing::ALL {
            kept.read
                .insert(listing("/r", kind), (Ok(vec![Default::default()]), now));
            let changes = kept.changes(true, &roots);
            assert!(
                matches!(changes.as_slice(), [TreeChange::GitHub { github: Some(repo), .. }]
                if repo.read(kind) == Some(&Ok(vec![Default::default()])))
            );
            assert!(kept.changes(true, &roots).is_empty());
        }
        let none = TreeChange::GitHub {
            repository: "/r".into(),
            github: None,
        };
        assert_eq!(
            kept.changes(false, &roots),
            vec![none.clone()],
            "gh is gone"
        );
        assert!(kept.changes(false, &roots).is_empty(), "said once");
        kept.changes(true, &roots);
        assert_eq!(kept.changes(true, &BTreeSet::new()), [none], "unlisted");
    }
}
