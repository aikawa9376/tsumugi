//! The settings (#542): a window of its own with the pages at the left, each
//! change kept as it is made.
use crate::theme::ScrollExt;
use crate::tokens::{height, radius, space};
use crate::{client::State, part::Part, sidebar::Draw};
use eframe::egui::{self, Align2, FontId, Rect, RichText, Sense, Ui, pos2, vec2};
use tsumugi_core::{effect::Effect, icons::Icon, msg::Msg};
use tsumugi_model::EnvironmentId;
use values::Values;
use widgets::{Cx, Drafts};

mod about;
mod agent_options;
mod appearance;
mod console;
mod details;
mod general;
mod keys;
mod machines;
mod mcp;
mod mcp_oauth;
mod neovim;
mod presets;
mod profiles;
mod programs;
mod serving;
mod skills;
mod suggestions;
mod usage_guard;
mod values;
mod vault;
mod widgets;
mod window;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
enum Pane {
    #[default]
    General,
    Agents,
    Programs,
    Mcp,
    Presets,
    Suggestions,
    Skills,
    Appearance,
    Window,
    Console,
    Details,
    Serving,
    Machines,
    Keys,
    About,
}

/// The pages of the machine edited, in the order they are listed under its
/// name.
const MACHINE: [Pane; 7] = [
    Pane::General,
    Pane::Agents,
    Pane::Programs,
    Pane::Mcp,
    Pane::Presets,
    Pane::Suggestions,
    Pane::Skills,
];
/// The pages of this computer, for every machine.
const EVERY_MACHINE: [Pane; 7] = [
    Pane::Appearance,
    Pane::Window,
    Pane::Console,
    Pane::Details,
    Pane::Keys,
    Pane::Serving,
    Pane::Machines,
];

impl Pane {
    fn title(self) -> &'static str {
        match self {
            Pane::General => "General",
            Pane::Agents => "Agents",
            Pane::Mcp => "MCP servers",
            Pane::Programs => "Programs",
            Pane::Presets => "Presets",
            Pane::Skills => "Skills",
            Pane::Suggestions => "Prompt suggestions",
            Pane::Appearance => "Appearance",
            Pane::Window => "Window",
            Pane::Console => "Console panel",
            Pane::Details => "Details panel",
            Pane::Keys => "Keys",
            Pane::About => "About",
            Pane::Serving => "Accept connections",
            Pane::Machines => "Machines",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Pane::General | Pane::Window => Icon::AdjustmentsHorizontal,
            Pane::Agents => Icon::Message,
            Pane::Mcp => Icon::Server,
            Pane::Programs => Icon::Terminal2,
            Pane::Presets => Icon::UsersGroup,
            Pane::Skills => Icon::Book,
            Pane::Suggestions => Icon::MessageQuestion,
            Pane::Appearance => Icon::SunMoon,
            Pane::Console => Icon::Terminal,
            Pane::Details => Icon::LayoutSidebarRight,
            Pane::Keys => Icon::Keyboard,
            Pane::About => Icon::InfoCircle,
            Pane::Serving => Icon::UsersGroup,
            Pane::Machines => Icon::Server,
        }
    }

    /// Whether it changes the work settings of the machine edited.
    fn works(self) -> bool {
        MACHINE.contains(&self)
    }

    /// Where what it changes is kept, and for what.
    fn kept(self, local: bool) -> &'static str {
        match self {
            Pane::About => "",
            Pane::Mcp if local => {
                "Kept on this computer, for this environment. Each change is saved at once."
            }
            Pane::Mcp => "Kept on this work machine. Each change is saved at once.",
            Pane::Serving => "This computer, for other computers to work on.",
            Pane::Machines => "Kept on this computer; every window lists their work.",
            Pane::Appearance => {
                "Saved on this computer for all machines, and written into each one's work settings."
            }
            _ if self.works() && local => "Work settings for this environment on this computer.",
            _ if self.works() => "Work settings on this work machine.",
            _ => "Saved on this computer for all machines.",
        }
    }
}

/// The settings window while it is open.
struct Window {
    env: EnvironmentId,
    pane: Pane,
    focus: bool,
    values: Values,
    drafts: Drafts,
    console: console::Fonts,
    agents: profiles::Agents,
    machines: machines::Machines,
    mcp: mcp::Mcp,
    skills: skills::Skills,
    vault: vault::Vault,
    details: details::Details,
    keys: keys::Keys,
    about: about::About,
    /// Made when its page is first shown, as it reads this computer's files.
    served: Option<Box<serving::Served>>,
}

