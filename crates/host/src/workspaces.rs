//! The workspaces the tree keeps, kept in the instance's state folder from
//! one run to the next: each one something ran in outside the folders for
//! temporary files, or one the user added, until the user takes it out of the
//! tree.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const FILE: &str = "workspaces.json";

/// Taken while what is kept is read, changed and written again.
static KEEPING: Mutex<()> = Mutex::new(());

/// The root of the workspace holding `dir`: its repository's when git holds
/// it, the scratch folder's for one below it, or else the directory itself.
pub async fn root_of(dir: &Path) -> PathBuf {
    let scratch = crate::paths::scratch_dir();
    if dir.starts_with(&scratch) {
        return scratch;
    }
    tsumugi_vcs::inspect(dir)
        .await
        .map_or_else(|| dir.to_owned(), |worktree| worktree.repo)
}

/// Whether `root` is, or is in, a folder for temporary files: a trial run
/// there leaves no row once it has ended.
pub(crate) fn is_temporary(root: &Path) -> bool {
    root.starts_with(std::env::temp_dir())
        || ["/tmp", "/var/tmp"].iter().any(|dir| root.starts_with(dir))
}

/// The workspaces kept in `directory`, none before any is.
pub fn load(directory: &Path) -> Result<BTreeSet<PathBuf>, String> {
    parse(directory, &read(directory)?)
}

fn read(directory: &Path) -> Result<Vec<u8>, String> {
    let path = directory.join(FILE);
    match std::fs::read(&path) {
        Ok(bytes) => Ok(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(b"[]".to_vec()),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

fn parse(directory: &Path, bytes: &[u8]) -> Result<BTreeSet<PathBuf>, String> {
    serde_json::from_slice(bytes)
        .map_err(|error| format!("cannot read {}: {error}", directory.join(FILE).display()))
}

#[derive(Default)]
pub(crate) struct Cached {
    bytes: Option<Vec<u8>>,
    kept: BTreeSet<PathBuf>,
    members: Vec<PathBuf>,
}

impl Cached {
    // A replacement can have both the same size and the same timestamp.
    fn refresh(&mut self, directory: &Path, members: &[PathBuf]) -> Result<bool, String> {
        let _keeping = KEEPING.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = read(directory)?;
        let changed = self.bytes.as_ref() != Some(&bytes);
        if !changed && self.members == members {
            return Ok(false);
        }
        let mut kept = if changed {
            parse(directory, &bytes)?
        } else {
            self.kept.clone()
        };
        let before = kept.len();
        kept.extend(members.iter().cloned());
        self.bytes = Some(if kept.len() != before {
            write(directory, &kept)?
        } else {
            bytes
        });
        self.kept = kept;
        self.members = members.to_vec();
        Ok(changed)
    }

    pub(crate) fn directories(
        &mut self,
        directory: &Path,
        members: &[PathBuf],
    ) -> Result<Vec<PathBuf>, String> {
        if let Err(error) = self.refresh(directory, members) {
            // A failed write must not hide the workspaces still readable.
            let kept = load(directory)?;
            tracing::warn!(%error, "cannot keep the projects' repositories in the tree");
            return Ok(kept.into_iter().filter(|dir| dir.is_dir()).collect());
        }
        Ok(self
            .kept
            .iter()
            .filter(|dir| dir.is_dir())
            .cloned()
            .collect())
    }
}

/// Keep `roots` in `directory` besides what it keeps; whether that kept any
/// not kept before. What cannot be read is left as it is rather than written
/// over.
pub fn keep(directory: &Path, roots: impl IntoIterator<Item = PathBuf>) -> Result<bool, String> {
    change(directory, |kept| {
        roots
            .into_iter()
            .fold(false, |added, root| kept.insert(root) | added)
    })
}

/// Keep `root` in `directory` no more; whether it was kept.
pub fn forget(directory: &Path, root: &Path) -> Result<bool, String> {
    change(directory, |kept| kept.remove(root))
}

fn change(
    directory: &Path,
    make: impl FnOnce(&mut BTreeSet<PathBuf>) -> bool,
) -> Result<bool, String> {
    let _keeping = KEEPING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut kept = load(directory)?;
    if !make(&mut kept) {
        return Ok(false);
    }
    write(directory, &kept)?;
    Ok(true)
}

fn write(directory: &Path, kept: &BTreeSet<PathBuf>) -> Result<Vec<u8>, String> {
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec_pretty(kept).map_err(|error| error.to_string())?;
    tsumugi_sys::fs::replace(directory.join(FILE), &bytes, 0o644)
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(directory: &Path) -> Vec<PathBuf> {
        load(directory).unwrap().into_iter().collect()
    }

    #[test]
    fn unchanged_workspaces_reuse_the_parse_and_same_size_edits_are_seen() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut cache = Cached::default();
        let path = root.join(FILE);
        std::fs::write(&path, r#"["a"]"#).unwrap();
        assert!(cache.refresh(root, &[]).unwrap());
        assert!(!cache.refresh(root, &[]).unwrap());
        std::fs::write(&path, r#"["b"]"#).unwrap();
        assert!(cache.refresh(root, &[]).unwrap());
        assert_eq!(cache.kept, BTreeSet::from([PathBuf::from("b")]));
        let members = [PathBuf::from("repo")];
        cache.refresh(root, &members).unwrap();
        assert!(load(root).unwrap().contains(&members[0]));
        assert!(!cache.refresh(root, &members).unwrap());
        std::fs::remove_file(path).unwrap();
        cache.refresh(root, &members).unwrap();
        assert_eq!(load(root).unwrap(), BTreeSet::from(members));
    }

    #[test]
    fn only_folders_for_temporary_files_are_temporary() {
        assert!(is_temporary(Path::new("/tmp")));
        assert!(is_temporary(Path::new("/var/tmp/probe")));
        assert!(is_temporary(&std::env::temp_dir().join("probe")));
        assert!(!is_temporary(Path::new("/home/me/tmp")));
        assert!(!is_temporary(Path::new("/tmpfiles")));
    }

    #[test]
    fn nothing_is_kept_before_anything_is() {
        let directory = tempfile::tempdir().unwrap();
        assert!(kept(directory.path()).is_empty());
    }

    #[test]
    fn what_is_kept_stays_until_it_is_forgotten() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        assert!(keep(root, ["/api".into(), "/notes".into()]).unwrap());
        assert!(!keep(root, ["/api".into()]).unwrap());
        assert_eq!(kept(root), [PathBuf::from("/api"), "/notes".into()]);
        assert!(forget(root, Path::new("/api")).unwrap());
        assert!(!forget(root, Path::new("/api")).unwrap());
        assert_eq!(kept(root), [PathBuf::from("/notes")]);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_written_over() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(root.join(FILE), "not json").unwrap();
        assert!(keep(root, ["/api".into()]).is_err());
        assert_eq!(
            std::fs::read_to_string(root.join(FILE)).unwrap(),
            "not json"
        );
    }
}
