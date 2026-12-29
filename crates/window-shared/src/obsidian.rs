//! The default Obsidian vault of a work machine, apart from drawing it.
use tsumugi_core::host::Link as HostLink;
use tsumugi_protocol::{Answer, OBSIDIAN_VAULT, ObsidianVault};

use crate::link::refusal;

pub fn supported(link: Option<&HostLink>) -> bool {
    matches!(link, Some(HostLink::Ready { version }) if *version >= OBSIDIAN_VAULT)
}

pub fn read(answer: Answer) -> Result<ObsidianVault, String> {
    match answer {
        Answer::ObsidianVault { vault } => Ok(vault),
        other => Err(refusal(other)),
    }
}

/// How the work host writes the paths of its folders.
#[derive(Clone, Copy)]
pub enum FolderStyle {
    Unix,
    Windows,
}

impl FolderStyle {
    pub fn from_host_home(home: &str) -> Self {
        if home.as_bytes().get(1) == Some(&b':') || home.starts_with(r"\\") {
            Self::Windows
        } else {
            Self::Unix
        }
    }

    pub fn separator(self, c: char) -> bool {
        c == '/' || matches!(self, Self::Windows) && c == '\\'
    }

    pub fn root_len(self, path: &str) -> Option<usize> {
        if matches!(self, Self::Unix) {
            return path.starts_with('/').then_some(1);
        }
        let verbatim = path.strip_prefix(r"\\?\");
        let tail = verbatim.unwrap_or(path);
        let prefix = path.len() - tail.len();
        if matches!(tail.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic())
        {
            return Some(prefix + 3);
        }
        if verbatim.is_some() && tail.starts_with("Volume{") {
            return tail.find('\\').map(|end| prefix + end + 1);
        }
        let share_path = if verbatim.is_some() {
            let (kind, share) = tail.split_once('\\')?;
            kind.eq_ignore_ascii_case("UNC").then_some(share)?
        } else {
            path.strip_prefix(r"\\")
                .or_else(|| path.strip_prefix("//"))?
        };
        let (server, rest) = share_path.split_once(|c| self.separator(c))?;
        if server.is_empty() || rest.is_empty() || rest.starts_with(|c| self.separator(c)) {
            return None;
        }
        let share_len = rest
            .find(|c| self.separator(c))
            .map_or(rest.len(), |end| end + 1);
        Some(path.len() - rest.len() + share_len)
    }

    pub fn parent(self, path: &str) -> Option<&str> {
        let root = self.root_len(path)?;
        let rest = path[root..].trim_end_matches(|c| self.separator(c));
        if rest.is_empty() {
            return None;
        }
        let end = rest.rfind(|c| self.separator(c)).unwrap_or(0);
        Some(&path[..root + end])
    }

    pub fn child(self, directory: &str, name: &str) -> String {
        let separator = if directory.ends_with(|c| self.separator(c)) {
            ""
        } else if matches!(self, Self::Windows) {
            "\\"
        } else {
            "/"
        };
        format!("{directory}{separator}{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_protocol::BOT_EDIT_CHECKED;

    #[test]
    fn obsidian_vault_settings_require_support_from_the_selected_host() {
        assert!(!supported(None));
        assert!(!supported(Some(&HostLink::Opening)));
        assert!(!supported(Some(&HostLink::Ready {
            version: BOT_EDIT_CHECKED
        })));
        assert!(supported(Some(&HostLink::Ready {
            version: OBSIDIAN_VAULT
        })));
    }

    #[test]
    fn obsidian_vault_windows_navigation_keeps_drive_and_share_roots() {
        let style = FolderStyle::from_host_home(r"C:\Users\work");
        assert_eq!(style.root_len(r"C:\"), Some(3));
        assert_eq!(style.root_len(r"C:Vault"), None);
        assert_eq!(style.root_len(r"\Vault"), None);
        for (path, parent) in [
            (r"C:\", None),
            (r"C:\Vault", Some(r"C:\")),
            (r"C:\Vault\notes\", Some(r"C:\Vault")),
            ("D:/Vault", Some("D:/")),
            (r"\\server\share", None),
            (r"\\server\share\", None),
            (r"\\server\share\Vault", Some(r"\\server\share\")),
            (r"\\?\C:\Vault", Some(r"\\?\C:\")),
            (
                r"\\?\UNC\server\share\Vault",
                Some(r"\\?\UNC\server\share\"),
            ),
        ] {
            assert_eq!(style.parent(path), parent, "{path}");
        }
        assert_eq!(style.child(r"C:\", "Vault"), r"C:\Vault");
        assert_eq!(style.child("D:/", "Vault"), "D:/Vault");
        assert_eq!(
            style.child(r"\\server\share", "Vault"),
            r"\\server\share\Vault"
        );
    }

    #[test]
    fn obsidian_vault_unix_navigation_preserves_backslashes_in_folder_names() {
        let style = FolderStyle::from_host_home("/home/work");
        assert_eq!(style.parent("/"), None);
        assert_eq!(style.parent("/vault"), Some("/"));
        assert_eq!(
            style.parent(r"/vault\archive/notes/"),
            Some(r"/vault\archive")
        );
        assert_eq!(
            style.child(r"/vault\archive", "notes"),
            r"/vault\archive/notes"
        );
    }
}