#[derive(Default)]
struct Stage {
    open: Option<Window>,
}

impl Part for Stage {
    fn effect(&mut self, _state: &State, effect: Effect, _out: &mut Vec<Msg>) -> Option<Effect> {
        let Effect::OpenSettings(env) = effect else {
            return Some(effect);
        };
        match &mut self.open {
            Some(open) if open.env == env => open.focus = true,
            _ => {
                self.open = Some(Window {
                    env,
                    pane: Pane::default(),
                    focus: true,
                    values: Values::default(),
                    drafts: Drafts::default(),
                    console: Default::default(),
                    agents: Default::default(),
                    machines: Default::default(),
                    mcp: Default::default(),
                    skills: Default::default(),
                    vault: Default::default(),
                    details: Default::default(),
                    keys: Default::default(),
                    about: Default::default(),
                    served: None,
                });
            }
        }
        None
    }

    fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        if let Some(open) = &mut self.open
            && !open.show(ctx, draw)
        {
            self.open = None;
        }
    }
}

pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}

impl Window {
    /// Draws it; false once it was closed.
    fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) -> bool {
        self.values.take(draw.state, &self.env);
        let title = format!("Settings · {}", draw.state.name(&self.env));
        let builder = egui::ViewportBuilder::default()
            .with_title(title.clone())
            .with_app_id(crate::APP_ID)
            .with_inner_size([820., 580.])
            .with_min_inner_size([640., 420.])
            .with_maximize_button(false)
            .with_decorations(!cfg!(target_os = "linux"));
        let id = egui::ViewportId(egui::Id::unique("settings"));
        let mut open = true;
        ctx.show_viewport_immediate(id, builder, |ui, _class| {
            if std::mem::take(&mut self.focus) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            if ui.ctx().input(|i| i.viewport().close_requested()) {
                open = false;
            }
            widgets::clipboard(ui.ctx());
            let fill = draw.theme.var("--panel");
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(fill))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(8., 6.);
                    if cfg!(target_os = "linux") {
                        open &= bar(ui, draw, &title);
                        edges(ui);
                    }
                    self.body(ui, draw);
                });
        });
        // Fields left by closing are kept too: once more, none counts as drawn.
        if !open {
            let changes = self.drafts.settle();
            self.values.change(draw.state, &self.env, changes, draw.out);
        }
        let changes = self.drafts.settle();
        self.values.change(draw.state, &self.env, changes, draw.out);
        self.values.flush(draw.state, &self.env);
        open
    }

    fn body(&mut self, ui: &mut Ui, draw: &mut Draw<'_>) {
        let whole = ui.available_rect_before_wrap();
        let split = whole.left() + if whole.width() <= 760. { 155. } else { 208. };
        let nav = whole.with_max_x(split);
        let page = whole.with_min_x(split + 1.);
        ui.painter()
            .rect_filled(page, 0., draw.theme.var("--ground"));
        let line = draw.theme.var("--line");
        ui.painter().vline(split, whole.y_range(), (1., line));
        let chosen = self.pane;
        ui.scope_builder(egui::UiBuilder::new().max_rect(nav), |ui| {
            self.nav(ui, draw)
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(page), |ui| {
            self.page(ui, draw, chosen)
        });
    }

    fn nav(&mut self, ui: &mut Ui, draw: &mut Draw<'_>) {
        let name = draw.state.name(&self.env);
        let envs: Vec<_> = draw
            .state
            .hosts
            .each()
            .map(|(id, _)| (id.clone(), draw.state.name(id)))
            .collect();
        egui::ScrollArea::vertical()
            .id_salt("settings nav")
            .auto_shrink([false, false])
            .show_scroll(ui, draw.theme, |ui| {
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(12, 16))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.;
                        if envs.len() > 1 {
                            let mut chosen = self.env.clone();
                            let id = ui.make_persistent_id("settings environment");
                            crate::forms::parts::choice(
                                ui,
                                draw.theme,
                                id,
                                &name,
                                eframe::egui::vec2(ui.available_width(), 32.),
                                |ui| {
                                    for (id, label) in &envs {
                                        if crate::forms::parts::option(
                                            ui,
                                            draw.theme,
                                            *id == chosen,
                                            label,
                                        )
                                        .clicked()
                                        {
                                            chosen = id.clone();
                                            ui.close();
                                        }
                                    }
                                },
                            );
                            if chosen != self.env {
                                self.env = chosen;
                                self.values = Values::default();
                                self.drafts = Drafts::default();
                                self.agents = Default::default();
                                self.mcp = Default::default();
                                self.skills = Default::default();
                                self.vault = Default::default();
                            }
                            let standing = draw.state.standing(&self.env);
                            if let Some(note) = standing.note {
                                ui.add_space(2.);
                                crate::machines::ui::pill(ui, draw, note);
                            }
                        } else {
                            heading(ui, draw, &name);
                        }
                        for pane in MACHINE {
                            self.item(ui, draw, pane);
                            if pane == Pane::Agents && self.pane == pane {
                                self.profiles(ui, draw);
                            }
                        }
                        heading(ui, draw, "All machines");
                        for pane in EVERY_MACHINE {
                            self.item(ui, draw, pane);
                        }
                        ui.add_space((ui.available_height() - 33.).max(12.));
                        self.item(ui, draw, Pane::About);
                    });
            });
    }

    /// The pages under Agents.
    fn profiles(&mut self, ui: &mut Ui, draw: &mut Draw<'_>) {
        let theme = draw.theme;
        let shown = self.agents.page(&self.values.now);
        for entry in tsumugi_core::agent_pages::entries(&self.values.now) {
            let on = entry.page == shown;
            let width = ui.available_width();
            let (rect, r) = ui.allocate_exact_size(vec2(width, 29.), Sense::click());
            r.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, true, on, entry.label.as_str())
            });
            let painter = ui.painter();
            if on {
                painter.rect_filled(rect, 6., theme.var("--select"));
            } else if r.hovered() {
                painter.rect_filled(rect, 6., theme.var("--raised"));
            }
            let ink = theme.var(if on || r.hovered() {
                "--text"
            } else {
                "--text-2"
            });
            let font = FontId::proportional(12.);
            let name = crate::theme::line(painter, &entry.label, font, ink, width - 54.);
            let at = pos2(rect.left() + 36., rect.center().y - name.size().y / 2.).round();
            painter.galley(at, name, ink);
            if entry.default {
                let at = pos2(rect.right() - 12., rect.center().y).round();
                let at = Rect::from_center_size(at, vec2(12., 12.));
                draw.pictures.icon(ui, Icon::Check, at, theme.var("--wait"));
            }
            if r.clicked() {
                self.agents.choose(entry.page);
                ui.ctx().request_repaint();
            }
        }
    }

    fn item(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, pane: Pane) {
        let on = self.pane == pane;
        let theme = draw.theme;
        let width = ui.available_width();
        let (rect, r) = ui.allocate_exact_size(vec2(width, 31.), Sense::click());
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, pane.title()));
        let painter = ui.painter();
        if on && pane != Pane::Agents {
            painter.rect_filled(rect, 6., theme.var("--select"));
        } else if r.hovered() {
            painter.rect_filled(rect, 6., theme.var("--raised"));
        }
        let ink = theme.var(if on || r.hovered() {
            "--text"
        } else {
            "--text-2"
        });
        painter.text(
            pos2(rect.left() + 36., rect.center().y).round(),
            Align2::LEFT_CENTER,
            pane.title(),
            FontId::proportional(13.),
            ink,
        );
        let at = Rect::from_center_size(
            pos2(rect.left() + 20., rect.center().y).round(),
            vec2(16., 16.),
        );
        let tint = theme.var(if on { "--accent" } else { "--text-3" });
        draw.pictures.icon(ui, pane.icon(), at, tint);
        if r.clicked() {
            self.pane = pane;
            ui.ctx().request_repaint();
        }
    }

    fn page(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, pane: Pane) {
        let theme = draw.theme;
        let inset = if ui.ctx().content_rect().width() <= 760. {
            16.
        } else {
            24.
        };
        let width = (ui.available_width() - 2. * inset).clamp(0., 680.);
        let side = ((ui.available_width() - width) / 2.).max(inset);
        ui.horizontal_top(|ui| {
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.add_space(24.);
                ui.label(RichText::new(pane.title()).font(crate::theme::bold(20.)));
                ui.add_space(6.);
                ui.separator();
            });
        });
        let outer = ui.spacing().scroll.bar_outer_margin;
        ui.spacing_mut().scroll.bar_outer_margin = space::SM;
        egui::ScrollArea::vertical()
            .id_salt(("settings page", pane))
            .auto_shrink([false, false])
            .show_scroll(ui, theme, |ui| {
                ui.spacing_mut().scroll.bar_outer_margin = outer;
                ui.horizontal_top(|ui| {
                    ui.add_space(side);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        ui.add_space(10.);
                        let kept = pane.kept(!draw.state.is_remote(&self.env));
                        if !kept.is_empty() {
                            crate::forms::parts::note(ui, theme, kept);
                        }
                        if let Some(note) =
                            tsumugi_core::profiles::unshared_notice(&self.values.now)
                        {
                            crate::forms::parts::note(ui, theme, &note);
                        }
                        self.values.status(ui, theme);
                        let enabled = !pane.works() || values::writable(draw.state, &self.env);
                        ui.add_enabled_ui(enabled, |ui| {
                            crate::forms::parts::settings_groups(ui, theme, |ui| {
                                self.rows(ui, draw, pane)
                            })
                        });
                        ui.add_space(inset);
                    });
                });
            });
    }

    fn rows(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, pane: Pane) {
        let now = self.values.now.clone();
        let mut cx = Cx {
            draw: &mut *draw,
            env: &self.env,
            drafts: &mut self.drafts,
            changes: Vec::new(),
            // A profile's model may be any text its agent's --model takes.
            anything: pane == Pane::Agents,
        };
        match pane {
            Pane::General => {
                general::show(ui, &mut cx, &now);
                self.vault.show(ui, &mut cx);
            }
            Pane::Agents => self.agents.show(ui, &mut cx, &now),
            Pane::Programs => programs::show(ui, &mut cx, &now),
            Pane::Presets => presets::show(ui, &mut cx, &now),
            Pane::Suggestions => suggestions::show(ui, &mut cx, &now),
            Pane::Appearance => appearance::show(ui, &mut cx, &now),
            Pane::Window => window::show(ui, &mut cx, &now),
            Pane::Console => console::show(ui, &mut cx, &now, &mut self.console),
            Pane::Serving => self.served.get_or_insert_default().show(ui, &mut cx),
            Pane::Machines => self.machines.show(ui, &mut cx),
            Pane::Details => self.details.show(ui, &mut cx, &now),
            Pane::Keys => self.keys.show(ui, &mut cx),
            Pane::About => self.about.show(ui, &mut cx),
            Pane::Mcp => self.mcp.show(ui, &mut cx),
            Pane::Skills => self.skills.show(ui, &mut cx),
        }
        let changes = cx.changes;
        self.values.change(draw.state, &self.env, changes, draw.out);
    }
}

