//! Whether a directory browser pages hang under is still there, as its work
//! host tells it.

use std::path::Path;

use tsumugi_protocol::{Answer, Ask};

/// Whether the directory at `path` is there, by what `ask` answers for the
/// work host; none when its answers do not tell. A refusal alone says nothing,
/// as a host that cannot be reached refuses too: the directory is gone only
/// when the host reads the nearest folder above it still there and does not
/// find the way to it in that.
pub(crate) async fn there(path: &Path, ask: impl AsyncFn(Ask) -> Answer) -> Option<bool> {
    if entries(&ask, format!("{}/", path.display()))
        .await
        .is_some()
    {
        return Some(true);
    }
    let mut missing = path;
    while let (Some(folder), Some(name)) = (missing.parent(), missing.file_name()) {
        let name = name.to_str()?;
        let typed = folder.join(name).to_str()?.to_owned();
        if let Some(found) = entries(&ask, typed.clone()).await {
            // A completion leaves hidden names out, which so are not known
            // to be missing.
            let listed = found
                .iter()
                .any(|entry| entry.path.trim_end_matches('/') == typed);
            return (!listed && !name.starts_with('.')).then_some(false);
        }
        missing = folder;
    }
    None
}

/// What the work host finds in the folder of `typed` by the name `typed`
/// ends with, none when it cannot read that folder.
async fn entries(
    ask: &impl AsyncFn(Ask) -> Answer,
    typed: String,
) -> Option<Vec<tsumugi_protocol::PathEntry>> {
    match ask(Ask::PathEntries { root: None, typed }).await {
        Answer::PathEntries { entries } => Some(entries),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_protocol::PathEntry;

    /// A work host whose folders are `folders`, answering as its completion
    /// does.
    async fn on(folders: &[&str], path: &str) -> Option<bool> {
        there(Path::new(path), async |ask| {
            let Ask::PathEntries { typed, .. } = ask else {
                panic!("{ask:?}")
            };
            let (folder, name) = typed.rsplit_once('/').unwrap();
            let root = if folder.is_empty() { "/" } else { folder };
            if !folders.contains(&root) {
                return Answer::Failed {
                    text: "No such file or directory (os error 2)".into(),
                };
            }
            let entries = folders
                .iter()
                .filter_map(|f| f.rsplit_once('/'))
                .filter(|(up, own)| {
                    *up == folder
                        && !own.is_empty()
                        && own.starts_with(name)
                        && !own.starts_with('.')
                })
                .map(|(up, own)| PathEntry {
                    path: format!("{up}/{own}/"),
                    directory: true,
                })
                .collect();
            Answer::PathEntries { entries }
        })
        .await
    }

    #[tokio::test]
    async fn a_directory_is_gone_only_when_the_host_reads_the_folder_that_held_it() {
        let folders = ["/", "/w", "/w/a", "/w/ab", "/w/.x"];
        assert_eq!(on(&folders, "/w/a").await, Some(true));
        assert_eq!(on(&folders, "/w/.x").await, Some(true));
        assert_eq!(on(&folders, "/w/b").await, Some(false));
        // A longer name that begins alike is not it.
        assert_eq!(on(&["/", "/w", "/w/ab"], "/w/a").await, Some(false));
        // Its task's folder went with it.
        assert_eq!(on(&folders, "/w/task/api").await, Some(false));
        assert_eq!(on(&["/"], "/w/task/api").await, Some(false));
    }

    #[tokio::test]
    async fn a_host_that_answers_nothing_does_not_tell_that_a_directory_is_gone() {
        assert_eq!(on(&[], "/w/a").await, None);
    }

    #[tokio::test]
    async fn a_directory_that_is_listed_but_cannot_be_read_is_not_gone() {
        let refused = async |ask| match ask {
            Ask::PathEntries { typed, .. } if typed == "/w/a" => Answer::PathEntries {
                entries: vec![PathEntry {
                    path: "/w/a/".into(),
                    directory: true,
                }],
            },
            _ => Answer::Failed {
                text: "Permission denied (os error 13)".into(),
            },
        };
        assert_eq!(there(Path::new("/w/a"), refused).await, None);
        // A hidden one is never listed, so its absence tells nothing.
        assert_eq!(on(&["/", "/w"], "/w/.x").await, None);
    }
}
