//! How either window words the rows of the worktree sheets.
use tsumugi_model::{CleanupEntry, StartPoint};

/// What a place to start a worktree from is, said beside its name.
pub fn start_kind(point: &StartPoint) -> String {
    match point {
        StartPoint::Head => "the checkout's commit".into(),
        StartPoint::Local { .. } => "branch".into(),
        StartPoint::Remote { remote, .. } => format!("{remote}, fetched first"),
        StartPoint::Rev { .. } => "revision".into(),
    }
}

/// A worktree listed to be cleaned up, by its branch or its directory.
pub fn cleanup_name(entry: &CleanupEntry) -> String {
    entry.standing.branch.clone().unwrap_or_else(|| {
        entry.path.file_name().map_or_else(
            || entry.path.display().to_string(),
            |f| f.to_string_lossy().into_owned(),
        )
    })
}
