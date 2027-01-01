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
    let fg = match class {
        "insert" => "--done",
        "pass" => "--wait",
        "cmd" => "--coord",
        _ => "--run",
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
        let busy = v.content.focus == tsumugi_core::content::Area::Prompt
            && state.editors.prompt_busy(v.content.active());
        let current = (state.revision, busy, v.console.foreground.clone());
        if revision.as_ref() != Some(&current) {
            *revision = Some(current);
            *hints = std::sync::Arc::new(
                tsumugi_core::keymap::footer::Window {
                    floating: v
                        .floating
                        .focused
                        .then(|| tsumugi_core::floating::shown(v))
                        .flatten()
                        .as_ref(),
                    prompt_busy: busy,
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
    let status = egui::Panel::bottom("status")
        .show_separator_line(false)
        .exact_size(crate::tokens::height::STATUS_BAR)
        .frame(
            egui::Frame::NONE
                .fill(theme.var("--panel"))
                .inner_margin(egui::Margin::symmetric(16, 0)),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let font = egui::FontId::new(11., egui::FontFamily::Name("Bold Code".into()));
                let n = state.terminals.broadcast_targets(v).len();
                if n > 0 {
                    let warning = egui::RichText::new(format!("BROADCAST ({n})"))
                        .font(font.clone())
                        .color(theme.var("--fail"));
                    ui.add(egui::Label::new(warning).extend());
                    ui.add_space(8.);
                }
                let ink = theme.var(fg);
                let text = ui.painter().layout_no_wrap(word.clone(), font, ink);
                let (chip, r) = ui.allocate_exact_size(text.size(), egui::Sense::hover());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &word));
                ui.painter().galley(chip.min, text, ink);
                ui.add_space(8.);
                if let Some(msg) = state.problem.as_ref().or(v.chrome.status.line.as_ref()) {
                    let line = egui::RichText::new(msg).size(12.);
                    ui.add(egui::Label::new(line.color(theme.var("--text-2"))).truncate());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    let font = egui::FontId::monospace(11.);
                    let label_ink = theme.var("--text-3");
                    let key_ink = theme.var("--text-2");
                    for (at, hint) in hints.iter().rev().enumerate() {
                        let label = ui.painter().layout_no_wrap(
                            hint.label.clone(),
                            font.clone(),
                            label_ink,
                        );
                        let keys = hint.keys.as_ref().map(|keys| {
                            ui.painter()
                                .layout_no_wrap(keys.clone(), font.clone(), key_ink)
                        });
                        let gap = if at == 0 {
                            0.
                        } else {
                            crate::tokens::space::XL
                        };
                        let width = label.size().x
                            + keys
                                .as_ref()
                                .map_or(0., |g| g.size().x + crate::tokens::space::MD);
                        if width + gap > ui.available_width() {
                            break;
                        }
                        ui.add_space(gap);
                        ui.label(label);
                        if let Some(keys) = keys {
                            ui.add_space(crate::tokens::space::MD);
                            ui.label(keys);
                        }
                    }
                });
            });
        });
    let rect = status.response.rect;
    ui.painter().hline(
        rect.x_range(),
        rect.top() + 0.5,
        (1., theme.var("--divider")),
    );
}
