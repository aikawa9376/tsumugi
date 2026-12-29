mod agents;
pub mod filter;
mod row;
mod summary;
mod tree;

use crate::{client::State, pictures::Pictures, theme::Theme};
use eframe::egui::{self, Rect, Role, Sense, WidgetInfo, vec2};
use row::{Row, Target};
use tsumugi_core::{
    icons::Icon, msg::Msg, sidebar::Panel, standing::Tone, state::ViewState, tree::nav::Item,
};

pub struct Draw<'a> {
    pub state: &'a State,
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
    counts: Vec<summary::Count>,
}
impl Sidebar {
    fn refresh(&mut self, state: &State) {
        let view = &state.view;
        self.counts = summary::counts(&view.sidebar.totals);
        match view.sidebar.panel {
            Panel::Tree => {
                self.main.replace(
                    view,
                    view.tree
                        .rows()
                        .iter()
                        .filter(|i| !matches!(i, Item::Waiting(..)))
                        .map(|i| tree::row(view, i)),
                );
                self.waiting.replace(
                    view,
                    view.tree.narrowed_waiting().iter().map(|(env, it)| {
                        let mut row =
                            tree::row(view, &Item::Waiting(env.clone(), it.session.id.clone()));
                        row.meta = Some(format!("{} · {}", it.workspace, it.words()));
                        row
                    }),
                );
            }
            Panel::Agents => {
                self.main.replace(
                    view,
                    view.sidebar
                        .rows()
                        .iter()
                        .map(|agent| agents::row(view, agent)),
                );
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
                ui.horizontal(|ui| {
                    for (section, label) in [(Panel::Tree, "Tree"), (Panel::Agents, "Agents")] {
                        if ui.selectable_label(section == panel, label).clicked() {
                            draw.out.push(Msg::SidebarPanel(section));
                        }
                    }
                });
                ui.horizontal(|ui| {
                    for &(icon, n, tone) in &self.counts {
                        let color = draw.theme.tone(tone);
                        let (rect, _) = ui.allocate_exact_size(vec2(14., 14.), Sense::hover());
                        if tone == Tone::Working {
                            ui.painter().circle_filled(rect.center(), 3.5, color);
                        } else {
                            draw.pictures.icon(ui, icon, rect, color);
                        }
                        ui.colored_label(color, n.to_string());
                    }
                });
                ui.horizontal(|ui| {
                    filter::show(ui, view, draw.out);
                    if panel == Panel::Tree {
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(24., 24.), Sense::click());
                        let active = view.tree.active_only();
                        response.widget_info(|| {
                            WidgetInfo::selected(Role::Button, true, active, "Active")
                        });
                        if active || response.hovered() {
                            ui.painter()
                                .rect_filled(rect, 4., ui.visuals().selection.bg_fill);
                        }
                        draw.pictures
                            .icon(ui, Icon::Activity, rect.shrink(4.), draw.theme.accent);
                        if response.on_hover_text("Active").clicked() {
                            draw.out.push(Msg::TreeActiveOnly);
                        }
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

pub fn confirm(ctx: &egui::Context, view: &ViewState, out: &mut Vec<Msg>) {
    let Some(ask) = &view.overlays.confirm else {
        return;
    };
    let (_, title, body, button) = ask.dialog();
    let response = egui::Modal::new(egui::Id::unique("confirm")).show(ctx, |ui| {
        ui.set_max_width(420.);
        ui.heading(title);
        ui.label(body);
        if let Some((label, mut on)) = ask.option()
            && ui.checkbox(&mut on, label).changed()
        {
            out.push(Msg::ConfirmToggle);
        }
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                out.push(Msg::ConfirmAnswer(false));
            }
            if ui.button(button).clicked() {
                out.push(Msg::ConfirmAnswer(true));
            }
        });
    });
    if response.should_close() {
        out.push(Msg::ConfirmAnswer(false));
    }
}
