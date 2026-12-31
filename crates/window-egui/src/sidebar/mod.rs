mod agents;
pub mod filter;
mod row;
mod summary;
mod tree;

use crate::tokens::space;
use crate::{client::State, forms::parts, issues::bulk::Bulk, pictures::Pictures, theme::Theme};
use eframe::egui::{self, Rect, Sense, vec2};
use row::{IssuePress, Row, Target, TreeBulk};
use std::collections::HashSet;
use tsumugi_core::{
    actions::Action,
    content::{Area, BrowserId, shown_environment_of},
    icons::Icon,
    keymap::Context,
    msg::Msg,
    sidebar::Panel,
    standing::Tone,
    state::ViewState,
    tree::nav::Item,
};
use tsumugi_model::EnvironmentId;
use tsumugi_window_shared::{
    browser::retention,
    bulk_issues::{KeyAction, Selection, TreeRows, key_action, tree_rows},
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

pub(crate) fn working_dot(ui: &egui::Ui, center: egui::Pos2, color: egui::Color32) {
    let ink = crate::working_mark::ink(
        ui,
        Rect::from_center_size(center, vec2(7., 7.)),
        color,
        true,
    );
    ui.painter().circle_filled(center, 3.5, ink);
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
        let mut reveal = None;
        for row in rows {
            if self.height > 0. && row.agent_heading() {
                self.height += space::BASE;
            } else if row.heading && matches!(row.target, Target::Tree(_)) && self.height > 0. {
                self.height += space::MD;
            }
            let top = self.height;
            self.height += row.height();
            if matches!(row.target, Target::Naming)
                || (selected.is_none() && row.target.selected(view))
            {
                selected = Some(row.target.clone());
                reveal = Some((top, self.height));
            }
            self.rows.push((top, row));
        }
        if self.selected != selected {
            self.reveal = reveal;
        }
        self.selected = selected;
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        height: f32,
        draw: &mut Draw<'_>,
        mut bulk: Option<&mut TreeBulk<'_>>,
    ) {
        egui::ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, false])
            .max_height(height.max(1.))
            .show_viewport(ui, |ui, viewport| {
                // A row is known by its place: two lists drawn at once would
                // otherwise take each other's clicks.
                let rows = ui.make_persistent_id(id);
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
                        rows.with(index),
                        draw,
                        bulk.as_deref_mut(),
                    );
                }
            });
    }
}

#[derive(Default)]
pub struct Sidebar {
    revision: Option<u64>,
    freed: HashSet<BrowserId>,
    main: List,
    waiting: List,
    counts: (String, Vec<(Icon, Tone, String)>),
    bulk_tree: Selection,
    bulk_rows: TreeRows,
    bulk_dialog: Option<Bulk>,
    press: IssuePress,
    shown_env: Option<EnvironmentId>,
}
impl Sidebar {
    fn sync_bulk(&mut self, view: &ViewState) {
        let now_env = shown_environment_of(&view.content, &view.hosts);
        if self.shown_env.as_ref().is_some_and(|env| *env != now_env)
            || view.overlays.local_issues.is_some()
        {
            self.bulk_tree.clear();
        }
        self.shown_env = Some(now_env);
        self.bulk_rows = tree_rows(&view.tree, &view.hosts, self.bulk_tree.group());
        self.bulk_rows.reconcile(&mut self.bulk_tree);
    }

    /// Whether what to do with the rows chosen is asked: it holds the keys.
    pub fn asking(&self) -> bool {
        self.bulk_dialog.is_some()
    }