fn heading(ui: &mut Ui, draw: &Draw<'_>, text: &str) {
    ui.add_space(8.);
    ui.label(
        RichText::new(text)
            .size(11.)
            .color(draw.theme.var("--text-3")),
    );
    ui.add_space(2.);
}

/// The thin bar the window is moved by, with its close button; false once
/// that is pressed.
fn bar(ui: &mut Ui, draw: &mut Draw<'_>, title: &str) -> bool {
    let theme = draw.theme;
    let width = ui.available_width();
    let (rect, r) = ui.allocate_exact_size(vec2(width, height::LINE), Sense::click_and_drag());
    if r.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    ui.painter().text(
        rect.center().round(),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(12.),
        theme.var("--text-3"),
    );
    let line = (1., theme.var("--line"));
    ui.painter().hline(rect.x_range(), rect.bottom(), line);
    let cross = Rect::from_center_size(
        pos2(rect.right() - 16., rect.center().y),
        vec2(space::XXL, space::XXL),
    );
    let close = ui.interact(cross, ui.scope_id().with("close"), Sense::click());
    close.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close"));
    if close.hovered() {
        ui.painter()
            .rect_filled(cross, radius::SM, theme.var("--select"));
    }
    let at = Rect::from_center_size(cross.center().round(), vec2(12., 12.));
    draw.pictures.icon(ui, Icon::X, at, theme.quiet);
    !close.on_hover_text("Close").clicked()
}

/// Without the system's frame the window is sized by its edges here.
fn edges(ui: &mut Ui) {
    use egui::viewport::ResizeDirection as Way;
    let all = ui.ctx().content_rect();
    let wide = 4.;
    let sides = [
        (Way::West, all.with_max_x(all.left() + wide)),
        (Way::East, all.with_min_x(all.right() - wide)),
        (Way::South, all.with_min_y(all.bottom() - wide)),
    ];
    for (way, rect) in sides {
        let r = ui.interact(rect, ui.scope_id().with(("edge", way as u8)), Sense::drag());
        let icon = match way {
            Way::South => egui::CursorIcon::ResizeVertical,
            _ => egui::CursorIcon::ResizeHorizontal,
        };
        let r = r.on_hover_cursor(icon);
        if r.drag_started() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::BeginResize(way));
        }
    }
}
