//! The content as the window draws it: the tabs bar, the windows of the
//! shown tab with the borders between them, and what each kind of window
//! shows, read from the content slice and what the work host listed.

pub(crate) mod bodies;
pub(crate) mod tabs_bar;
mod view;
mod window;

pub(crate) use tsumugi_core::content::*;
pub(crate) use view::*;

use std::path::Path;

fn named_path(name: &str, rest: &Path) -> String {
    if rest.as_os_str().is_empty() {
        name.to_owned()
    } else {
        format!("{name}/{}", rest.display())
    }
}

// Before the host has listed its bots, keep storage IDs out of the chrome.
fn bot_label(path: &Path) -> Option<String> {
    let root = path.ancestors().find(|dir| {
        dir.parent().and_then(Path::file_name) == Some("bots".as_ref())
            && dir.file_name().is_some_and(|id| {
                id.len() == 36
                    && id.as_encoded_bytes().iter().enumerate().all(|(at, byte)| {
                        if matches!(at, 8 | 13 | 18 | 23) {
                            *byte == b'-'
                        } else {
                            byte.is_ascii_hexdigit()
                        }
                    })
            })
    })?;
    Some(named_path("Bot", path.strip_prefix(root).ok()?))
}

pub(crate) fn short(path: &Path) -> String {
    if let Some(label) = bot_label(path) {
        return label;
    }
    tsumugi_core::picker::short(path, &crate::paths::home())
}

/// A worktree by name only: a task's by the task's title, any other by its
/// directory's name.
fn where_named(path: &Path, work: Option<&tsumugi_protocol::WorkSnapshot>) -> String {
    if let Some((bot, rest)) = tsumugi_core::tree::listed_projects(work)
        .iter()
        .flat_map(|project| &project.bots)
        .filter(|bot| !bot.home.as_os_str().is_empty())
        .filter_map(|bot| Some((bot, path.strip_prefix(&bot.home).ok()?)))
        .max_by_key(|(bot, _)| bot.home.components().count())
    {
        return named_path(&bot.name, rest);
    }
    if let Some(label) = bot_label(path) {
        return label;
    }
    tsumugi_core::tree::task_named(path, tsumugi_core::tree::listed_issues(work))
        .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| short(path))
}

#[test]
fn bot_folders_have_readable_labels() {
    assert_eq!(
        where_named(
            Path::new("/bots/a-readable-folder-with-a-longer-name"),
            None
        ),
        "a-readable-folder-with-a-longer-name"
    );
    assert_eq!(
        where_named(
            Path::new("/bots/023cba86-1234-1234-1234-123456789abc/topic"),
            None
        ),
        "Bot/topic"
    );
    assert_eq!(
        short(Path::new("/bots/023cba86-1234-1234-1234-123456789abc")),
        "Bot"
    );
}