    /// Keys for sidebar multi-selection (`Space`, `*`, `Escape`, `F2`) and
    /// while the sidebar's bulk dialog is open.
    pub fn input(&mut self, state: &State, event: &egui::Event) -> bool {
        let pressed = |wanted: egui::Key| matches!(event, egui::Event::Key { key, pressed: true, .. } if *key == wanted);
        if self.bulk_dialog.is_some() {
            if pressed(egui::Key::Escape) && self.bulk_dialog.as_ref().is_some_and(Bulk::closes) {
                self.bulk_dialog = None;
            }
            return matches!(event, egui::Event::Key { .. } | egui::Event::Text(_));
        }
        let view = &state.view;
        if view.content.focus != Area::Sidebar || view.sidebar.panel != Panel::Tree {
            return false;
        }
        let code = match event {
            egui::Event::Text(text) if text == "*" => tsumugi_model::Key::new("*"),
            egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } => crate::input::key(*key, *modifiers),
            _ => return false,
        };
        if !matches!(code.key.as_str(), " " | "*" | "Escape" | "F2") {
            return false;
        }
        self.sync_bulk(view);
        let issue = view
            .tree
            .selected
            .as_ref()
            .and_then(|row| self.bulk_rows.items.get(row));
        let selected = !self.bulk_tree.is_empty();
        match key_action(
            &code,
            false,
            !self.bulk_rows.rows.is_empty(),
            issue.is_some(),
            selected,
        ) {
            Some(KeyAction::Toggle) => {
                if let Some((group, issue)) = issue {
                    self.bulk_tree.toggle(group, &issue.id);
                    self.sync_bulk(view);
                }
            }
            Some(KeyAction::All) => {
                if let Some(group) = &self.bulk_rows.group {
                    self.bulk_tree.select_all(group, &self.bulk_rows.rows);
                    self.sync_bulk(view);
                }
            }
            Some(KeyAction::Clear) => {
                self.bulk_tree.clear();
                self.sync_bulk(view);
            }
            Some(KeyAction::Menu) => {
                if let Some(group) = self.bulk_rows.group.clone() {
                    self.bulk_dialog = Bulk::of_group(&self.bulk_tree, group, &self.bulk_rows.rows);
                }
            }
            _ => return false,
        }
        true
    }

    fn refresh(&mut self, state: &State) {
        let view = &state.view;
        self.sync_bulk(view);
        self.counts = summary::totals(&view.sidebar.totals);
        match view.sidebar.panel {
            Panel::Tree => {
                let naming = view.overlays.naming.as_ref().map(|n| {
                    let under = n.under();
                    let depth = view.tree.depth(&under) + 1;
                    (under, n.kind, depth)
                });
                let mut rows = Vec::new();
                for item in view
                    .tree
                    .rows()
                    .iter()
                    .filter(|i| !matches!(i, Item::Waiting(..)))
                {
                    rows.push(tree::row(state, item, &self.freed));
                    if let Some((under, kind, depth)) = &naming
                        && under == item
                    {
                        rows.push(Row::naming(*kind, *depth));
                    }
                }
                self.main.replace(view, rows.into_iter());
                self.waiting.replace(
                    view,
                    view.tree.narrowed_waiting().iter().map(|(env, it)| {
                        let mut row = tree::row(
                            state,
                            &Item::Waiting(env.clone(), it.session.id.clone()),
                            &self.freed,
                        );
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
        let freed = retention::freed();
        let changed = self.revision != Some(draw.state.revision) || self.freed != freed;
        draw.pictures.receive(ui.ctx(), draw.state, changed);
        if changed {
            self.freed = freed;
            self.refresh(draw.state);
            self.revision = Some(draw.state.revision);
        }
        let panel = view.sidebar.panel;
        let panels = &view.chrome.panels;
        let width = panels.layout.drawn(panels.body).0 as f32;
        let shown = egui::Panel::left("sidebar")
            .show_separator_line(false)
            .exact_size(width)
            .frame(
                egui::Frame::NONE
                    .fill(draw.theme.var("--side"))
                    .inner_margin(egui::Margin::symmetric(12, 0)),
            )
            .show(ui, |ui| {
                ui.spacing_mut().scroll.dormant_handle_opacity = 0.22;
                ui.spacing_mut().scroll.active_handle_opacity = 0.4;
                ui.spacing_mut().item_spacing.y = 0.;
                switch(ui, panel, draw);
                let before_selection = self.bulk_tree.clone();
                if panel == Panel::Tree
                    && let Some(group) = self.bulk_tree.group().cloned()
                {
                    let count = self.bulk_tree.ordered(&group, &self.bulk_rows.rows).len();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.;
                        parts::note(ui, draw.theme, &format!("{count} selected"));
                        if parts::button(
                            ui,
                            draw.theme,
                            parts::Weight::Plain,
                            "Select all",
                            !self.bulk_rows.rows.is_empty(),
                        ) {
                            self.bulk_tree.select_all(&group, &self.bulk_rows.rows);
                        }
                        if count > 0 {
                            if parts::button(ui, draw.theme, parts::Weight::Plain, "Clear", true) {
                                self.bulk_tree.clear();
                            }
                            if parts::button(ui, draw.theme, parts::Weight::Plain, "Actions…", true)
                            {
                                self.bulk_dialog = Bulk::of_group(
                                    &self.bulk_tree,
                                    group.clone(),
                                    &self.bulk_rows.rows,
                                );
                            }
                        }
                    });
                } else {
                    let width = ui.available_width();
                    let band = ui
                        .allocate_ui_with_layout(
                            vec2(width, 30.),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_min_size(vec2(width, 30.));
                                ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
                                ui.spacing_mut().item_spacing.x = 2.;
                                let quiet = draw.theme.var("--text-3");
                                let short = |text: &str, limit: f32| {
                                    if width <= limit {
                                        text.split_whitespace()
                                            .next()
                                            .unwrap_or_default()
                                            .to_owned()
                                    } else {
                                        text.to_owned()
                                    }
                                };
                                ui.label(
                                    egui::RichText::new(short(&self.counts.0, 255.))
                                        .size(11.)
                                        .color(quiet),
                                );
                                for (icon, tone, text) in &self.counts.1 {
                                    let idle = *tone == Tone::Idle;
                                    let color = if idle { quiet } else { draw.theme.tone(*tone) };
                                    ui.add_space(if width <= 255. { 2. } else { 6. });
                                    let size = if idle || *tone == Tone::Working {
                                        6.
                                    } else {
                                        12.
                                    };
                                    let (rect, _) =
                                        ui.allocate_exact_size(vec2(size, size), Sense::hover());
                                    if size == 6. {
                                        ui.painter().circle_filled(rect.center(), 3., color);
                                    } else {
                                        draw.pictures.icon(ui, *icon, rect, color);
                                    }
                                    let font = if idle {
                                        egui::FontId::proportional(11.)
                                    } else {
                                        crate::theme::bold(11.)
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(short(text, 200.))
                                                .font(font)
                                                .color(color),
                                        )
                                        .truncate(),
                                    );
                                }
                            },
                        )
                        .response
                        .rect;
                    ui.painter().line_segment(
                        [band.left_bottom(), band.right_bottom()],
                        (1., draw.theme.var("--divider")),
                    );
                }
                let filter = ui.horizontal(|ui| {
                    ui.set_height(32.);
                    ui.spacing_mut().item_spacing.x = space::MD;
                    filter::show(ui, draw);
                    ui.spacing_mut().item_spacing.x = 2.;
                    {
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(22., 22.), Sense::click());
                        let active = view.tree.active_only();
                        crate::a11y::toggle(&response, active, "Active only");
                        if active || response.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                4.,
                                draw.theme.var(if active {
                                    "--run-tint"
                                } else {
                                    "--line-strong"
                                }),
                            );
                        }
                        draw.pictures.icon(
                            ui,
                            Icon::Activity,
                            rect.shrink(4.),
                            if active {
                                draw.theme.accent
                            } else {
                                draw.theme.var("--text-3")
                            },
                        );
                        if response.on_hover_text("Active").clicked() {
                            draw.out.push(Msg::SidebarPanel(Panel::Tree));
                            draw.out.push(Msg::TreeActiveOnly);
                        }
                    }
                    let (rect, plus) = ui.allocate_exact_size(vec2(22., 22.), Sense::click());
                    crate::a11y::button(&plus, "Start a session");
                    draw.pictures
                        .icon(ui, Icon::Plus, rect.shrink(4.), draw.theme.var("--text-2"));
                    if plus.on_hover_text("Start a session").clicked() {
                        draw.out.push(Msg::PickerOpen);
                    }
                });
                let row = filter.response.rect.expand2(vec2(space::LG, 0.));
                let focused = ui.memory(|m| m.has_focus(filter::find()));
                ui.painter().hline(
                    row.x_range(),
                    row.bottom() - 0.5,
                    (
                        1.,
                        draw.theme
                            .var(if focused { "--accent" } else { "--divider" }),
                    ),
                );
                let height = ui.available_height();
                let waiting = panel == Panel::Tree && !self.waiting.rows.is_empty();
                let reserved = if waiting {
                    (self.waiting.height + 22. + space::BASE + space::MD).min(height * 0.4)
                } else {
                    0.
                };
                if self.main.rows.is_empty() {
                    ui.weak("No matching work");
                }
                if panel == Panel::Tree {
                    let mut bulk = TreeBulk {
                        rows: &self.bulk_rows,
                        selection: &mut self.bulk_tree,
                        press: &mut self.press,
                    };
                    self.main
                        .show(ui, "tree", height - reserved, draw, Some(&mut bulk));
                } else {
                    self.main.show(ui, "agents", height - reserved, draw, None);
                }
                if self.bulk_tree != before_selection {
                    self.sync_bulk(&draw.state.view);
                }
                if waiting {
                    let area = ui.available_rect_before_wrap();
                    ui.painter().line_segment(
                        [area.left_top(), area.right_top()],
                        (1., draw.theme.var("--divider")),
                    );
                    let title = egui::RichText::new("Waiting on you").size(12.);
                    egui::Frame::NONE
                        .inner_margin(egui::Margin {
                            left: 8,
                            right: 8,
                            top: space::BASE as i8,
                            bottom: space::MD as i8,
                        })
                        .show(ui, |ui| {
                            ui.label(title.color(draw.theme.var("--text-2")));
                        });
                    let left = ui.available_height();
                    self.waiting.show(ui, "waiting", left, draw, None);
                }
            });
        crate::shell::splitter(
            ui,
            shown.response.rect,
            tsumugi_core::chrome::panels::layout::Side::Sidebar,
            draw,
        );
        if let Some(bulk) = &mut self.bulk_dialog
            && bulk.show(ui.ctx(), draw, &mut self.bulk_tree)
        {
            self.bulk_dialog = None;
            self.sync_bulk(&draw.state.view);
        }
    }
}

