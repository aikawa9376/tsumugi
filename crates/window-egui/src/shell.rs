use super::*;
use tsumugi_core::content::Area;

impl App {
    /// What the parts do whether or not the window is drawn.
    pub(super) fn work(
        &mut self,
        ctx: &egui::Context,
        gpu: Option<&eframe::egui_wgpu::RenderState>,
    ) {
        let mut out = Vec::new();
        let mut draw = sidebar::Draw {
            state: &self.state,
            gpu,
            theme: &self.theme,
            pictures: &mut self.pictures,
            out: &mut out,
        };
        for part in self.state.parts.borrow_mut().iter_mut() {
            part.work(ctx, &mut draw);
        }
        for msg in out {
            self.state.dispatch(msg);
        }
    }

    pub(super) fn shell(
        &mut self,
        ui: &mut egui::Ui,
        gpu: Option<&eframe::egui_wgpu::RenderState>,
    ) {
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
            gpu,
            theme: &self.theme,
            pictures: &mut self.pictures,
            out: &mut out,
        };
        chrome::header::show(ui, &mut draw);
        chrome::status_bar::show(ui, &self.state, &self.theme);
        chrome::banner::show(ui, &mut draw);
        draw.state
            .terminals
            .begin(ui.ctx(), draw.gpu, draw.state, &self.palette);
        let whole = ui.available_rect_before_wrap();
        if self.state.view.chrome.panels.layout.show_sidebar {
            self.sidebar.show(ui, &mut draw);
        } else {
            // Tabs still need finished portraits when the tree is hidden.
            draw.pictures.receive(ui.ctx(), draw.state, false);
        }
        for part in draw.state.parts.borrow_mut().iter_mut() {
            part.side(ui, &mut draw);
        }
        let center = ui.available_rect_before_wrap();
        self.tabs.show(ui, &mut draw, &mut self.router);
        // A press anywhere in a side panel gives it the keys, as on its rows.
        let focus = draw.state.view.content.focus;
        let pressed = ui.input(|i| {
            let at = i.pointer.interact_pos().filter(|_| i.pointer.any_pressed());
            at.filter(|at| whole.contains(*at))
        });
        if let Some(at) = pressed.filter(|at| ui.ctx().layer_id_at(*at) == Some(ui.layer_id())) {
            let area = if at.x < center.left() {
                Some(Area::Sidebar)
            } else if at.x > center.right() {
                Some(Area::Details)
            } else {
                None
            };
            if let Some(area) = area.filter(|area| *area != focus) {
                draw.out.push(Msg::Focus(area));
            }
        }
        // A thin line around the panel that has the keys.
        let keys = match focus {
            Area::Sidebar => whole.with_max_x(center.left()),
            Area::Details => whole.with_min_x(center.right()),
            _ => center,
        };
        let line = (1., draw.theme.var("--focus-frame"));
        ui.painter()
            .rect_stroke(keys, 0., line, egui::StrokeKind::Inside);
        self.state.terminals.end();
        for part in draw.state.parts.borrow_mut().iter_mut() {
            part.show(ui.ctx(), &mut draw);
        }
        chrome::sheets::show(ui.ctx(), &mut draw);
        chrome::ended::show(ui.ctx(), &mut draw);
        chrome::picker::show(ui.ctx(), &mut draw);
        chrome::menu::show(ui.ctx(), &mut draw);
        sidebar::confirm(ui.ctx(), &mut draw);
        if !out.is_empty() {
            for msg in out {
                self.state.dispatch(msg);
            }
            ui.ctx().request_repaint();
        }
    }
}
