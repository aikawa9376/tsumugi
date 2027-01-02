//! The page while nothing is open: how to start, and the tree's keys.
use crate::sidebar::Draw;
use crate::theme::ScrollExt;
use eframe::egui::{self, Rect, RichText, vec2};
use tsumugi_core::{actions::Action, keymap::Context, msg::Msg};

pub fn show(ui: &mut egui::Ui, draw: &mut Draw<'_>) {
    let area = ui.available_rect_before_wrap();
    egui::ScrollArea::vertical()
        .content_margin(egui::Margin::symmetric(12, 0))
        .show_scroll(ui, draw.theme, |ui| {
            let size = vec2(ui.available_width().min(460.), 520.);
            let center =
                ui.min_rect().min + vec2(ui.available_width(), area.height().max(size.y)) * 0.5;
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt("empty")
                    .max_rect(Rect::from_center_size(center, size))
                    .layout(egui::Layout::top_down(egui::Align::Center)),
                |ui| page(ui, draw, size.x),
            );
        });
}

fn page(ui: &mut egui::Ui, draw: &mut Draw<'_>, width: f32) {
    let quiet = draw.theme.quiet;
    ui.label(RichText::new("Nothing open").font(crate::theme::bold(16.)));
    ui.add_space(10.);
    let keys = &draw.state.view.chrome.keymap;
    let key = keys.keys_in(&[Context::Global, Context::Tree], &Action::SessionPick);
    let row = 132.
        + key
            .as_ref()
            .map_or(0., |key| crate::theme::keycap_width(ui, key, draw.theme));
    ui.allocate_ui_with_layout(
        vec2(row.min(width), 32.),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            if crate::forms::parts::button(
                ui,
                draw.theme,
                crate::forms::parts::Weight::Primary,
                "Start a session",
                true,
            ) {
                draw.out.push(Msg::PickerOpen);
            }
            if let Some(key) = key {
                crate::theme::keycap(ui, &key, draw.theme);
            }
        },
    );
    ui.colored_label(quiet, "Pick the directory it works in: a workspace, a Claude Code project, a ghq repository, or any folder.");
    ui.add_space(24.);
    ui.label("Starts in");
    ui.colored_label(quiet, "A scratch session");
    crate::conversation::draft::setup(ui, draw, None, width.min(400.));
    ui.add_space(24.);
    ui.label("In the tree");
    let rows = [
        (
            keys.keys_for(Context::Global, &Action::WindowLeft),
            "Go to the tree",
        ),
        (
            keys.keys_for_all(Context::Tree, &[Action::CursorDown, Action::CursorUp]),
            "Move through the list",
        ),
        (
            keys.keys_for(Context::Tree, &Action::CursorGo),
            "Open the selected row",
        ),
        (
            keys.keys_for_all(
                Context::Tree,
                &[Action::CursorSplit, Action::CursorVsplit, Action::CursorTab],
            ),
            "Open it in a split below, beside, or a new tab",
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