/// Tree or Agents, the two halves of one control.
fn switch(ui: &mut egui::Ui, panel: Panel, draw: &mut Draw<'_>) {
    let (inner, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), crate::tokens::height::TAB_BAR),
        Sense::hover(),
    );
    crate::tabs::baseline(ui, inner.expand2(vec2(space::LG, 0.)), draw.theme);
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
            (crate::theme::bold(13.), draw.theme.var("--text"))
        } else {
            (egui::FontId::proportional(13.), draw.theme.var("--text-3"))
        };
        if on {
            crate::tabs::underline(ui, part, draw.theme);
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
                ui.label(egui::RichText::new(&title).font(crate::theme::bold(16.)));
            });
            ui.label(
                egui::RichText::new(body)
                    .size(12.)
                    .line_height(Some(18.))
                    .color(theme.var("--text-2")),
            );
            if let Some((label, mut on)) = ask.option() {
                ui.horizontal(|ui| {
                    if crate::forms::parts::check(ui, &mut on, label).changed() {
                        out.push(Msg::ConfirmToggle);
                    }
                    crate::theme::keycap(ui, "b", theme);
                });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for (label, action, yes) in [
                    (button, Action::OverlayChoose, true),
                    ("Cancel", Action::OverlayClose, false),
                ] {
                    let (ink, fill) = if !yes {
                        (theme.var("--text"), theme.var("--select"))
                    } else if ask.destroys() {
                        (theme.var("--on-accent"), theme.var("--fail"))
                    } else {
                        (theme.var("--on-accent"), theme.accent)
                    };
                    let lay = |text: String, font| ui.painter().layout_no_wrap(text, font, ink);
                    let word = if yes {
                        crate::theme::bold(13.)
                    } else {
                        egui::FontId::proportional(13.)
                    };
                    let word = lay(label.to_owned(), word);
                    let keys = view.chrome.keymap.keys_for(Context::Confirm, &action);
                    let keys = keys.map(|keys| {
                        ui.painter().layout_no_wrap(
                            keys,
                            egui::FontId::monospace(10.),
                            theme.var("--text"),
                        )
                    });
                    let cap = keys.as_ref().map_or(0., |k| k.size().x + 10.);
                    let lead = if keys.is_some() { cap + 6. } else { 0. };
                    let (rect, response) = ui
                        .allocate_exact_size(vec2(24. + lead + word.size().x, 32.), Sense::click());
                    crate::a11y::button(&response, label);
                    let painter = ui.painter();
                    painter.rect_filled(rect, 6., fill);
                    if response.hovered() || response.has_focus() {
                        let edge = (1., ink.gamma_multiply(0.6));
                        painter.rect_stroke(rect, 6., edge, egui::StrokeKind::Inside);
                    }
                    let left = rect.left_center() + vec2(12., 0.);
                    if let Some(keys) = keys {
                        let cap = Rect::from_center_size(left + vec2(cap / 2., 0.), vec2(cap, 20.));
                        painter.rect_filled(cap, 4., theme.var("--raised"));
                        painter.galley(cap.center() - keys.size() / 2., keys, theme.var("--text"));
                    }
                    painter.galley(left + vec2(lead, -word.size().y / 2.), word, ink);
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

pub fn folds(view: &ViewState) -> serde_json::Result<String> {
    let agents: Vec<_> = view
        .sidebar
        .collapsed
        .iter()
        .map(|key| (key.environment.to_string(), &key.identity))
        .collect();
    serde_json::to_string(&(view.tree.full_folds().choices(), agents))
}

pub fn restore_folds(view: &mut ViewState, saved: &str) {
    use tsumugi_core::sidebar::{Identity, NodeKey};
    let Ok((tree, agents)) = serde_json::from_str::<(_, Vec<(String, Identity)>)>(saved) else {
        return;
    };
    view.tree.folds.restore_choices(tree);
    view.sidebar.collapsed = agents
        .into_iter()
        .map(|(env, identity)| NodeKey {
            environment: EnvironmentId::new(env),
            identity,
        })
        .collect();
}
