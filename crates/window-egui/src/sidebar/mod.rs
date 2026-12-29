mod agents;
pub mod filter;
mod row;
mod summary;
mod tree;

use crate::{client::State, pictures::Pictures, theme::Theme};
use eframe::egui::{self, Rect, Sense, vec2};
use row::{Row, Target};
use tsumugi_core::{
    actions::Action, icons::Icon, keymap::Context, msg::Msg, sidebar::Panel, standing::Tone,
    state::ViewState, tree::nav::Item,
};

/// What every part of the window draws with.
pub struct Draw<'a> {
    pub state: &'a State,
    /// None where the window has no GPU, as in a test.
    pub gpu: Option<&'a eframe::egui_wgpu::RenderState>,
    pub theme: &'a Theme,
    pub pictures: &'a mut Pictures,
    pub out: &'a mut Vec<Msg>,
}

#[derive(Default)]
struct List {
    rows: Vec<(f32, Row)>,
    height: f32,
    selected: Option<Target>,
    reveal: Option<(f32, f32)>,
}

impl List {
    fn replace(&mut self, view: &ViewState, rows: impl Iterator<Item = Row>) {
        self.rows.clear();
        self.height = 0.;
        let mut selected = None;
        for row in rows {
            let top = self.height;
            self.height += row.height();
            if row.target.selected(view) {
                selected = Some(row.target.clone());
                if self.selected != selected {
                    self.reveal = Some((top, self.height));
                }
            }
            self.rows.push((top, row));
        }
        self.selected = selected;
    }

    fn show(&mut self, ui: &mut egui::Ui, id: &str, height: f32, draw: &mut Draw<'_>) {
        egui::ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, false])
            .max_height(height.max(1.))
            .show_viewport(ui, |ui, viewport| {
                ui.set_min_height(self.height);
                let origin = ui.max_rect().min;
                let width = ui.available_width();
                if let Some((top, bottom)) = self.reveal.take() {
                    ui.scroll_to_rect(
                        Rect::from_min_max(origin + vec2(0., top), origin + vec2(width, bottom)),
                        None,
                    );
                }
                let first = self
                    .rows
                    .partition_point(|(y, row)| y + row.height() <= viewport.top());
                for (index, (top, row)) in self.rows.iter().enumerate().skip(first) {
                    if *top >= viewport.bottom() {
                        break;
                    }
                    row.show(
                        ui,
                        Rect::from_min_size(origin + vec2(0., *top), vec2(width, row.height())),
                        index,
                        draw,
                    );
                }
            });
    }
}

