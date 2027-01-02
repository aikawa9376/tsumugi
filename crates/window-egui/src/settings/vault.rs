//! The default Obsidian vault of the work machine.
use super::{values, widgets::Cx};
use crate::forms::parts::{self, Weight, button, note, section};
use eframe::egui::{self, RichText, Ui};
use std::{path::Path, sync::mpsc};
use tsumugi_protocol::{Answer, Ask, HostPath, ObsidianVault, ObsidianVaultEdit};
use tsumugi_window_shared::{
    bot_sheet::vault_status,
    link::refusal,
    obsidian::{FolderStyle, read, supported},
};

enum Told {
    Read(Answer),
    Changed(Answer),
    /// The folders of the directory asked about.
    Listed(String, Answer),
}

pub struct Vault {
    answers: (mpsc::Sender<Told>, mpsc::Receiver<Told>),
    /// The frame it was last drawn in: the setting is read again when the
    /// page is opened again.
    drawn: Option<u64>,
    configured: Option<Result<ObsidianVault, String>>,
    error: Option<String>,
    typed: String,
    /// The names of the folders in `typed`, once browsed.
    folders: Option<Vec<String>>,
    busy: bool,
}

impl Default for Vault {
    fn default() -> Self {
        Self {
            answers: mpsc::channel(),
            drawn: None,
            configured: None,
            error: None,
            typed: String::new(),
            folders: None,
            busy: false,
        }
    }
}

