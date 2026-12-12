use std::path::PathBuf;

use dioxus::prelude::*;
use tsumugi_core::host::Link as HostLink;
use tsumugi_protocol::{
    Answer, Ask, HostPath, OBSIDIAN_VAULT, ObsidianVault, ObsidianVaultEdit, ObsidianVaultStatus,
};

use crate::components::{Button, SettingGroup, SettingRow, SettingsError};
use crate::link::{Link, refusal};

pub(crate) fn supported(link: Option<&HostLink>) -> bool {
    matches!(link, Some(HostLink::Ready { version }) if *version >= OBSIDIAN_VAULT)
}

pub(crate) fn read(answer: Answer) -> Result<ObsidianVault, String> {
    match answer {
        Answer::ObsidianVault { vault } => Ok(vault),
        other => Err(refusal(other)),
    }
}

pub(crate) fn status_text(status: ObsidianVaultStatus) -> &'static str {
    use ObsidianVaultStatus::*;
    match status {
        Unset => "No folder selected",
        Ready => "Available for reading and saving",
        Missing => "Folder missing or link dangling",
        Unmounted => "Backing mount unavailable",
        PermissionDenied => "Permission denied for reading",
        ReadOnly => "Available for reading. The filesystem is read-only",
        WriteDenied => "Available for reading. Permission denied for saving",
        Unavailable => "Could not verify availability",
        Unsupported => "Mount verification is unsupported on this work host",
    }
}

#[derive(Clone, Copy)]
enum FolderStyle {
    Unix,
    Windows,
}

impl FolderStyle {
    fn from_host_home(home: &str) -> Self {
        if home.as_bytes().get(1) == Some(&b':') || home.starts_with(r"\\") {
            Self::Windows
        } else {
            Self::Unix
        }
    }

    fn separator(self, c: char) -> bool {
        c == '/' || matches!(self, Self::Windows) && c == '\\'
    }

