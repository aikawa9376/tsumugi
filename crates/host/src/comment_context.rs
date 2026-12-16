//! The lines around each review comment as the diff read when it was made,
//! in the instance's state folder, apart from the comments themselves. A
//! comment's id is never given to another, so a context never names the
//! wrong comment.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use tsumugi_model::review_resume::CommentContext;

/// Taken while what is kept is read, changed and written again.
static KEEPING: Mutex<()> = Mutex::new(());

const FILE: &str = "comment-context.json";

/// By the worktree's path, then the comment's id.
type Kept = BTreeMap<String, BTreeMap<u64, CommentContext>>;

fn read(directory: &Path) -> Result<Kept, String> {
    let path = directory.join(FILE);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("cannot read {}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Kept::default()),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

fn change(directory: &Path, change: impl FnOnce(&mut Kept) -> bool) -> Result<(), String> {
    let _keeping = KEEPING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut kept = read(directory)?;
    if !change(&mut kept) {
        return Ok(());
    }
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec(&kept).map_err(|error| error.to_string())?;
    tsumugi_sys::fs::replace(directory.join(FILE), bytes, 0o600).map_err(|error| error.to_string())
}

pub fn load(directory: &Path, worktree: &Path) -> Result<BTreeMap<u64, CommentContext>, String> {
    Ok(read(directory)?
        .remove(worktree.to_string_lossy().as_ref())
        .unwrap_or_default())
}

pub fn keep(
    directory: &Path,
    worktree: &Path,
    id: u64,
    context: CommentContext,
) -> Result<(), String> {
    change(directory, |kept| {
        kept.entry(worktree.to_string_lossy().into_owned())
            .or_default()
            .insert(id, context);
        true
    })
}

/// Forget the context of a comment its user deleted.
pub fn forget(directory: &Path, worktree: &Path, id: u64) -> Result<(), String> {
    change(directory, |kept| {
        let name = worktree.to_string_lossy();
        let Some(contexts) = kept.get_mut(name.as_ref()) else {
            return false;
        };
        let removed = contexts.remove(&id).is_some();
        if contexts.is_empty() {
            kept.remove(name.as_ref());
        }
        removed
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(text: &str) -> CommentContext {
        CommentContext {
            text: text.into(),
            before: vec![],
        }
    }

    #[test]
    fn a_context_is_kept_per_worktree_and_comment_until_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let (w, other) = (Path::new("/w"), Path::new("/other"));
        keep(dir.path(), w, 1, context("one")).unwrap();
        keep(dir.path(), w, 2, context("two")).unwrap();
        keep(dir.path(), other, 1, context("elsewhere")).unwrap();
        assert_eq!(load(dir.path(), w).unwrap()[&1].text, "one");
        assert_eq!(load(dir.path(), other).unwrap()[&1].text, "elsewhere");
        forget(dir.path(), w, 1).unwrap();
        assert_eq!(
            load(dir.path(), w)
                .unwrap()
                .keys()
                .copied()
                .collect::<Vec<_>>(),
            [2]
        );
        forget(dir.path(), w, 9).unwrap();
        assert!(load(dir.path(), Path::new("/none")).unwrap().is_empty());
    }
}