#[derive(Default)]
pub struct Sidebar {
    revision: Option<u64>,
    main: List,
    waiting: List,
    counts: (String, Vec<(Icon, Tone, String)>),
}
impl Sidebar {
    fn refresh(&mut self, state: &State) {
        let view = &state.view;
        self.counts = summary::totals(&view.sidebar.totals);
        match view.sidebar.panel {
            Panel::Tree => {
                self.main.replace(
                    view,
                    view.tree
                        .rows()
                        .iter()
                        .filter(|i| !matches!(i, Item::Waiting(..)))
                        .map(|i| tree::row(state, i)),
                );
                self.waiting.replace(
                    view,
                    view.tree.narrowed_waiting().iter().map(|(env, it)| {
                        let mut row =
                            tree::row(state, &Item::Waiting(env.clone(), it.session.id.clone()));
                        row.meta = Some(format!("{} · {}", it.workspace, it.words()));
                        row
                    }),
                );
            }
            Panel::Agents => {
                let several = state.hosts.each().count() > 1;
                let mut current = None;
                let mut rows = Vec::new();
                for agent in view.sidebar.rows() {
                    if current.as_ref() != Some(&agent.key.environment) {
                        current = Some(agent.key.environment.clone());
                        let standing = state.standing(&agent.key.environment);
                        if several
                            || standing.note.is_some()
                            || standing.mark == tsumugi_window_shared::connection::Mark::Stopped
                        {
                            rows.push(Row::environment_heading(
                                agent.key.environment.clone(),
                                state.name(&agent.key.environment),
                                standing,
                            ));
                        }
                    }
                    rows.push(agents::row(view, agent));
                }
                self.main.replace(view, rows.into_iter());
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, draw: &mut Draw<'_>) {
        let view = &draw.state.view;
        let changed = self.revision != Some(draw.state.revision);
        draw.pictures.receive(ui.ctx(), draw.state, changed);
        if changed {
            self.refresh(draw.state);
            self.revision = Some(draw.state.revision);
        }
        let panel = view.sidebar.panel;
        egui::Panel::left("sidebar")
            .default_size(320.)
            .min_size(208.)
            .frame(egui::Frame::side_top_panel(ui.style()).fill(draw.theme.var("--side")))
            .show(ui, |ui| {
                ui.spacing_mut().scroll.dormant_handle_opacity = 0.22;
                ui.spacing_mut().scroll.active_handle_opacity = 0.4;
                ui.add_space(4.);
                switch(ui, panel, draw);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    let small = egui::FontId::proportional(11.);
                    let quiet = draw.theme.var("--text-3");
                    let words = |text: &str, colour| {
                        egui::Label::new(
                            egui::RichText::new(text).font(small.clone()).color(colour),
                        )
                        .truncate()
                    };
                    ui.add(words(&self.counts.0, quiet));
                    for (icon, tone, text) in &self.counts.1 {
                        let idle = *tone == Tone::Idle;
                        let color = if idle { quiet } else { draw.theme.tone(*tone) };
                        ui.add_space(2.);
                        let (rect, _) = ui.allocate_exact_size(vec2(12., 14.), Sense::hover());
                        if idle {
                            ui.painter().circle_filled(rect.center(), 3., color);
                        } else {
                            let mark = Rect::from_center_size(rect.center(), vec2(12., 12.));
                            draw.pictures.icon(ui, *icon, mark, color);
                        }
                        ui.add(words(text, color));
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    let (mark, _) = ui.allocate_exact_size(vec2(14., 14.), Sense::hover());
                    draw.pictures
                        .icon(ui, Icon::Filter, mark, draw.theme.var("--text-3"));
                    filter::show(ui, view, draw.out);
                    {
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(24., 24.), Sense::click());
                        let active = view.tree.active_only();
                        crate::a11y::toggle(&response, active, "Active only");
                        if active || response.hovered() {
                            ui.painter()
                                .rect_filled(rect, 4., ui.visuals().selection.bg_fill);
                        }
                        draw.pictures
                            .icon(ui, Icon::Activity, rect.shrink(4.), draw.theme.accent);
                        if response.on_hover_text("Active").clicked() {
                            draw.out.push(Msg::SidebarPanel(Panel::Tree));
                            draw.out.push(Msg::TreeActiveOnly);
                        }
                    }
                    let (rect, plus) = ui.allocate_exact_size(vec2(24., 24.), Sense::click());
                    crate::a11y::button(&plus, "Start a session");
                    draw.pictures
                        .icon(ui, Icon::Plus, rect.shrink(4.), draw.theme.var("--text-2"));
                    if plus.on_hover_text("Start a session").clicked() {
                        draw.out.push(Msg::PickerOpen);
                    }
                });
                let height = ui.available_height();
                let waiting = panel == Panel::Tree && !self.waiting.rows.is_empty();
                let reserved = if waiting {
                    (self.waiting.height + row::LINE).min(height * 0.4)
                } else {
                    0.
                };
                if self.main.rows.is_empty() {
                    ui.weak("No matching work");
                }
                self.main.show(
                    ui,
                    if panel == Panel::Tree {
                        "tree"
                    } else {
                        "agents"
                    },
                    height - reserved,
                    draw,
                );
                if waiting {
                    ui.separator();
                    ui.strong("Waiting on you");
                    let left = ui.available_height();
                    self.waiting.show(ui, "waiting", left, draw);
                }
            });
    }
}