    fn root_len(self, path: &str) -> Option<usize> {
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

    fn parent(self, path: &str) -> Option<&str> {
        let root = self.root_len(path)?;
        let rest = path[root..].trim_end_matches(|c| self.separator(c));
        if rest.is_empty() {
            return None;
        }
        let end = rest.rfind(|c| self.separator(c)).unwrap_or(0);
        Some(&path[..root + end])
    }

    fn child(self, directory: &str, name: &str) -> String {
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

#[component]
pub(super) fn VaultEditor(home: PathBuf) -> Element {
    let link = use_context::<Link>();
    let mut configured = use_signal(|| None::<Result<ObsidianVault, String>>);
    let mut error = use_signal(|| None::<String>);
    let mut typed = use_signal(String::new);
    let mut folders = use_signal(|| None::<Vec<(String, String)>>);
    let mut busy = use_signal(|| true);
    let apply = use_callback({
        let link = link.clone();
        move |ask: Ask| {
            let change = matches!(ask, Ask::SetObsidianVault { .. });
            let answer = link.ask(ask);
            busy.set(true);
            error.set(None);
            spawn(async move {
                let next = read(answer.await);
                if change {
                    match next {
                        Ok(kept) => {
                            typed.set(String::new());
                            folders.set(None);
                            configured.set(Some(Ok(kept)));
                        }
                        Err(text) => error.set(Some(text)),
                    }
                } else {
                    configured.set(Some(next));
                }
                busy.set(false);
            });
        }
    });
    use_effect(move || apply.call(Ask::ReadObsidianVault));
    let browse = use_callback(move |(directory, style): (String, FolderStyle)| {
        // The work host interprets the directory using its own path syntax.
        let answer = link.ask(Ask::PathEntries {
            root: Some(HostPath::local(directory.clone())),
            typed: String::new(),
        });
        busy.set(true);
        error.set(None);
        folders.set(None);
        spawn(async move {
            match answer.await {
                Answer::PathEntries { entries } => {
                    typed.set(directory.clone());
                    folders.set(Some(
                        entries
                            .into_iter()
                            .filter(|entry| entry.directory)
                            .map(|entry| {
                                let name = entry.path.trim_end_matches('/').to_owned();
                                let path = style.child(&directory, &name);
                                (name, path)
                            })
                            .collect(),
                    ));
                }
                other => error.set(Some(refusal(other))),
            }
            busy.set(false);
        });
    });
    let shown = configured.read();
    let (label, status, can_clear) = match shown.as_ref() {
        Some(Ok(vault)) => (
            vault.path.as_ref().map(|path| path.display().to_string()),
            status_text(vault.status),
            vault.path.is_some(),
        ),
        Some(Err(_)) => (None, "Could not read the setting", true),
        None => (None, "Checking availability…", false),
    };
    let browse_from = if typed().is_empty() {
        label.clone().unwrap_or_else(|| {
            if home.as_os_str().is_empty() {
                "/".into()
            } else {
                home.display().to_string()
            }
        })
    } else {
        typed()
    };
    let selected = typed();
    let style = FolderStyle::from_host_home(
        home.to_str()
            .filter(|home| !home.is_empty())
            .unwrap_or(&browse_from),
    );
    let parent = style.parent(&selected).map(str::to_owned);
    let available = folders.read();
    rsx! {
        SettingGroup { title: "Obsidian Vault",
            SettingRow { label: "Default vault", hint: status,
                Button { disabled: busy(), onclick: move |_| apply.call(Ask::ReadObsidianVault), "Refresh" }
                Button {
                    disabled: busy() || !can_clear,
                    onclick: move |_| apply.call(Ask::SetObsidianVault { edit: ObsidianVaultEdit::Clear }),
                    "Clear"
                }
            }
            if let Some(path) = label {
                div { class: "settings-row",
                    code { style: "overflow-wrap: anywhere; user-select: text;", "{path}" }
                }
            }
            SettingRow { label: "Choose folder", hint: "An existing folder on this work machine.",
                input {
                    class: "settings-command",
                    r#type: "text",
                    aria_label: "Vault folder on the work machine",
                    placeholder: "Absolute folder path",
                    disabled: busy(),
                    value: "{selected}",
                    oninput: move |e| {
                        typed.set(e.value());
                        folders.set(None);
                    },
                }
            }
            SettingRow { label: "Folder actions", hint: "",
                if let (Some(_), Some(parent)) = (available.as_ref(), parent) {
                    Button {
                        disabled: busy(),
                        onclick: move |_| browse.call((parent.clone(), style)),
                        "Up"
                    }
                }
                Button {
                    disabled: busy() || style.root_len(&browse_from).is_none(),
                    onclick: move |_| browse.call((browse_from.clone(), style)),
                    "Browse"
                }
                Button {
                    disabled: busy() || selected.is_empty(),
                    onclick: move |_| apply.call(Ask::SetObsidianVault {
                        edit: ObsidianVaultEdit::Select { path: selected.clone().into() }
                    }),
                    "Set default"
                }
            }
            if let Some(choices) = available.as_ref() {
                SettingRow { label: "Subfolders", hint: "",
                    if choices.is_empty() {
                        span { role: "status", "No subfolders found" }
                    } else {
                        select {
                            aria_label: "Vault subfolders on the work machine",
                            value: "",
                            onchange: move |e| {
                                let chosen = e.value();
                                typed.set(chosen.clone());
                                browse.call((chosen, style));
                            },
                            option { value: "", disabled: true, selected: true, "Choose a subfolder" }
                            for (name, folder) in choices {
                                option {
                                    key: "{folder}",
                                    value: "{folder}",
                                    "{name}"
                                }
                            }
                        }
                    }
                }
            }
            if let Some(Err(text)) = shown.as_ref() {
                div { class: "settings-row", SettingsError { "{text}" } }
            }
            if let Some(text) = error() {
                div { class: "settings-row", SettingsError { "{text}" } }
            }
        }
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
    fn obsidian_vault_desktop_distinguishes_unavailability_from_read_only_access() {
        use ObsidianVaultStatus::*;
        assert_ne!(status_text(Missing), status_text(Unmounted));
        assert_ne!(status_text(PermissionDenied), status_text(WriteDenied));
        assert_ne!(status_text(Ready), status_text(ReadOnly));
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
