//! About tsumugi itself: which build this is, where its files are kept, and
//! where its source and its issues are.
use super::widgets::{Cx, open_path};
use crate::forms::parts::{self, Weight, button, failed, note, section};
use eframe::egui::{self, RichText, Ui};
use std::{path::Path, sync::mpsc};
use tsumugi_model::paths::{home, keys_path, tilde};
use tsumugi_window_shared::client_keys;

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

pub struct About {
    answers: (mpsc::Sender<String>, mpsc::Receiver<String>),
    /// The Neovim the prompt and the console's reader run, which a report of
    /// a problem with them needs as much as tsumugi's own version.
    neovim: Option<String>,
    asked: bool,
    failed: Option<String>,
}

impl Default for About {
    fn default() -> Self {
        Self {
            answers: mpsc::channel(),
            neovim: None,
            asked: false,
            failed: None,
        }
    }
}

/// Opens `path`, made from `starter` first when it does not exist yet, so
/// there is something to show.
pub fn open_file(path: &Path, starter: &str) -> Result<(), String> {
    if !path.exists() {
        let failed = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(failed)?;
        }
        std::fs::write(path, starter).map_err(failed)?;
    }
    open_path(path)
}

impl About {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_, '_>) {
        let theme = cx.theme();
        if !std::mem::replace(&mut self.asked, true) {
            cx.spawn(ui, &self.answers.0, async {
                match tsumugi_nvim::version().await {
                    Some(version) => format!("Neovim {version}"),
                    None => "Neovim cannot be run".into(),
                }
            });
        }
        if let Ok(version) = self.answers.1.try_recv() {
            self.neovim = Some(version);
        }
        ui.label(RichText::new("Tsumugi").font(crate::theme::bold(24.)));
        note(ui, theme, concat!("Version ", env!("CARGO_PKG_VERSION")));
        note(ui, theme, self.neovim.as_deref().unwrap_or("Neovim …"));
        note(
            ui,
            theme,
            "An Agent Workspace for people who live in Vim: drive any coding agent in its own terminal interface, by hand and the way you edit.",
        );
        section(ui, theme, "Files");
        let work = cx.draw.state.view.hosts.work(cx.env);
        let settings = work.and_then(|work| work.config.settings.as_ref());
        let files = [
            ("Settings", settings.map(|f| f.path.clone()), ""),
            ("Key bindings", Some(keys_path()), client_keys::STARTER),
        ];
        for (name, path, starter) in files {
            let Some(path) = path else {
                continue;
            };
            let (mut open, mut reveal) = (false, false);
            ui.push_id(name, |ui| {
                parts::row(ui, theme, name, &tilde(&path, &home()), |ui| {
                    reveal = button(ui, theme, Weight::Plain, "Show in file manager", true);
                    open = button(ui, theme, Weight::Plain, "Open", true);
                });
            });
            if open {
                self.failed = open_file(&path, starter).err();
            }
            if reveal && let Some(dir) = path.parent() {
                self.failed = open_path(dir).err();
            }
        }
        if let Some(why) = &self.failed {
            failed(ui, theme, why);
        }
        ui.add_space(12.);
        let links = [
            ("Source code", "Tsumugi on GitHub", ""),
            (
                "Issues and ideas",
                "Report a problem or suggest something for Tsumugi",
                "/issues",
            ),
            (
                "Credits and open source licenses",
                "",
                "/blob/main/ACKNOWLEDGEMENTS.md",
            ),
        ];
        for (label, says, path) in links {
            if ui.link(label).clicked() {
                let url = format!("{REPOSITORY}{path}");
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
            if !says.is_empty() {
                note(ui, theme, says);
            }
        }
        note(
            ui,
            theme,
            "Tsumugi contributors · MIT License · An independent hobby project",
        );
    }
}