impl Vault {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_, '_>) {
        let hosts = &cx.draw.state.view.hosts;
        let host = hosts.get(cx.env);
        if !values::writable(cx.draw.state, cx.env) || !supported(host.map(|host| &host.link)) {
            return;
        }
        let home = host
            .and_then(|host| host.work.as_ref())
            .and_then(|work| work.config.configured.as_ref())
            .map(|config| config.home.clone());
        let Some(home) = home else {
            return;
        };
        let frame = ui.ctx().cumulative_frame_nr();
        if self.drawn.replace(frame).is_none_or(|at| at + 1 < frame) {
            self.send(cx, Ask::ReadObsidianVault);
        }
        self.receive();
        self.draw(ui, cx, &home);
    }

    fn send(&mut self, cx: &Cx<'_, '_>, ask: Ask) {
        let change = matches!(ask, Ask::SetObsidianVault { .. });
        (self.busy, self.error) = (true, None);
        cx.ask(&self.answers.0, ask, move |answer| {
            if change {
                Told::Changed(answer)
            } else {
                Told::Read(answer)
            }
        });
    }

    fn browse(&mut self, cx: &Cx<'_, '_>, directory: String) {
        // The work host interprets the directory using its own path syntax.
        let entries = Ask::PathEntries {
            root: Some(HostPath::local(directory.clone())),
            typed: String::new(),
        };
        (self.busy, self.error, self.folders) = (true, None, None);
        cx.ask(&self.answers.0, entries, |answer| {
            Told::Listed(directory, answer)
        });
    }

    fn receive(&mut self) {
        while let Ok(told) = self.answers.1.try_recv() {
            self.busy = false;
            match told {
                Told::Read(answer) => self.configured = Some(read(answer)),
                Told::Changed(answer) => match read(answer) {
                    Ok(kept) => {
                        self.typed.clear();
                        self.folders = None;
                        self.configured = Some(Ok(kept));
                    }
                    Err(text) => self.error = Some(text),
                },
                Told::Listed(directory, Answer::PathEntries { entries }) => {
                    self.typed = directory;
                    let folders = entries.into_iter().filter(|entry| entry.directory);
                    let names = folders.map(|entry| entry.path.trim_end_matches('/').to_owned());
                    self.folders = Some(names.collect());
                }
                Told::Listed(_, other) => self.error = Some(refusal(other)),
            }
        }
    }

    fn draw(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>, home: &Path) {
        let theme = cx.theme();
        let (path, status, can_clear) = match &self.configured {
            Some(Ok(vault)) => (
                vault.path.as_ref().map(|path| path.display().to_string()),
                vault_status(vault.status),
                vault.path.is_some(),
            ),
            Some(Err(_)) => (None, "Could not read the setting", true),
            None => (None, "Checking availability…", false),
        };
        let browse_from = if self.typed.is_empty() {
            path.clone().unwrap_or_else(|| {
                if home.as_os_str().is_empty() {
                    "/".into()
                } else {
                    home.display().to_string()
                }
            })
        } else {
            self.typed.clone()
        };
        let home = home.to_str().filter(|home| !home.is_empty());
        let style = FolderStyle::from_host_home(home.unwrap_or(&browse_from));
        let busy = self.busy;
        section(ui, theme, "Obsidian Vault");
        let (mut refresh, mut clear) = (false, false);
        parts::row(ui, theme, "Default vault", status, |ui| {
            clear = button(ui, theme, Weight::Plain, "Clear", !busy && can_clear);
            refresh = button(ui, theme, Weight::Plain, "Refresh", !busy);
        });
        if let Some(path) = &path {
            parts::card_item_compact(ui, theme, |ui| {
                ui.label(RichText::new(path).monospace().size(12.));
            });
        }
        parts::row(
            ui,
            theme,
            "Choose folder",
            "An existing folder on this work machine.",
            |ui| {
                let field = egui::TextEdit::singleline(&mut self.typed)
                    .id_salt("vault folder")
                    .hint_text("Absolute folder path")
                    .desired_width(320.)
                    .margin(egui::Margin::ZERO)
                    .frame(parts::boxed(theme));
                let response = ui.add_enabled(!busy, field);
                response.widget_info(|| {
                    let name = "Vault folder on the work machine";
                    egui::WidgetInfo::labeled(egui::Role::TextInput, true, name)
                });
                if response.changed() {
                    self.folders = None;
                }
            },
        );
        let parent = style.parent(&self.typed).map(str::to_owned);
        let parent = parent.filter(|_| self.folders.is_some());
        let (mut up, mut browse, mut set) = (false, false, false);
        parts::row(ui, theme, "Folder actions", "", |ui| {
            let ready = !busy && !self.typed.is_empty();
            set = button(ui, theme, Weight::Primary, "Set default", ready);
            let ready = !busy && style.root_len(&browse_from).is_some();
            browse = button(ui, theme, Weight::Plain, "Browse", ready);
            if parent.is_some() {
                up = button(ui, theme, Weight::Plain, "Up", !busy);
            }
        });
        let mut chosen = None;
        if let Some(folders) = &self.folders {
            parts::row(ui, theme, "Subfolders", "", |ui| {
                if folders.is_empty() {
                    note(ui, theme, "No subfolders found");
                    return;
                }
                let options = folders.iter().map(|folder| {
                    let path = style.child(&self.typed, folder);
                    (Some(path), folder.clone())
                });
                let name = "Vault subfolders on the work machine";
                parts::select(ui, theme, &mut false, name, &mut chosen, options);
            });
        }
        if let Some(Err(text)) = &self.configured {
            parts::card_failed(ui, theme, text);
        }
        if let Some(text) = &self.error {
            parts::card_failed(ui, theme, text);
        }
        if refresh {
            self.send(cx, Ask::ReadObsidianVault);
        }
        if clear {
            let edit = ObsidianVaultEdit::Clear;
            self.send(cx, Ask::SetObsidianVault { edit });
        }
        if set {
            let path = self.typed.clone().into();
            let edit = ObsidianVaultEdit::Select { path };
            self.send(cx, Ask::SetObsidianVault { edit });
        }
        if up && let Some(parent) = parent {
            self.browse(cx, parent);
        }
        if browse {
            self.browse(cx, browse_from);
        }
        if let Some(folder) = chosen {
            self.typed = folder.clone();
            self.browse(cx, folder);
        }
    }
}
