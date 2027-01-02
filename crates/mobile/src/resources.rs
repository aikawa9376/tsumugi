//! The paths and addresses a project keeps, as the phone lists and reads them.

use std::path::Path;
use tsumugi_model::{Reach, Resource};

/// The most of a file the phone shows: a page lays all of it out at once.
pub(crate) const MOST_TEXT: usize = 128 * 1024;

/// What a resource is to the phone, which decides its icon and how it opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ResourceKind {
    /// A page of the web.
    Web,
    /// Any other address, which another app may know.
    Address,
    Memo,
    Picture,
    /// Any other file, or a folder.
    File,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProjectResource {
    pub id: String,
    pub title: String,
    pub target: String,
    pub note: Option<String>,
    pub kind: ResourceKind,
}

impl From<&Resource> for ProjectResource {
    fn from(resource: &Resource) -> Self {
        Self {
            id: resource.id.clone(),
            title: resource.title(),
            target: resource.target.clone(),
            note: resource.note.clone().filter(|n| !n.trim().is_empty()),
            kind: kind(resource),
        }
    }
}

fn kind(resource: &Resource) -> ResourceKind {
    let target = resource.target.to_ascii_lowercase();
    match resource.reach() {
        Reach::Address if target.starts_with("http://") || target.starts_with("https://") => {
            ResourceKind::Web
        }
        Reach::Address => ResourceKind::Address,
        Reach::Path if resource.is_memo() => ResourceKind::Memo,
        // What both the host and the phone can draw.
        Reach::Path
            if ["png", "jpg", "jpeg", "gif", "webp"].contains(&extension(&target).as_str()) =>
        {
            ResourceKind::Picture
        }
        Reach::Path => ResourceKind::File,
    }
}

fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// What reading a resource came to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ResourceOutcome {
    Failed {
        why: String,
    },
    Read {
        text: String,
        /// Whether the text is Markdown; else `language` colours it.
        markdown: bool,
        language: String,
        /// Whether the file goes on after the text.
        cut: bool,
    },
}

/// What the first `bytes` of the file at `path`, `total` long, show.
pub(crate) fn shown(path: &str, mut bytes: Vec<u8>, total: u64) -> ResourceOutcome {
    if bytes.contains(&0) {
        return ResourceOutcome::Failed {
            why: "This file is not text. Open it on the PC.".into(),
        };
    }
    bytes.truncate(MOST_TEXT);
    let cut = (bytes.len() as u64) < total;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if cut {
        // The cut may have gone through a character.
        text.truncate(text.trim_end_matches('\u{FFFD}').len());
    }
    let language = extension(path);
    ResourceOutcome::Read {
        text,
        markdown: ["md", "markdown"].contains(&language.as_str()),
        language,
        cut,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resource(target: &str) -> Resource {
        Resource {
            id: "r".into(),
            project: "/p".into(),
            target: target.into(),
            label: None,
            note: Some(" ".into()),
        }
    }

    #[test]
    fn a_resource_is_told_by_its_target() {
        for (target, kind) in [
            ("https://example.com/a.png", ResourceKind::Web),
            ("HTTP://example.com", ResourceKind::Web),
            ("obsidian://open?vault=a", ResourceKind::Address),
            ("/data/memos/1.memo.md", ResourceKind::Memo),
            ("/shots/A.PNG", ResourceKind::Picture),
            ("/docs/guide.md", ResourceKind::File),
            ("/docs", ResourceKind::File),
        ] {
            let shown = ProjectResource::from(&resource(target));
            assert_eq!(shown.kind, kind, "{target}");
            assert_eq!(shown.note, None);
        }
    }

    #[test]
    fn a_long_file_is_cut_between_characters_and_says_so() {
        let text = "あ".repeat(MOST_TEXT);
        let total = text.len() as u64;
        let ResourceOutcome::Read {
            text,
            markdown,
            language,
            cut,
        } = shown("/a/Notes.MD", text.into_bytes(), total)
        else {
            panic!()
        };
        assert!(markdown && cut);
        assert_eq!(language, "md");
        assert_eq!(text.chars().count(), MOST_TEXT / 3);
        assert!(text.chars().all(|c| c == 'あ'));
    }

    #[test]
    fn a_short_file_is_whole_and_a_binary_one_is_refused() {
        assert_eq!(
            shown("/a/x.rs", b"fn x() {}".to_vec(), 9),
            ResourceOutcome::Read {
                text: "fn x() {}".into(),
                markdown: false,
                language: "rs".into(),
                cut: false
            }
        );
        assert!(matches!(
            shown("/a/x.pdf", b"%PDF\0".to_vec(), 5),
            ResourceOutcome::Failed { .. }
        ));
    }
}
