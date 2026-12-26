//! Which worktree and repository a directory lies in, as git names them.

use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use tsumugi_model::Worktree;

use crate::run_read;

/// The main checkout of the repository a worktree belongs to, from git's
/// common directory and the `core.worktree` it names: the directory holding
/// `.git` for an ordinary checkout, the work tree it names for a submodule,
/// the directory itself for a bare repository.
pub fn repo_root(common_dir: &Path, work_tree: Option<&Path>) -> PathBuf {
    if let Some(work_tree) = work_tree {
        work_tree.to_path_buf()
    } else if common_dir.file_name().is_some_and(|n| n == ".git") {
        common_dir.parent().unwrap_or(common_dir).to_path_buf()
    } else {
        common_dir.to_path_buf()
    }
}

/// Ask git what `path` is. `None` when it is not inside a git worktree.
pub async fn inspect(path: &Path) -> Option<Worktree> {
    if outside_git(path) {
        return None;
    }
    let dir = path.to_str()?;
    let out = run_read(
        "git",
        &[
            "-C",
            dir,
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-common-dir",
        ],
        None,
    )
    .await
    .ok()?;
    let mut lines = out.lines();
    let top = PathBuf::from(lines.next()?);
    let common = PathBuf::from(lines.next()?);
    let work_tree = main_work_tree(&common).await;
    let branch = run_read("git", &["-C", dir, "branch", "--show-current"], None)
        .await
        .ok()
        .map(|b| b.trim().to_string())
        .filter(|b| !b.is_empty());
    Some(Worktree {
        path: top,
        repo: repo_root(&common, work_tree.as_deref()),
        branch,
    })
}

/// The work tree a repository's own config names, as a submodule's does; read
/// from the config file, as git leaves `core.worktree` unapplied in a linked
/// worktree.
async fn main_work_tree(common_dir: &Path) -> Option<PathBuf> {
    let config = common_dir.join("config");
    let out = run_read(
        "git",
        &[
            "config",
            "--file",
            config.to_str()?,
            "--get",
            "core.worktree",
        ],
        None,
    )
    .await
    .ok()?;
    let joined = common_dir.join(out.trim_end_matches('\n'));
    Some(tsumugi_sys::fs::canonicalize(&joined).unwrap_or(joined))
}

/// The repository a directory belongs to, as Git names its shared directory,
/// so worktrees of one repository answer the same.
pub async fn common_dir(dir: &Path) -> Option<PathBuf> {
    tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Git);
    let output = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::process::Command::new("git")
            .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
            .current_dir(dir)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    output
        .status
        .success()
        .then(|| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()))
}

/// The git directory shared by every worktree of the repository when `dir`
/// lies in a linked worktree, whose `.git` is a file naming its own git
/// directory.
pub fn linked_common_dir(dir: &Path) -> Option<PathBuf> {
    let dot_git = dot_git(dir)?;
    let git = git_pointer(&dot_git)?;
    tsumugi_sys::fs::canonicalize(shared_git_dir(&git)).ok()
}

/// The common directory of a linked checkout rooted exactly at `path`.
/// Submodules and ordinary checkouts have no separate common directory.
pub fn linked_worktree_common_dir(path: &Path) -> Option<PathBuf> {
    let private = git_pointer(&path.join(".git"))?;
    let relative = metadata_text(&private.join("commondir"))?;
    let relative = relative.trim_end_matches(['\r', '\n']);
    if relative.is_empty() {
        return None;
    }
    tsumugi_sys::fs::canonicalize(private.join(relative)).ok()
}

fn dot_git(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .map(|ancestor| ancestor.join(".git"))
        .find(|candidate| candidate.exists())
}

/// Whether nothing at or above `dir` makes it a git worktree, told without
/// starting git. Git goes by the real path, so a link into a worktree is in it.
pub fn outside_git(dir: &Path) -> bool {
    dot_git(dir).is_none()
        && tsumugi_sys::fs::canonicalize(dir).is_ok_and(|real| dot_git(&real).is_none())
}

fn git_pointer(dot_git: &Path) -> Option<PathBuf> {
    let pointer = metadata_text(dot_git)?;
    let git = pointer.trim().strip_prefix("gitdir:")?.trim();
    Some(dot_git.parent()?.join(git))
}

fn shared_git_dir(git: &Path) -> PathBuf {
    match metadata_text(&git.join("commondir")) {
        Some(relative) => git.join(relative.trim()),
        None => git.to_path_buf(),
    }
}

fn metadata_text(path: &Path) -> Option<String> {
    let metadata = std::fs::metadata(path).ok()?;
    // These are paths or a ref, small enough to read on the watcher's beat.
    if !metadata.is_file() || metadata.len() > 128 * 1024 {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

type FileStamp = (u64, Option<std::time::SystemTime>);

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let metadata = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some((metadata.len(), metadata.modified().ok()))
}

/// The worktree's Git metadata and its current ref, observed without Git.
/// Unstaged edits can leave all of it unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryStamp {
    git_dir: PathBuf,
    common_dir: PathBuf,
    index: Option<FileStamp>,
    head: (String, Option<FileStamp>),
    config: [Option<FileStamp>; 2],
    packed_refs: Option<FileStamp>,
    branch: Option<FileStamp>,
}

