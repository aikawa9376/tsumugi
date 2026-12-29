use crate::{client::State, theme::Theme};
use eframe::egui;
use tsumugi_core::{
    console::{self, route::Footing},
    sidebar::Panel,
    state::ViewState,
};

#[cfg(test)]
pub fn mode(view: &ViewState) -> String {
    badge(view).0
}

fn badge(view: &ViewState) -> (String, &'static str) {
    if view.overlays.confirm.is_some() {
        return ("CONFIRM".into(), "pass");
    }
    if view.overlays.rename.is_some() {
        return ("RENAME".into(), "insert");
    }
    if view.tree.filtering || view.sidebar.filtering {
        return ("FIND".into(), "insert");
    }
    let (mode, class) = Footing {
        picking: view.picker.open.is_some(),
        area: view.content.focus,
        shown: view.content.active(),
        direct: view.console.direct,
        next: view.console.send_next,
        answering: console::waits(view),
        reading: view.console.reading.then_some("normal"),
        prompt: view.prompt.mode,
        repeating: view.console.repeat.is_some(),
    }
    .mode();
    if mode == "TREE" && view.sidebar.panel == Panel::Agents {
        ("AGENTS".into(), class)
    } else {
        (mode, class)
    }
}

pub fn show(ui: &mut egui::Ui, state: &State, theme: &Theme) {
    let v = &state.view;
    let (mut word, class) = badge(v);
    if word == "READ" && state.terminals.visual(v) {
        word = "VISUAL".into();
    }
    let (bg, fg) = match class {
        "insert" => ("--done-tint", "--done"),
        "pass" => ("--wait-tint", "--wait"),
        "cmd" => ("--coord-tint", "--coord"),
        _ => ("--run-tint", "--run"),
    };
    let key = ui.make_persistent_id("footer-hints");
    let hints = ui.data_mut(|data| {
        let (revision, hints) = data.get_temp_mut_or(
            key,
            (
                None,
                std::sync::Arc::<Vec<tsumugi_core::keymap::footer::FooterHint>>::default(),
            ),
        );
        if *revision != Some(state.revision) {
            *revision = Some(state.revision);
            *hints = std::sync::Arc::new(
                tsumugi_core::keymap::footer::Window {
                    content: &v.content,
                    sidebar: &v.sidebar,
                    tree: &v.tree,
                    console: &v.console,
                    prompt: &v.prompt,
                    details: &v.details,
                    hosts: &v.hosts,
                    readings: &state.readings,
                }
                .hints(&v.chrome.keymap),
            );
        }
        hints.clone()
    });
    egui::Panel::bottom("status")
        .exact_size(36.)
        .frame(
            egui::Frame::NONE
                .fill(theme.var("--side"))
                .inner_margin(egui::Margin::symmetric(16, 0)),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                egui::Frame::NONE
                    .fill(theme.var(bg))
                    .corner_radius(5)
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(word)
                                .monospace()
                                .size(12.)
                                .color(theme.var(fg)),
                        );
                    });
                if let Some(msg) = state.problem.as_ref().or(v.chrome.status.line.as_ref()) {
                    ui.add(egui::Label::new(msg).truncate());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for hint in hints.iter().rev() {
                        let width = hint.label.chars().count() * 7
                            + hint.keys.as_ref().map_or(0, |k| k.len() * 8 + 20);
                        if ui.available_width() < width as f32 + 12. {
                            break;
                        }
                        ui.colored_label(theme.var("--text-3"), &hint.label);
                        if let Some(keys) = &hint.keys {
                            crate::theme::keycap(ui, keys, theme);
                        }
                    }
                });
            });
        });
}
