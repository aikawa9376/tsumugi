//! Marking a folder trusted for the agent about to start in it, so that
//! agent asks nothing first. Each agent that keeps a record of trusted
//! folders has its own way in its own module; the rest have nothing to write.

use std::path::{Path, PathBuf};

use tsumugi_model::Agent;

use crate::AgentContext;

/// Mark `dir` trusted for the agent `context` starts, which keeps its record
/// where `home` and the context say. What the record already holds stays as
/// it was, and so does a decision made about `dir` or a folder above it,
/// whichever way it went. An agent that keeps no record Tsumugi can write
/// safely (Cursor, OpenCode, a generic command) is left alone.
pub fn folder(context: &AgentContext, home: &Path, dir: &Path) -> std::io::Result<()> {
    let dir = tsumugi_sys::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    match context.agent() {
        Agent::Claude => crate::claude::places::trust(context, home, &dir),
        Agent::Codex => crate::codex::trust(context, home, &dir),
        Agent::Pi => crate::pi::trust(context, home, &dir),
        Agent::Antigravity => crate::antigravity::trust(home, &dir),
        Agent::Cursor | Agent::OpenCode | Agent::Generic => Ok(()),
    }
}

/// Rewrite the record at `path` through `change`, which is given what it
/// holds (`missing` when there is no file) and answers the whole new text, or
/// nothing when there is nothing to change. The new text is put beside the
/// record and moved over it whole, so the agent never reads it half written;
/// a record that is a link is changed where it points, and keeps its
/// permissions.
pub(crate) fn edit(
    path: &Path,
    missing: &str,
    change: impl FnOnce(&str) -> Option<String>,
) -> std::io::Result<()> {
    let target = tsumugi_sys::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = match std::fs::read_to_string(&target) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => missing.to_owned(),
        Err(e) => return Err(e),
    };
    let Some(next) = change(&text) else {
        return Ok(());
    };
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    tsumugi_sys::fs::replace(&target, next, mode_of(&target))
}

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).map_or(0o600, |m| m.permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn mode_of(_: &Path) -> u32 {
    0o600
}

/// `dir` and the folders above it, the nearest first.
pub(crate) fn nearest_first(dir: &Path) -> impl Iterator<Item = PathBuf> {
    dir.ancestors().map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use tsumugi_model::Agent;

    use super::*;

    #[test]
    fn an_agent_with_no_record_to_write_is_left_alone() {
        let home = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        for agent in [Agent::Cursor, Agent::OpenCode] {
            let context = AgentContext::builtin(agent);
            folder(&context, home.path(), dir.path()).unwrap();
        }
        assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_record_that_is_a_link_is_changed_where_it_points_and_keeps_its_mode() {
        let kept = tempfile::tempdir().unwrap();
        let real = kept.path().join("real.json");
        std::fs::write(&real, "{}").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
            let link = kept.path().join("link.json");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            edit(&link, "", |_| Some("{\"a\":1}".into())).unwrap();
            assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
            assert_eq!(std::fs::read_to_string(&real).unwrap(), "{\"a\":1}");
            assert_eq!(
                std::fs::metadata(&real).unwrap().permissions().mode() & 0o777,
                0o640
            );
        }
    }

    #[test]
    fn a_missing_record_is_made_and_an_unchanged_one_is_not_written() {
        let kept = tempfile::tempdir().unwrap();
        let path = kept.path().join("a").join("trust.json");
        edit(&path, "{}", |text| {
            assert_eq!(text, "{}");
            None
        })
        .unwrap();
        assert!(!path.exists());
        edit(&path, "{}", |_| Some("{\"x\":true}".into())).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"x\":true}");
    }
}
