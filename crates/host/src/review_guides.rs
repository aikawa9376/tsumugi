//! The review guides kept for each worktree and change.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tsumugi_model::repository::Rev;
use tsumugi_model::review::{Guide, GuideDraft, GuideFreshness, JudgedGuide};
use tsumugi_protocol::Answer;
use tsumugi_vcs::generate::ReviewFile;

static KEEPING: Mutex<()> = Mutex::new(());
const FILE: &str = "review-guides.json";
type Kept = BTreeMap<String, Vec<Guide>>;

fn read(directory: &Path) -> Result<Kept, String> {
    let path = directory.join(FILE);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("cannot read {}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Kept::default()),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

pub(crate) fn load(directory: &Path, worktree: &Path, rev: &Rev) -> Result<Option<Guide>, String> {
    Ok(read(directory)?
        .remove(worktree.to_string_lossy().as_ref())
        .and_then(|guides| guides.into_iter().find(|guide| &guide.rev == rev)))
}

fn change(
    directory: &Path,
    change: impl FnOnce(&mut Kept) -> Result<(), String>,
) -> Result<(), String> {
    let _keeping = KEEPING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut kept = read(directory)?;
    change(&mut kept)?;
    kept.retain(|path, _| !matches!(Path::new(path).try_exists(), Ok(false)));
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec(&kept).map_err(|error| error.to_string())?;
    tsumugi_sys::fs::replace(directory.join(FILE), bytes, 0o600).map_err(|error| error.to_string())
}

pub(crate) enum Replacement {
    Any,
    Unchanged(Option<Guide>),
}

pub(crate) fn keep(
    directory: &Path,
    worktree: &Path,
    guide: Guide,
    replacement: Replacement,
) -> Result<(), String> {
    change(directory, |kept| {
        let guides = kept
            .entry(worktree.to_string_lossy().into_owned())
            .or_default();
        if let Replacement::Unchanged(prior) = replacement
            && guides.iter().find(|saved| saved.rev == guide.rev) != prior.as_ref()
        {
            return Err("The saved review guide changed while the agent was writing".into());
        }
        guides.retain(|prior| prior.rev != guide.rev);
        guides.push(guide);
        Ok(())
    })
}

pub(crate) fn delete(directory: &Path, worktree: &Path, rev: &Rev) -> Result<(), String> {
    change(directory, |kept| {
        let worktree = worktree.to_string_lossy();
        if let Some(guides) = kept.get_mut(worktree.as_ref()) {
            guides.retain(|guide| &guide.rev != rev);
            if guides.is_empty() {
                kept.remove(worktree.as_ref());
            }
        }
        Ok(())
    })
}

pub(crate) async fn current(worktree: PathBuf, rev: Rev) -> Result<Option<Guide>, String> {
    let directory = crate::paths::instance_state();
    crate::asks::blocking(move || load(&directory, &worktree, &rev)).await
}

pub(crate) async fn diff(worktree: &Path, rev: &Rev) -> Result<Vec<ReviewFile>, String> {
    let max = crate::settings::current().details.diff_lines;
    tsumugi_vcs::generate::review_diff(worktree, rev, max)
        .await
        .map_err(|error| format!("Cannot read the change for a review guide: {error}"))
}

fn digests(files: &[ReviewFile]) -> BTreeMap<String, String> {
    files
        .iter()
        .map(|file| (file.change.path.clone(), file.digest.clone()))
        .collect()
}

pub(crate) async fn judge(worktree: &Path, guide: Guide) -> JudgedGuide {
    let freshness = match diff(worktree, &guide.rev).await {
        Ok(files) => guide.judge(&digests(&files)),
        Err(_) => GuideFreshness::Stale {
            paths: guide.digests.keys().cloned().collect(),
        },
    };
    JudgedGuide { guide, freshness }
}

pub(crate) async fn keep_draft(
    worktree: PathBuf,
    rev: Rev,
    draft: GuideDraft,
) -> Result<Answer, String> {
    let judged = save_draft(crate::paths::instance_state(), worktree, rev, draft).await?;
    Ok(Answer::ReviewGuide {
        guide: Some(Box::new(judged)),
    })
}

pub(crate) async fn save_draft(
    directory: PathBuf,
    worktree: PathBuf,
    rev: Rev,
    draft: GuideDraft,
) -> Result<JudgedGuide, String> {
    let files = diff(&worktree, &rev).await?;
    if files.is_empty() {
        return Err("There is no change to write a review guide for".into());
    }
    let guide = checked(rev, draft, &files)?;
    save(directory, worktree, guide, Replacement::Any).await
}

pub(crate) async fn keep_judged(
    worktree: PathBuf,
    guide: Guide,
    replacement: Replacement,
) -> Result<Answer, String> {
    let judged = save(crate::paths::instance_state(), worktree, guide, replacement).await?;
    Ok(Answer::ReviewGuide {
        guide: Some(Box::new(judged)),
    })
}

async fn save(
    directory: PathBuf,
    worktree: PathBuf,
    guide: Guide,
    replacement: Replacement,
) -> Result<JudgedGuide, String> {
    let at = worktree.clone();
    let stored = guide.clone();
    crate::asks::blocking(move || keep(&directory, &at, stored, replacement)).await?;
    Ok(judge(&worktree, guide).await)
}

pub(crate) fn parse(reply: &str) -> Result<GuideDraft, String> {
    serde_json::from_str(&tsumugi_model::answer_text(reply))
        .map_err(|error| format!("Invalid review guide JSON: {error}"))
}

pub(crate) fn checked(rev: Rev, draft: GuideDraft, files: &[ReviewFile]) -> Result<Guide, String> {
    let summary = draft.summary.lines().collect::<Vec<_>>();
    if !(2..=3).contains(&summary.len()) || summary.iter().any(|line| line.trim().is_empty()) {
        return Err("A review guide summary must have two or three nonempty lines".into());
    }
    if draft.sections.is_empty() {
        return Err("A review guide must have at least one section".into());
    }
    let hunks_by_path: BTreeMap<_, _> = files
        .iter()
        .map(|file| (file.change.path.as_str(), file.hunk_count()))
        .collect();
    for section in &draft.sections {
        if section.title.trim().is_empty()
            || section.explanation.trim().is_empty()
            || section.items.is_empty()
        {
            return Err(
                "Each review guide section needs a title, explanation and at least one item".into(),
            );
        }
        for item in &section.items {
            let Some(&count) = hunks_by_path.get(item.path.as_str()) else {
                return Err(format!(
                    "Review guide path {:?} is not a changed file",
                    item.path
                ));
            };
            if let Some(hunks) = &item.hunks {
                let mut seen = BTreeSet::new();
                if hunks.is_empty()
                    || hunks
                        .iter()
                        .any(|&hunk| hunk == 0 || hunk > count || !seen.insert(hunk))
                {
                    return Err(format!(
                        "Review guide has an invalid or repeated hunk number for {:?}",
                        item.path
                    ));
                }
            }
        }
    }
    Ok(Guide {
        rev,
        draft,
        digests: digests(files),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::repository::{Change, DiffKind, DiffLine};

    fn guide(rev: Rev, summary: &str) -> Guide {
        Guide {
            rev,
            draft: GuideDraft {
                summary: summary.into(),
                sections: vec![],
            },
            digests: BTreeMap::new(),
        }
    }

    #[test]
    fn a_guide_is_kept_replaced_and_deleted_only_for_its_worktree_and_change() {
        let state = tempfile::tempdir().unwrap();
        let (worktree, other) = (state.path(), state.path().parent().unwrap());
        let one = guide(Rev::WorkingCopy, "old");
        let two = guide(Rev::Commit("abc".into()), "commit");
        let new = guide(Rev::WorkingCopy, "new");
        assert_eq!(load(state.path(), worktree, &one.rev).unwrap(), None);
        keep(state.path(), worktree, one.clone(), Replacement::Any).unwrap();
        keep(state.path(), worktree, two.clone(), Replacement::Any).unwrap();
        keep(state.path(), other, one.clone(), Replacement::Any).unwrap();
        keep(state.path(), worktree, new.clone(), Replacement::Any).unwrap();
        assert_eq!(load(state.path(), worktree, &one.rev).unwrap(), Some(new));
        delete(state.path(), worktree, &one.rev).unwrap();
        assert_eq!(load(state.path(), worktree, &one.rev).unwrap(), None);
        assert_eq!(load(state.path(), worktree, &two.rev).unwrap(), Some(two));
        assert_eq!(load(state.path(), other, &one.rev).unwrap(), Some(one));
    }

    #[test]
    fn a_store_that_cannot_be_read_is_left_as_it_is() {
        let state = tempfile::tempdir().unwrap();
        let path = state.path().join(FILE);
        std::fs::write(&path, "broken").unwrap();
        let worktree = state.path();
        let new = guide(Rev::WorkingCopy, "new");
        assert!(keep(state.path(), worktree, new.clone(), Replacement::Any).is_err());
        assert!(delete(state.path(), worktree, &new.rev).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "broken");
    }

    #[test]
    fn generation_cannot_overwrite_a_guide_replaced_while_it_was_writing() {
        let state = tempfile::tempdir().unwrap();
        let worktree = state.path();
        let rev = Rev::WorkingCopy;
        let original = guide(rev.clone(), "original");
        let newer = guide(rev.clone(), "newer");
        keep(state.path(), worktree, original.clone(), Replacement::Any).unwrap();
        keep(state.path(), worktree, newer.clone(), Replacement::Any).unwrap();
        let old_result = guide(rev.clone(), "older result");
        let result = keep(
            state.path(),
            worktree,
            old_result,
            Replacement::Unchanged(Some(original)),
        );
        assert!(result.is_err());
        assert_eq!(load(state.path(), worktree, &rev).unwrap(), Some(newer));
    }

    const DRAFT: &str = r#"{"summary":"First.\nSecond.","sections":[{"title":"Core","kind":"core","explanation":"It works here.","items":[{"path":"a.rs","hunks":[1]}]}]}"#;

    fn files() -> Vec<ReviewFile> {
        vec![ReviewFile {
            digest: "digest".into(),
            change: Change {
                status: "M".into(),
                path: "a.rs".into(),
                from: None,
            },
            lines: vec![DiffLine {
                kind: DiffKind::Hunk,
                text: "@@ -1 +1 @@".into(),
            }],
        }]
    }

    #[test]
    fn guide_replies_can_be_bare_or_fenced_json() {
        let files = files();
        let plain = parse(DRAFT).unwrap();
        assert_eq!(plain, parse(&format!("  ```json\n{DRAFT}\n```\n")).unwrap());
        assert_eq!(plain, parse(&format!("```\n{DRAFT}\n```")).unwrap());
        let guide = checked(Rev::WorkingCopy, plain, &files).unwrap();
        assert_eq!(guide.digests["a.rs"], files[0].digest);
    }

    #[test]
    fn an_invalid_reply_cannot_replace_a_saved_guide() {
        let state = tempfile::tempdir().unwrap();
        let worktree = state.path();
        let rev = Rev::WorkingCopy;
        let files = files();
        let prior = checked(rev.clone(), parse(DRAFT).unwrap(), &files).unwrap();
        keep(state.path(), worktree, prior.clone(), Replacement::Any).unwrap();
        for (reply, why) in [
            (DRAFT.replace("a.rs", "../elsewhere"), "changed file"),
            (DRAFT.replace("[1]", "[0]"), "hunk number"),
            (DRAFT.replace("[1]", "[2]"), "hunk number"),
            (DRAFT.replace("[1]", "[1,1]"), "hunk number"),
            (DRAFT.replace("[1]", "[]"), "hunk number"),
            (DRAFT.replace("Core", "  "), "title"),
            (DRAFT.replace(r"First.\nSecond.", "One."), "summary"),
            (DRAFT.replace("core", "misc"), "JSON"),
            (format!("preamble\n{DRAFT}"), "JSON"),
        ] {
            let error = parse(&reply)
                .and_then(|d| checked(rev.clone(), d, &files))
                .unwrap_err();
            assert!(error.contains(why), "{error}");
            assert_eq!(
                load(state.path(), worktree, &rev).unwrap(),
                Some(prior.clone())
            );
        }
    }
}
