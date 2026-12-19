//! The content as the window draws it: the tabs bar, the windows of the
//! shown tab with the borders between them, and what each kind of window
//! shows, read from the content slice and what the work host listed.

pub(crate) mod bodies;
mod tabs_bar;
mod view;
mod window;

pub(crate) use tsumugi_core::content::*;
pub(crate) use view::*;

fn bot_label(path: &std::path::Path) -> Option<String> {
    let root = path.ancestors().find(|dir| {
        dir.parent().and_then(std::path::Path::file_name) == Some("bots".as_ref())
            && dir.file_name().is_some_and(|id| id.len() == 36)
    })?;
    Some(
        std::path::Path::new("Bot")
            .join(path.strip_prefix(root).ok()?)
            .display()
            .to_string(),
    )
}

pub(crate) fn short(path: &std::path::Path) -> String {
    if let Some(label) = bot_label(path) {
        return label;
    }
    tsumugi_core::picker::short(path, &crate::paths::home())
}

/// A worktree by name only: a task's by the task's title, any other by its
/// directory's name.
fn where_named(path: &std::path::Path, tasks: &[tsumugi_model::LocalIssue]) -> String {
    if let Some(label) = bot_label(path) {
        return label;
    }
    tsumugi_core::tree::task_named(path, tasks)
        .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| short(path))
}

#[test]
fn bot_folders_have_readable_labels() {
    assert_eq!(
        short(std::path::Path::new(
            "/bots/023cba86-1234-1234-1234-123456789abc"
        )),
        "Bot"
    );
}
