//! Where a session works, as its agent's hooks tell it.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::Context;
use crate::delegation::{Error, Result, Session};

/// The directory a session that started in `started` and works in `cwd`
/// works in once its agent says it is in `dir`: the worktree `dir` lies in,
/// or `started` itself for the worktree it started in. None when that leaves
/// it where it is, or when `dir` lies in no worktree of the repository it
/// started in, as an agent that looks elsewhere does not work there.
pub(super) async fn place(started: &Path, cwd: &Path, dir: &Path) -> Option<PathBuf> {
    if dir == cwd {
        return None;
    }
    let now = tsumugi_vcs::inspect(dir).await?;
    let first = tsumugi_vcs::inspect(started).await?;
    if now.repo != first.repo {
        return None;
    }
    let to = if now.path == first.path {
        started.to_path_buf()
    } else {
        now.path
    };
    (!same(&to, cwd)).then_some(to)
}

/// Whether two paths name the same directory, as Git may spell through a
/// link what the session was given.
fn same(a: &Path, b: &Path) -> bool {
    a == b
        || tsumugi_sys::fs::canonicalize(a)
            .ok()
            .zip(tsumugi_sys::fs::canonicalize(b).ok())
            .is_some_and(|(a, b)| a == b)
}

/// Place the caller in the worktree its agent says it works in, `dir`: in
/// its tags, which the tree reads, and in its record, which its tools read.
pub(super) async fn here(context: &Context, caller: &Session, dir: PathBuf) -> Result<Value> {
    let Some(to) = place(caller.started_dir(), &caller.cwd, &dir).await else {
        return Ok(Value::Null);
    };
    if let Some(terminal) = caller.terminal {
        let listed = context.daemon.sessions().await.map_err(Error::storage)?;
        let held = listed
            .iter()
            .find(|s| s.id == terminal)
            .map(|s| tsumugi_term::tags::holding(&s.tags, crate::sessions::HERE))
            .unwrap_or_default();
        context
            .daemon
            .tag(terminal, crate::sessions::here_tags(&to), held)
            .await
            .map_err(Error::storage)?;
    }
    let id = caller.id;
    context.call(move |store| store.move_to(id, &to)).await?;
    context.watched.relist();
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A repository with a commit at `<dir>/<name>`.
    fn repository(dir: &Path, name: &str) -> PathBuf {
        let primary = std::fs::canonicalize(dir).unwrap().join(name);
        std::fs::create_dir_all(primary.join("src")).unwrap();
        git(&primary, &["init", "-q", "-b", "main"]);
        std::fs::write(primary.join("src/a.txt"), "a").unwrap();
        git(&primary, &["add", "."]);
        git(&primary, &["commit", "-q", "-m", "first"]);
        primary
    }

    async fn worktree(primary: &Path, name: &str) -> PathBuf {
        tsumugi_vcs::worktree::create(primary, name, None)
            .await
            .unwrap()
            .path
    }

    #[tokio::test]
    async fn a_session_moves_to_another_worktree_of_its_repository_and_back() {
        let dir = tempfile::tempdir().unwrap();
        let api = repository(dir.path(), "api");
        let fix = worktree(&api, "fix").await;

        assert_eq!(place(&api, &api, &fix).await, Some(fix.clone()));
        assert_eq!(
            place(&api, &api, &fix.join("src")).await,
            Some(fix.clone()),
            "a directory inside it places the session at the worktree"
        );
        assert_eq!(place(&api, &fix, &api).await, Some(api.clone()));
    }

    #[tokio::test]
    async fn a_session_back_in_the_worktree_it_started_in_works_where_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let api = repository(dir.path(), "api");
        let fix = worktree(&api, "fix").await;
        let started = api.join("src");

        assert_eq!(place(&started, &fix, &api).await, Some(started.clone()));
        assert_eq!(place(&started, &started, &api).await, None);
    }

    #[tokio::test]
    async fn a_session_stays_where_it_is_for_a_directory_it_only_looks_into() {
        let dir = tempfile::tempdir().unwrap();
        let api = repository(dir.path(), "api");
        let web = repository(dir.path(), "web");
        let plain = dir.path().join("plain");
        std::fs::create_dir(&plain).unwrap();

        assert_eq!(place(&api, &api, &web).await, None, "another repository");
        assert_eq!(place(&api, &api, &plain).await, None, "no worktree");
        assert_eq!(place(&api, &api, &api).await, None, "where it works");
        assert_eq!(place(&api, &api, &api.join("src")).await, None);
    }
}
