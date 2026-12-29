use crate::{client::State, theme::Theme};
use eframe::egui;
use tsumugi_core::{
    console::{self, route::Footing},
    sidebar::Panel,
    state::ViewState,
};

pub fn mode(view: &ViewState) -> String {
    if view.overlays.confirm.is_some() {
        return "CONFIRM".into();
    }
    if view.overlays.rename.is_some() {
        return "RENAME".into();
    }
    if view.tree.filtering || view.sidebar.filtering {
        return "FIND".into();
    }
    let (mode, _) = Footing {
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
        "AGENTS".into()
    } else {
        mode
    }
}

pub fn show(ui: &mut egui::Ui, state: &State, theme: &Theme) {
    let view = &state.view;
    egui::Panel::bottom("status")
        .exact_size(28.)
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.colored_label(
                    theme.accent,
                    if state.terminals.visual(view) && mode(view) == "READ" {
                        "VISUAL".into()
                    } else {
                        mode(view)
                    },
                );
                ui.colored_label(theme.quiet, format!("{:?}", view.content.focus));
                if let Some(message) = state.problem.as_ref().or(view.chrome.status.line.as_ref()) {
                    ui.add(egui::Label::new(message).truncate());
                }
            });
        });
}
