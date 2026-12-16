//! The review point the user confirmed for each worktree and change, in the
//! instance's state folder: what every file's diff was, so that what changed
//! since can be shown. The lines are kept within a bound; a file whose lines
//! were given up keeps its digest and is reported as history expired.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use similar::{Algorithm, DiffTag};
use tsumugi_model::repository::{DiffKind, DiffLine, Rev};
use tsumugi_model::review::{self, Guide};
use tsumugi_model::review_resume::{GuideMention, ReviewSince, SinceChange, SinceFile};
use tsumugi_vcs::generate::ReviewFile;

/// Taken while what is kept is read, changed and written again.
static KEEPING: Mutex<()> = Mutex::new(());

const FILE: &str = "review-confirmed.json";

/// What the lines of one change may come to, and what those of every change
/// kept may come to, in bytes of text.
#[derive(Debug, Clone, Copy)]
pub struct Caps {
    pub change: usize,
    pub total: usize,
}

pub const CAPS: Caps = Caps {
    change: 1 << 20,
    total: 8 << 20,
};

/// Unchanged lines kept each side of a difference.
const AROUND: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmedFile {
    pub path: String,
    pub digest: String,
    /// None when the lines were given up to stay within the bound.
    pub lines: Option<Vec<DiffLine>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Confirmed {
    pub rev: Rev,
    pub at_ms: u64,
    pub files: Vec<ConfirmedFile>,
}

/// By the worktree's path.
type Kept = BTreeMap<String, Vec<Confirmed>>;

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

pub fn load(directory: &Path, worktree: &Path, rev: &Rev) -> Result<Option<Confirmed>, String> {
    Ok(read(directory)?
        .remove(&key(worktree))
        .and_then(|kept| kept.into_iter().find(|confirmed| &confirmed.rev == rev)))
}

fn size(lines: &[DiffLine]) -> usize {
    lines.iter().map(|line| line.text.len() + 1).sum()
}

fn total(kept: &Kept) -> usize {
    kept.values()
        .flatten()
        .flat_map(|confirmed| &confirmed.files)
        .filter_map(|file| file.lines.as_deref())
        .map(size)
        .sum()
}

/// What `files` come to as a snapshot: the lines of each file while the
/// bound lasts, then the digests alone.
pub fn snapshot(files: &[ReviewFile], bound: usize) -> Vec<ConfirmedFile> {
    let mut left = bound;
    files
        .iter()
        .map(|file| {
            let bytes = size(&file.lines);
            let lines = (bytes <= left).then(|| {
                left -= bytes;
                file.lines.clone()
            });
            ConfirmedFile {
                path: file.change.path.clone(),
                digest: file.digest.clone(),
                lines,
            }
        })
        .collect()
}

/// Keep `files` as the confirmed point of the change of `rev` in `worktree`,
/// replacing the one before. Past the bound on everything kept, the oldest
/// confirmed points lose their lines first and never their digests.
pub fn confirm(
    directory: &Path,
    worktree: &Path,
    rev: &Rev,
    files: &[ReviewFile],
    at_ms: u64,
    caps: Caps,
) -> Result<(), String> {
    let _keeping = KEEPING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut kept = read(directory)?;
    let entries = kept.entry(key(worktree)).or_default();
    entries.retain(|confirmed| &confirmed.rev != rev);
    entries.push(Confirmed {
        rev: rev.clone(),
        at_ms,
        files: snapshot(files, caps.change),
    });
    while total(&kept) > caps.total {
        let oldest = kept
            .values_mut()
            .flatten()
            .filter(|confirmed| confirmed.files.iter().any(|file| file.lines.is_some()))
            .min_by_key(|confirmed| confirmed.at_ms)
            .expect("lines are over the bound, so some are kept");
        for file in &mut oldest.files {
            file.lines = None;
        }
    }
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec(&kept).map_err(|error| error.to_string())?;
    tsumugi_sys::fs::replace(directory.join(FILE), bytes, 0o600).map_err(|error| error.to_string())
}

/// Names the state of the change: its files and what each one's diff is.
pub fn token(files: &[ReviewFile]) -> String {
    let lines: Vec<DiffLine> = files
        .iter()
        .map(|file| DiffLine {
            kind: DiffKind::Context,
            text: format!("{}\0{}", file.change.path, file.digest),
        })
        .collect();
    review::digest(&lines)
}

/// What differs between two diffs of one file, as a unified diff of their
/// lines: the headings left out, as they only count lines.
pub fn delta(old: &[DiffLine], new: &[DiffLine]) -> Vec<DiffLine> {
    let body = |lines: &[DiffLine]| -> Vec<String> {
        lines
            .iter()
            .filter(|line| !matches!(line.kind, DiffKind::File | DiffKind::Hunk))
            .map(|line| format!("{:?}\0{}", line.kind, line.text))
            .collect()
    };
    let (was, now) = (body(old), body(new));
    let text = |key: &String| key.split_once('\0').map_or("", |(_, text)| text).to_owned();
    let mut all: Vec<(char, String)> = Vec::new();
    for op in similar::capture_diff_slices(Algorithm::Myers, &was, &now) {
        let (tag, was_range, now_range) = op.as_tag_tuple();
        match tag {
            DiffTag::Equal => all.extend(now_range.map(|at| (' ', text(&now[at])))),
            DiffTag::Delete => all.extend(was_range.map(|at| ('-', text(&was[at])))),
            DiffTag::Insert => all.extend(now_range.map(|at| ('+', text(&now[at])))),
            DiffTag::Replace => {
                all.extend(was_range.map(|at| ('-', text(&was[at]))));
                all.extend(now_range.map(|at| ('+', text(&now[at]))));
            }
        }
    }
    let near: Vec<bool> = (0..all.len())
        .map(|at| {
            let from = at.saturating_sub(AROUND);
            let to = (at + AROUND + 1).min(all.len());
            all[from..to].iter().any(|(mark, _)| *mark != ' ')
        })
        .collect();
    let mut out = Vec::new();
    let mut gap = false;
    for (at, (mark, text)) in all.into_iter().enumerate() {
        if !near[at] {
            gap = !out.is_empty();
            continue;
        }
        if gap {
            out.push(DiffLine {
                kind: DiffKind::Hunk,
                text: "@@ @@".into(),
            });
            gap = false;
        }
        out.push(DiffLine {
            kind: match mark {
                '-' => DiffKind::Removed,
                '+' => DiffKind::Added,
                _ => DiffKind::Context,
            },
            text: format!("{mark}{text}"),
        });
    }
    out
}

/// What changed in `now`, the files of the change as they read, since
/// `confirmed`. Files the guide does not name are reported and said so.
pub fn since(
    confirmed: Option<&Confirmed>,
    now: &[ReviewFile],
    guide: Option<&Guide>,
) -> ReviewSince {
    let token = token(now);
    let Some(confirmed) = confirmed else {
        return ReviewSince {
            confirmed_at_ms: None,
            token,
            files: Vec::new(),
            unchanged: 0,
        };
    };
    let named: Option<BTreeSet<&str>> = guide.map(|guide| {
        guide
            .draft
            .sections
            .iter()
            .flat_map(|section| section.items.iter().map(|item| item.path.as_str()))
            .collect()
    });
    let mention = |path: &str| match &named {
        None => GuideMention::NoGuide,
        Some(named) if named.contains(path) => GuideMention::InGuide,
        Some(_) => GuideMention::NotInGuide,
    };
    let was: BTreeMap<&str, &ConfirmedFile> = confirmed
        .files
        .iter()
        .map(|file| (file.path.as_str(), file))
        .collect();
    let mut files = Vec::new();
    let mut unchanged = 0;
    for file in now {
        let path = file.change.path.as_str();
        let (change, history_expired, lines) = match was.get(path) {
            None => (SinceChange::Added, false, file.lines.clone()),
            Some(was) if was.digest == file.digest => {
                unchanged += 1;
                continue;
            }
            Some(ConfirmedFile {
                lines: Some(old), ..
            }) => (SinceChange::Changed, false, delta(old, &file.lines)),
            Some(_) => (SinceChange::Changed, true, file.lines.clone()),
        };
        files.push(SinceFile {
            path: path.to_owned(),
            change,
            mention: mention(path),
            history_expired,
            lines,
        });
    }
    let present: BTreeSet<&str> = now.iter().map(|file| file.change.path.as_str()).collect();
    for file in &confirmed.files {
        if !present.contains(file.path.as_str()) {
            files.push(SinceFile {
                path: file.path.clone(),
                change: SinceChange::Removed,
                mention: mention(&file.path),
                history_expired: file.lines.is_none(),
                lines: file.lines.clone().unwrap_or_default(),
            });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    ReviewSince {
        confirmed_at_ms: Some(confirmed.at_ms),
        token,
        files,
        unchanged,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::repository::Change;
    use tsumugi_model::review::{GuideDraft, GuideItem, GuideKind, GuideSection};

    fn file(path: &str, body: &[&str]) -> ReviewFile {
        let mut lines = vec![DiffLine {
            kind: DiffKind::File,
            text: path.into(),
        }];
        lines.extend(body.iter().map(|text| DiffLine {
            kind: DiffKind::Added,
            text: format!("+{text}"),
        }));
        ReviewFile {
            digest: review::digest(&lines),
            change: Change {
                status: "M".into(),
                path: path.into(),
                from: None,
            },
            lines,
        }
    }

    fn guide(paths: &[&str]) -> Guide {
        Guide {
            rev: Rev::WorkingCopy,
            draft: GuideDraft {
                summary: "One.\nTwo.".into(),
                sections: vec![GuideSection {
                    title: "Core".into(),
                    kind: GuideKind::Core,
                    explanation: "Why.".into(),
                    items: paths
                        .iter()
                        .map(|path| GuideItem {
                            path: (*path).into(),
                            hunks: None,
                        })
                        .collect(),
                }],
            },
            digests: BTreeMap::new(),
        }
    }

    fn confirmed(files: &[ReviewFile], bound: usize) -> Confirmed {
        Confirmed {
            rev: Rev::WorkingCopy,
            at_ms: 7,
            files: snapshot(files, bound),
        }
    }

    #[test]
    fn a_change_nobody_confirmed_has_nothing_to_compare_with() {
        let now = [file("a", &["x"])];
        let since = since(None, &now, None);
        assert_eq!(since.confirmed_at_ms, None);
        assert!(since.files.is_empty());
        assert_eq!(since.token, token(&now));
    }

    #[test]
    fn a_change_left_alone_since_it_was_confirmed_has_no_changes() {
        let now = [file("a", &["x"]), file("b", &["y"])];
        let since = since(Some(&confirmed(&now, 1000)), &now, Some(&guide(&["a"])));
        assert!(since.files.is_empty());
        assert_eq!(since.unchanged, 2);
        assert_eq!(since.confirmed_at_ms, Some(7));
    }

    #[test]
    fn added_changed_and_removed_files_are_reported_with_the_ones_the_guide_leaves_out() {
        let then = [
            file("changed", &["1", "2", "3"]),
            file("gone", &["g"]),
            file("same", &["s"]),
        ];
        let now = [
            file("added", &["n"]),
            file("changed", &["1", "two", "3"]),
            file("same", &["s"]),
        ];
        let since = since(
            Some(&confirmed(&then, 1000)),
            &now,
            Some(&guide(&["changed", "gone"])),
        );
        let seen: Vec<_> = since
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.change, f.mention, f.history_expired))
            .collect();
        assert_eq!(
            seen,
            [
                ("added", SinceChange::Added, GuideMention::NotInGuide, false),
                (
                    "changed",
                    SinceChange::Changed,
                    GuideMention::InGuide,
                    false
                ),
                ("gone", SinceChange::Removed, GuideMention::InGuide, false),
            ]
        );
        assert_eq!(since.unchanged, 1);
        // An added file reads as its diff now; a removed one as it was.
        assert_eq!(since.files[0].lines, now[0].lines);
        assert_eq!(since.files[2].lines, then[1].lines);
        // A changed file reads as the difference of the two diffs.
        let texts: Vec<_> = since.files[1]
            .lines
            .iter()
            .map(|l| l.text.as_str())
            .collect();
        assert_eq!(texts, [" +1", "-+2", "++two", " +3"]);
        let mentions = super::since(Some(&confirmed(&then, 1000)), &now, None);
        assert!(
            mentions
                .files
                .iter()
                .all(|f| f.mention == GuideMention::NoGuide)
        );
    }

    #[test]
    fn lines_over_the_bound_are_given_up_and_the_file_says_its_history_expired() {
        let then = [file("big", &["aaaaaaaaaa"; 5]), file("small", &["x"])];
        let kept = confirmed(&then, 20);
        assert_eq!(kept.files[0].lines, None);
        assert!(kept.files[1].lines.is_some());
        let now = [file("big", &["aaaaaaaaaa", "b"]), file("small", &["x"])];
        let since = since(Some(&kept), &now, None);
        assert_eq!(since.files.len(), 1);
        let big = &since.files[0];
        assert_eq!(
            (big.path.as_str(), big.change),
            ("big", SinceChange::Changed)
        );
        assert!(big.history_expired);
        assert_eq!(big.lines, now[0].lines);
        // A removed file whose lines were given up says so as well.
        let removed = super::since(Some(&kept), &[file("small", &["x"])], None);
        assert!(removed.files[0].history_expired && removed.files[0].lines.is_empty());
    }

    #[test]
    fn the_oldest_confirmed_points_lose_their_lines_first_and_keep_their_digests() {
        let dir = tempfile::tempdir().unwrap();
        let files = [file("a", &["aaaaaaaaaa"; 3])];
        let caps = Caps {
            change: 1000,
            total: size(&files[0].lines) + 5,
        };
        let (one, two) = (Path::new("/one"), Path::new("/two"));
        confirm(dir.path(), one, &Rev::WorkingCopy, &files, 1, caps).unwrap();
        confirm(dir.path(), two, &Rev::WorkingCopy, &files, 2, caps).unwrap();
        let old = load(dir.path(), one, &Rev::WorkingCopy).unwrap().unwrap();
        let new = load(dir.path(), two, &Rev::WorkingCopy).unwrap().unwrap();
        assert_eq!(old.files[0].lines, None);
        assert_eq!(old.files[0].digest, files[0].digest);
        assert!(new.files[0].lines.is_some());
    }

    #[test]
    fn confirmed_points_are_kept_per_worktree_and_change_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let (w, other) = (Path::new("/w"), Path::new("/other"));
        let (a, b) = (Rev::WorkingCopy, Rev::Base("abc".into()));
        let first = [file("a", &["1"])];
        let second = [file("a", &["2"])];
        confirm(dir.path(), w, &a, &first, 1, CAPS).unwrap();
        confirm(dir.path(), w, &a, &second, 2, CAPS).unwrap();
        assert_eq!(load(dir.path(), w, &b).unwrap(), None);
        assert_eq!(load(dir.path(), other, &a).unwrap(), None);
        let kept = load(dir.path(), w, &a).unwrap().unwrap();
        assert_eq!(kept.at_ms, 2);
        assert_eq!(kept.files[0].digest, second[0].digest);
    }

    #[test]
    fn a_confirmed_point_round_trips_through_json() {
        let kept = confirmed(&[file("メモ", &["x"])], 1000);
        let json = serde_json::to_string(&kept).unwrap();
        assert_eq!(serde_json::from_str::<Confirmed>(&json).unwrap(), kept);
    }
}
