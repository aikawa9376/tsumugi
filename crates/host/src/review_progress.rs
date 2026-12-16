//! Where each worktree's guided review was last read, per compared change,
//! in the instance's state folder. Kept apart from the Viewed marks and the
//! guides. Only an accepted move writes.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tsumugi_model::repository::Rev;
use tsumugi_model::review_resume::ReviewProgress;

/// Taken while what is kept is read, changed and written again.
static KEEPING: Mutex<()> = Mutex::new(());

const FILE: &str = "review-progress.json";

#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    rev: Rev,
    #[serde(flatten)]
    progress: ReviewProgress,
}

/// By the worktree's path.
type Kept = BTreeMap<String, Vec<Entry>>;

fn read(directory: &Path) -> Result<Kept, String> {
    let path = directory.join(FILE);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("cannot read {}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Kept::default()),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

fn key(worktree: &Path) -> String {
    worktree.to_string_lossy().into_owned()
}

/// What is kept for the change of `rev` in `worktree`; the empty position,
/// at revision 0, when nothing is.
pub fn load(directory: &Path, worktree: &Path, rev: &Rev) -> Result<ReviewProgress, String> {
    Ok(read(directory)?
        .remove(&key(worktree))
        .and_then(|entries| entries.into_iter().find(|entry| &entry.rev == rev))
        .map(|entry| entry.progress)
        .unwrap_or_default())
}

/// Let `change` look at what is kept and say whether it changed it; only then
/// is anything written. What is then kept comes with its answer.
pub fn change<T>(
    directory: &Path,
    worktree: &Path,
    rev: &Rev,
    change: impl FnOnce(&mut ReviewProgress) -> Result<(bool, T), String>,
) -> Result<(T, ReviewProgress), String> {
    let _keeping = KEEPING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut kept = read(directory)?;
    let entries = kept.entry(key(worktree)).or_default();
    let at = entries.iter().position(|entry| &entry.rev == rev);
    let mut progress = at
        .map(|at| entries[at].progress.clone())
        .unwrap_or_default();
    let (changed, told) = change(&mut progress)?;
    if changed {
        match at {
            Some(at) => entries[at].progress = progress.clone(),
            None => entries.push(Entry {
                rev: rev.clone(),
                progress: progress.clone(),
            }),
        }
        std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        let bytes = serde_json::to_vec(&kept).map_err(|error| error.to_string())?;
        tsumugi_sys::fs::replace(directory.join(FILE), bytes, 0o600)
            .map_err(|error| error.to_string())?;
    }
    Ok((told, progress))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::review::{Guide, GuideDraft, GuideItem, GuideKind, GuideSection};
    use tsumugi_model::review_resume::ReviewPosition;

    fn guide(title: &str) -> Guide {
        Guide {
            rev: Rev::WorkingCopy,
            draft: GuideDraft {
                summary: "One.\nTwo.".into(),
                sections: vec![GuideSection {
                    title: title.into(),
                    kind: GuideKind::Core,
                    explanation: "Why.".into(),
                    items: vec![GuideItem {
                        path: "a".into(),
                        hunks: None,
                    }],
                }],
            },
            digests: BTreeMap::new(),
        }
    }

    fn at(title: &str) -> ReviewPosition {
        ReviewPosition {
            section: 0,
            title: title.into(),
            item: None,
            path: Some("a".into()),
        }
    }

    fn go(
        dir: &Path,
        worktree: &str,
        rev: &Rev,
        guide: &Guide,
        based_on: u64,
        title: &str,
    ) -> bool {
        change(dir, Path::new(worktree), rev, |progress| {
            let accepted = progress.moved(guide, &guide.version(), based_on, at(title))?;
            Ok((accepted, accepted))
        })
        .unwrap()
        .0
    }

    #[test]
    fn reading_and_a_refused_move_write_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (worktree, rev) = (Path::new("/w"), Rev::WorkingCopy);
        assert_eq!(load(dir.path(), worktree, &rev).unwrap().revision, 0);
        assert!(!dir.path().join(FILE).exists());
        let g = guide("Core");
        assert!(go(dir.path(), "/w", &rev, &g, 0, "Core"));
        let written = std::fs::read(dir.path().join(FILE)).unwrap();
        // A stale screen's move changes nothing, not even the file's bytes.
        assert!(!go(dir.path(), "/w", &rev, &g, 0, "Core"));
        assert_eq!(std::fs::read(dir.path().join(FILE)).unwrap(), written);
        assert_eq!(load(dir.path(), worktree, &rev).unwrap().revision, 1);
    }

    #[test]
    fn positions_of_other_worktrees_and_changes_are_kept_apart() {
        let dir = tempfile::tempdir().unwrap();
        let g = guide("Core");
        let (one, two) = (Rev::WorkingCopy, Rev::Base("abc".into()));
        assert!(go(dir.path(), "/w", &one, &g, 0, "Core"));
        assert!(go(dir.path(), "/w", &one, &g, 1, "Core"));
        assert!(go(dir.path(), "/w", &two, &g, 0, "Core"));
        assert!(go(dir.path(), "/other", &one, &g, 0, "Core"));
        let revision = |worktree: &str, rev: &Rev| {
            load(dir.path(), Path::new(worktree), rev).unwrap().revision
        };
        assert_eq!(revision("/w", &one), 2);
        assert_eq!(revision("/w", &two), 1);
        assert_eq!(revision("/other", &one), 1);
        assert_eq!(revision("/other", &two), 0);
    }

    #[test]
    fn a_store_that_cannot_be_read_is_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "broken").unwrap();
        let g = guide("Core");
        let result = change(dir.path(), Path::new("/w"), &Rev::WorkingCopy, |p| {
            Ok((p.moved(&g, &g.version(), 0, at("Core"))?, ()))
        });
        assert!(result.is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join(FILE)).unwrap(),
            "broken"
        );
    }
}