/// Tree or Agents, the two halves of one control.
fn switch(ui: &mut egui::Ui, panel: Panel, draw: &mut Draw<'_>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
    let line = egui::Stroke::new(1., draw.theme.var("--divider"));
    ui.painter().rect(
        rect,
        8.,
        draw.theme.var("--panel"),
        line,
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink(3.);
    let half = vec2(inner.width() * 0.5, inner.height());
    for (i, (section, label)) in [(Panel::Tree, "Tree"), (Panel::Agents, "Agents")]
        .into_iter()
        .enumerate()
    {
        let part = Rect::from_min_size(inner.min + vec2(half.x * i as f32, 0.), half);
        let on = section == panel;
        let response = ui.interact(part, ui.make_persistent_id(label), Sense::click());
        crate::a11y::tab(&response, on, label);
        let (font, ink) = if on {
            (crate::theme::bold(13.), ui.visuals().text_color())
        } else {
            (egui::FontId::proportional(13.), draw.theme.var("--text-3"))
        };
        if on {
            ui.painter()
                .rect_filled(part, 6., draw.theme.var("--select"));
        }
        ui.painter()
            .text(part.center(), egui::Align2::CENTER_CENTER, label, font, ink);
        if response.clicked() {
            draw.out.push(Msg::SidebarPanel(section));
        }
    }
}

pub fn confirm(ctx: &egui::Context, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    let out = &mut *draw.out;
    let theme = draw.theme;
    let Some(ask) = &view.overlays.confirm else {
        return;
    };
    let (icon, title, body, button) = ask.dialog();
    let response = egui::Modal::new(egui::Id::unique("confirm"))
        .frame(
            egui::Frame::popup(&ctx.global_style())
                .fill(theme.var("--raised"))
                .inner_margin(16.),
        )
        .show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 64.).clamp(160., 388.));
            ui.spacing_mut().item_spacing.y = 10.;
            ui.horizontal(|ui| {
                let (mark, _) = ui.allocate_exact_size(vec2(18., 18.), Sense::hover());
                draw.pictures.icon(ui, icon, mark, theme.var("--text-3"));
                ui.label(egui::RichText::new(&title).font(crate::theme::bold(17.)));
            });
            ui.label(body);
            if let Some((label, mut on)) = ask.option()
                && crate::forms::parts::check(ui, &mut on, label).changed()
            {
                out.push(Msg::ConfirmToggle);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for (label, action, yes) in [
                    (button, Action::OverlayChoose, true),
                    ("Cancel", Action::OverlayClose, false),
                ] {
                    let ink = if yes {
                        theme.var("--on-accent")
                    } else {
                        theme.var("--text")
                    };
                    let fill = if yes {
                        theme.accent
                    } else {
                        theme.var("--panel")
                    };
                    let keys = view.chrome.keymap.keys_for(Context::Confirm, &action);
                    let size = keys
                        .as_ref()
                        .map_or(0., |k| k.chars().count() as f32 * 7. + 18.);
                    let (rect, response) = ui.allocate_exact_size(
                        vec2(24. + label.chars().count() as f32 * 8. + size, 32.),
                        Sense::click(),
                    );
                    crate::a11y::button(&response, label);
                    ui.painter().rect(
                        rect,
                        6.,
                        fill,
                        (
                            1.,
                            if response.hovered() {
                                ink
                            } else {
                                theme.var("--line-strong")
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        rect.left_center() + vec2(12., 0.),
                        egui::Align2::LEFT_CENTER,
                        label,
                        egui::FontId::proportional(14.),
                        ink,
                    );
                    if let Some(keys) = keys {
                        let cap = ui.painter().text(
                            rect.right_center() - vec2(12., 0.),
                            egui::Align2::RIGHT_CENTER,
                            keys,
                            egui::FontId::monospace(11.),
                            ink,
                        );
                        ui.painter().rect_stroke(
                            cap.expand2(vec2(4., 2.)),
                            4.,
                            (1., ink.gamma_multiply(0.55)),
                            egui::StrokeKind::Outside,
                        );
                    }
                    if response.clicked() {
                        out.push(Msg::ConfirmAnswer(yes));
                    }
                }
            });
        });
    crate::a11y::alert_dialog(&response.response, &title);
    if response.should_close() {
        out.push(Msg::ConfirmAnswer(false));
    }
}
