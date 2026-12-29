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
        let mut out = Vec::new();
        for live in self.state.retain.drain(..) {
            self.router.retain(live);
        }
        let mut draw = sidebar::Draw {
            state: &self.state,
            theme: &self.theme,
            pictures: &mut self.pictures,
            out: &mut out,
        };
        self.sidebar.show(ui, &mut draw);
        self.tabs.show(ui, &mut draw, &mut self.router);
        sidebar::confirm(ui.ctx(), &self.state.view, &mut out);
        if !out.is_empty() {
            for msg in out {
                self.state.dispatch(msg);
            }
            ui.ctx().request_repaint();
        }
    }
}