impl RepositoryStamp {
    pub(crate) fn is_in(&self, repository: &Path) -> bool {
        tsumugi_sys::fs::canonicalize(&self.common_dir).is_ok_and(|common| common == repository)
    }

    pub(crate) fn patch_config_files(&self) -> [PathBuf; 3] {
        [
            self.common_dir.join("info/attributes"),
            self.common_dir.join("config"),
            self.git_dir.join("config.worktree"),
        ]
    }
}

pub fn repository_stamp(dir: &Path) -> Option<RepositoryStamp> {
    let dot_git = dot_git(dir)?;
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else {
        git_pointer(&dot_git)?
    };
    let common_dir = shared_git_dir(&git_dir);
    let head_path = git_dir.join("HEAD");
    let head = metadata_text(&head_path)?;
    let branch = head.trim().strip_prefix("ref:").and_then(|name| {
        let name = Path::new(name.trim());
        if !name.starts_with("refs")
            || !name.components().all(|c| matches!(c, Component::Normal(_)))
        {
            return None;
        }
        file_stamp(&common_dir.join(name))
    });
    Some(RepositoryStamp {
        index: file_stamp(&git_dir.join("index")),
        head: (head, file_stamp(&head_path)),
        config: [
            file_stamp(&common_dir.join("config")),
            file_stamp(&git_dir.join("config.worktree")),
        ],
        packed_refs: file_stamp(&common_dir.join("packed-refs")),
        branch,
        git_dir,
        common_dir,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsumugi-vcs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_repository_of_an_ordinary_checkout_holds_its_git_directory() {
        assert_eq!(
            repo_root(Path::new("/src/api/.git"), None),
            PathBuf::from("/src/api")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_is_outside_git_unless_it_or_what_it_links_to_lies_in_a_worktree() {
        let dir = scratch("outside");
        let (plain, inner) = (dir.join("plain"), dir.join("repo/src"));
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::create_dir(dir.join("repo/.git")).unwrap();
        std::os::unix::fs::symlink(&inner, dir.join("link")).unwrap();
        assert!(outside_git(&plain));
        assert!(!outside_git(&inner));
        assert!(!outside_git(&dir.join("link")));
        assert!(!outside_git(&dir.join("gone")), "left to git to tell");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_bare_repository_is_its_own_root() {
        assert_eq!(
            repo_root(Path::new("/src/api.git"), None),
            PathBuf::from("/src/api.git")
        );
    }

    #[test]
    fn a_repository_naming_its_work_tree_has_it_as_the_root() {
        assert_eq!(
            repo_root(
                Path::new("/src/app/.git/modules/lib"),
                Some(Path::new("/src/app/lib"))
            ),
            PathBuf::from("/src/app/lib")
        );
    }

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args(["-c", "protocol.file.allow=always"])
            .args(["-c", "user.name=a", "-c", "user.email=a@b"])
            .args(args)
            .current_dir(dir)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    /// A repository `app` holding `lib` as a submodule; the submodule's path.
    fn submodule(name: &str) -> PathBuf {
        let dir = tsumugi_sys::fs::canonicalize(scratch(name)).unwrap();
        for repo in ["lib", "app"] {
            git(&dir, &["init", "-q", "-b", "trunk", repo]);
            git(
                &dir.join(repo),
                &["commit", "-q", "--allow-empty", "-m", "c"],
            );
        }
        let lib = dir.join("lib");
        git(
            &dir.join("app"),
            &["submodule", "-q", "add", lib.to_str().unwrap(), "lib"],
        );
        dir.join("app").join("lib")
    }

    #[tokio::test]
    async fn a_submodule_is_inspected_as_its_own_main_checkout() {
        let sub = submodule("submodule");
        let w = inspect(&sub).await.unwrap();
        assert_eq!(tsumugi_sys::fs::canonicalize(&w.path).unwrap(), sub);
        assert_eq!(tsumugi_sys::fs::canonicalize(&w.repo).unwrap(), sub);
    }

    #[tokio::test]
    async fn a_submodule_lists_its_checkout_rather_than_its_git_directory() {
        let sub = submodule("submodule-list");
        let w = inspect(&sub).await.unwrap();
        let listed = git::worktrees(&w.repo).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].path, w.repo);
        assert_eq!(listed[0].repo, w.repo);
    }

    #[tokio::test]
    async fn a_git_checkout_is_inspected_as_a_worktree_of_itself() {
        let dir = scratch("git");
        let ok = std::process::Command::new("git")
            .args(["init", "-q", "-b", "trunk"])
            .current_dir(&dir)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let w = inspect(&dir).await.unwrap();
        let real = tsumugi_sys::fs::canonicalize(&dir).unwrap();
        assert_eq!(tsumugi_sys::fs::canonicalize(&w.path).unwrap(), real);
        assert_eq!(tsumugi_sys::fs::canonicalize(&w.repo).unwrap(), real);
        assert_eq!(w.branch.as_deref(), Some("trunk"));
    }

    #[tokio::test]
    async fn a_directory_outside_git_is_not_a_worktree() {
        let dir = scratch("nogit");
        assert!(inspect(&dir).await.is_none());
    }
}
