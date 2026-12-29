//! Where an embedded Neovim keeps its configuration, and the ways to it.
use super::widgets::{Cx, open_path};
use crate::forms::parts::{self, Weight, button, failed, section};
use eframe::egui::{self, Ui};
use tsumugi_core::msg::Msg;
use tsumugi_model::paths::{config_dir, home, tilde};
use tsumugi_window_shared::neovim::folder;

/// The rows of the Neovim `name`, `prompt` or `console`.
pub fn show(ui: &mut Ui, cx: &mut Cx<'_, '_>, name: &str) {
    let theme = cx.theme();
    let dir = folder(&config_dir().join("settings.toml"), name);
    let (mut copy, mut open, mut edit) = (false, false, false);
    // What went wrong last, under the Neovim it was asked of.
    let id = egui::Id::unique(("neovim folder", name));
    section(ui, theme, "Neovim");
    ui.push_id(name, |ui| {
        let shown = tilde(&dir, &home());
        parts::row(ui, theme, "Configuration on this computer", &shown, |ui| {
            edit = button(ui, theme, Weight::Plain, "Edit init.lua", true);
            open = button(ui, theme, Weight::Plain, "Show folder", true);
            copy = button(ui, theme, Weight::Plain, "Copy path", true);
        });
    });
    if copy {
        ui.ctx().copy_text(dir.to_string_lossy().into_owned());
    }
    if open || edit {
        // Neovim starts in the folder, which has to be there.
        let made = std::fs::create_dir_all(&dir).map_err(|e| e.to_string());
        let done = made.and_then(|()| if open { open_path(&dir) } else { Ok(()) });
        match done {
            Ok(()) => {
                ui.data_mut(|data| data.remove::<String>(id));
                if edit {
                    let file = dir.join("init.lua");
                    cx.draw.out.push(Msg::EditFile(cx.env.clone(), file));
                    let main = egui::ViewportId::ROOT;
                    let ctx = ui.ctx();
                    ctx.send_viewport_cmd_to(main, egui::ViewportCommand::Focus);
                }
            }
            Err(why) => {
                ui.data_mut(|data| data.insert_temp(id, why));
            }
        }
    }
    if let Some(why) = ui.data(|data| data.get_temp::<String>(id)) {
        failed(ui, theme, &why);
    }
}
