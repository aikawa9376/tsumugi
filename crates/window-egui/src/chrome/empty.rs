//! The page while nothing is open: how to start, and the tree's keys.
use crate::sidebar::Draw;
use eframe::egui::{self, Rect, RichText, vec2};
use tsumugi_core::{actions::Action, keymap::Context, msg::Msg};

pub fn show(ui: &mut egui::Ui, draw: &mut Draw<'_>) {
    let area = ui.available_rect_before_wrap();
    let size = vec2(area.width().min(460.), 230.);
    let mut page = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("empty")
            .max_rect(Rect::from_center_size(area.center(), size))
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    let ui = &mut page;
    let quiet = draw.theme.quiet;
    ui.label(RichText::new("Nothing open").font(crate::theme::bold(16.)));
    ui.add_space(10.);
    if crate::forms::parts::button(
        ui,
        draw.theme,
        crate::forms::parts::Weight::Primary,
        "Start a session",
        true,
    ) {
        draw.out.push(Msg::PickerOpen);
    }
    ui.colored_label(quiet, "Pick the directory it works in");
    ui.add_space(14.);
    let keys = &draw.state.view.chrome.keymap;
    let rows = [
        (
            keys.keys_for(Context::Global, &Action::WindowLeft),
            "Go to the tree",
        ),
        (
            keys.keys_for_all(Context::Tree, &[Action::CursorDown, Action::CursorUp]),
            "Move through the tree",
        ),
        (
            keys.keys_for(Context::Tree, &Action::CursorGo),
            "Open the selected row",
        ),
        (
            keys.keys_for(Context::Tree, &Action::SessionNew),
            "Start a session on a workspace row",
        ),
        (
            keys.keys_for(Context::Tree, &Action::ShellOpen),
            "Open a shell on a workspace row",
        ),
    ];
    ui.allocate_ui(vec2(340., 0.), |ui| {
        egui::Grid::new("empty-keys")
            .spacing([12., 6.])
            .show(ui, |ui| {
                for (keys, does) in rows {
                    let Some(keys) = keys else { continue };
                    crate::theme::keycap(ui, &keys, draw.theme);
                    ui.label(RichText::new(does).size(12.).color(quiet));
                    ui.end_row();
                }
            });
    });
}
