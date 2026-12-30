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
                let font = egui::FontId::monospace(11.);
                let ink = theme.var(fg);
                let text = ui.painter().layout_no_wrap(word.clone(), font, ink);
                let size = egui::vec2(text.size().x + 16., 24.);
                let (chip, r) = ui.allocate_exact_size(size, egui::Sense::hover());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &word));
                ui.painter().rect_filled(chip, 6., theme.var(bg));
                let at = chip.center() - text.size() / 2.;
                ui.painter().galley(at, text, ink);
                ui.add_space(8.);
                if let Some(msg) = state.problem.as_ref().or(v.chrome.status.line.as_ref()) {
                    let line = egui::RichText::new(msg).size(12.);
                    ui.add(egui::Label::new(line.color(theme.var("--text-2"))).truncate());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    for (at, hint) in hints.iter().rev().enumerate() {
                        let width = hint.label.chars().count() * 7
                            + hint.keys.as_ref().map_or(0, |k| k.len() * 7 + 20);
                        if ui.available_width() < width as f32 + 12. {
                            break;
                        }
                        if at > 0 {
                            ui.add_space(10.);
                        }
                        let does = egui::RichText::new(&hint.label).size(12.);
                        ui.label(does.color(theme.var("--text-3")));
                        if let Some(keys) = &hint.keys {
                            crate::theme::keycap(ui, keys, theme);
                        }
                    }
                });
            });
        });
}
