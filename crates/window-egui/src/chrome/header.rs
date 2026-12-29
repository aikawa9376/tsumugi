use crate::{client::State, theme::Theme};
use eframe::egui;
use tsumugi_core::tree;

pub fn show(ui: &mut egui::Ui, state: &State, theme: &Theme) {
    let hosts = &state.hosts;
    let showing = state.view.content.showing();
    let env = hosts.environment_of(showing.tab.as_ref());
    let work = hosts.work(env);
    egui::Panel::top("header").exact_size(34.).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            ui.strong("Tsumugi");
            ui.colored_label(theme.accent, state.name(env));
            if !state.connected() {
                ui.weak("Disconnected");
            }
            if let Some(crumbs) = tree::crumbs(
                &showing,
                work,
                tree::listed_issues(hosts.own().work.as_ref()),
            ) {
                let mut parts = Vec::new();
                if let Some((name, _)) = crumbs.workspace {
                    parts.push(name);
                }
                parts.push(
                    crumbs
                        .named
                        .unwrap_or_else(|| tsumugi_core::content::file_name(&crumbs.worktree)),
                );
                if !crumbs.target.is_empty() {
                    parts.push(crumbs.target);
                }
                ui.add(egui::Label::new(crate::emoji::plain(&parts.join("  ›  "))).truncate());
            } else {
                ui.colored_label(
                    theme.quiet,
                    format!(
                        "{} environments · {} sessions",
                        hosts.each().count(),
                        state.view.sidebar.totals.total()
                    ),
                );
                if let Some(c) = work.and_then(|w| w.config.configured.as_ref()) {
                    ui.colored_label(theme.quiet, &c.theme.name);
                }
            }
        });
    });
}
