use super::*;
impl App {
    pub(super) fn shell(&mut self, ui: &mut egui::Ui) {
        let hosts = &self.state.hosts;
        let work = hosts.joined(&hosts.environment, &self.state.readings);
        let configured = work.as_ref().and_then(|w| w.config.configured.as_ref());
        let palette = configured.map_or_else(Palette::default, |c| palette_of(&c.theme.colours));
        if self.palette != palette {
            self.theme = theme::Theme::apply(ui.ctx(), &palette);
            self.palette = palette;
            ui.ctx().request_repaint();
        }
        self.router.show(ui, &self.state.view);
        ui.heading("Tsumugi");
        let status = if self.state.connected() {
            "Connected"
        } else {
            "Disconnected"
        };
        ui.colored_label(self.theme.accent, status);
        if let Some(text) = &self.state.problem {
            ui.label(text);
        }
        let sessions: usize = hosts
            .each()
            .filter_map(|(_, h)| h.work.as_ref())
            .map(|w| w.tree.sessions().len())
            .sum();
        ui.monospace(format!(
            "Environments {}    Sessions {sessions}",
            hosts.each().count()
        ));
        if let Some(c) = configured {
            ui.colored_label(self.theme.quiet, format!("Theme · {}", c.theme.name));
        }
        ui.separator();
        ui.label("Local input · 日本語入力");
        ui.add(egui::TextEdit::singleline(&mut self.scratch).id(editor()));
    }
}
