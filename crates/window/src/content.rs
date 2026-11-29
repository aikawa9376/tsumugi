//! The content as the window draws it: the tabs bar, the windows of the
//! shown tab with the borders between them, and what each kind of window
//! shows, read from the content slice and what the work host listed.

pub(crate) mod bodies;
mod tabs_bar;
mod view;
mod window;

pub(crate) use tsumugi_core::content::*;
pub(crate) use view::*;

fn short(path: &std::path::Path) -> String {
    tsumugi_core::picker::short(path, &crate::paths::home())
}

/// A worktree by name only: a task's by the task's title, any other by its
/// directory's name.
fn where_named(path: &std::path::Path, tasks: &[tsumugi_model::LocalIssue]) -> String {
    tsumugi_core::tree::task_named(path, tasks)
        .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| short(path))
}
