use std::path::PathBuf;

use dioxus::prelude::*;
use tsumugi_protocol::{
    Answer, Ask, HostPath, ObsidianVault, ObsidianVaultEdit, ObsidianVaultStatus,
};

use crate::components::{Button, SettingGroup, SettingRow, SettingsError};
use crate::link::{Link, refusal};
use tsumugi_window_shared::obsidian::FolderStyle;
pub(crate) use tsumugi_window_shared::obsidian::{read, supported};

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

    #[test]
    fn obsidian_vault_desktop_distinguishes_unavailability_from_read_only_access() {
        use ObsidianVaultStatus::*;
        assert_ne!(status_text(Missing), status_text(Unmounted));
        assert_ne!(status_text(PermissionDenied), status_text(WriteDenied));
        assert_ne!(status_text(Ready), status_text(ReadOnly));
    }
}
