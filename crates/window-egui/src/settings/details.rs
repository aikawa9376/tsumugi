//! What the details panel is made of: its tabs, each with the components it
//! holds, and its foot, filled with the components the subject can be given,
//! by their buttons or by dragging.
use super::widgets::Cx;
use crate::{
    forms::parts::{self, Weight, button, note, section},
    theme::Theme,
    tokens::{height, radius, space},
};
use eframe::egui::{self, RichText, Ui};
use tsumugi_core::{
    details::{Component, DetailsLayout, Kind, Placed, Slot, Subject, Surface, Tone},
    icons::Icon,
    settings::Settings,
};
use tsumugi_window_shared::panel::SUBJECTS;

/// What is being dragged: a component taken from the list, or one placed.
#[derive(Clone, Copy)]
enum Drag {
    New(Component),
    Placed(Slot, usize),
}

/// An edit of the surface of the subject the page is on.
type Edit = Box<dyn FnOnce(&mut Surface)>;

pub struct Details {
    subject: Subject,
    tab: usize,
    /// The placed component whose options show.
    chosen: Option<(Slot, usize)>,
}

impl Default for Details {
    fn default() -> Self {
        Self {
            subject: Subject::Session,
            tab: 0,
            chosen: None,
        }
    }
}

/// Puts `drag` in `slot` before what is at `at`.
fn put(drag: Drag, slot: Slot, at: usize) -> Edit {
    Box::new(move |s| match drag {
        Drag::New(component) => s.insert(slot, at, component),
        Drag::Placed(from, i) => s.carry(from, i, slot, at),
    })
}

/// Where `drag` ends up when put in `slot` before what is at `at`.
fn lands(drag: Drag, slot: Slot, at: usize) -> usize {
    match drag {
        Drag::Placed(from, i) if from == slot && at > i => at - 1,
        _ => at,
    }
}

fn handle(ui: &mut Ui, cx: &mut Cx<'_, '_>) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::Vec2::splat(space::XL), egui::Sense::hover());
    let ink = cx.theme().var("--text-3");
    cx.draw.pictures.icon(ui, Icon::Dots, rect, ink);
    r
}

/// A button with an icon's job, named for assistive technology.
fn tool(ui: &mut Ui, theme: &Theme, label: &str, name: &str, enabled: bool) -> bool {
    let response = parts::compact(ui, theme, label, enabled);
    let name = name.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
    response.on_hover_text(name).clicked()
}

fn filtered(query: &str) -> impl Iterator<Item = Icon> {
    let query = query.trim().to_ascii_lowercase();
    Icon::ALL
        .iter()
        .copied()
        .filter(move |i| i.name().to_ascii_lowercase().contains(&query))
}

fn glyph(
    ui: &mut Ui,
    cx: &mut Cx<'_, '_>,
    icon: Icon,
    name: &str,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(28., 28.), egui::Sense::click());
    if selected || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(
            rect,
            4.,
            cx.theme().var(if selected {
                "--accent-tint"
            } else {
                "--select"
            }),
        );
    }
    crate::a11y::toggle(&response, selected, name);
    if ui.is_rect_visible(response.rect) {
        let ink = cx.theme().var("--text");
        cx.draw.pictures.icon(ui, icon, rect.shrink(6.), ink);
    }
    response.on_hover_text(name)
}

fn icons(
    current: Option<Icon>,
    ui: &mut Ui,
    cx: &mut Cx<'_, '_>,
    name: &str,
    none: &str,
) -> Option<Option<Icon>> {
    let response = match current {
        Some(icon) => glyph(ui, cx, icon, name, false),
        None => {
            let r = parts::compact(ui, cx.theme(), "– ▾", true);
            crate::a11y::button(&r, name);
            r.on_hover_text(name)
        }
    };
    let id = response.id.with("filter");
    let mut picked = None;
    egui::Popup::from_toggle_button_response(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(292.)
        .show(|ui| {
            ui.vertical(|ui| {
                let mut query = if response.clicked() {
                    String::new()
                } else {
                    ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default()
                };
                let label = "Filter icons by name";
                let field = ui.add(egui::TextEdit::singleline(&mut query).hint_text(label));
                crate::a11y::field(&field, label);
                if response.clicked() {
                    field.request_focus();
                }
                if parts::option(ui, cx.theme(), current.is_none(), none).clicked() {
                    picked = Some(None);
                }
                egui::ScrollArea::vertical()
                    .max_height(224.)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
                            for icon in filtered(&query) {
                                if glyph(ui, cx, icon, icon.name(), current == Some(icon)).clicked()
                                {
                                    picked = Some(Some(icon));
                                }
                            }
                        });
                    });
                ui.data_mut(|d| d.insert_temp(id, query));
                if picked.is_some() {
                    ui.close();
                }
            });
        });
    picked
}

fn preview_rows(placed: &[Placed]) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    let mut start = 0;
    (1..=placed.len()).filter_map(move |end| {
        if end < placed.len() && placed[end].beside {
            return None;
        }
        Some(std::mem::replace(&mut start, end)..end)
    })
}

fn sample(c: Component) -> &'static str {
    use Component::*;
    match c {
        Session => "fix-login-timeout · Claude Code",
        Readiness => "Ready for review",
        Change | Log => "fix: retry the login on timeout",
        Timeline | TurnSnapshots => "Last input · 2 min ago",
        Running | Processes | HostProcesses => "PID 48213 · cargo test -p auth",
        Project => "Shop · Active",
        ProjectSessions | Sessions => "review-login-retry · docs-timeout",
        ProjectTasks => "Checkout · waiting",
        ProjectRepositories => "shop · main · dirty",
        ProjectBots | Bot => "Planner · chatting",
        ProjectReports => "Morning brief · 2h ago",
        BotSetup => "Claude · high",
        BotFiles => "SOUL.md · MEMORY.md",
        BotConnectors => "Slack · enabled",
        BotSchedules | Schedules => "Morning brief · daily",
        Ports => "localhost:3000 · node",
        About => "work · Claude Code",
        Messages => "2 messages · reviewer",
        Subagents => "1 running · 1 done",
        Artifacts => "Login retry plan",
        Images => "docs/login-flow.png · 1280 × 720",
        Links => "docs.rs · www.rfc-editor.org",
        Pinned | Files => "login.rs · retry.rs · README.md",
        Changes | GithubFiles => "login.rs    +24  −8",
        Prompts => "Add a test for the second timeout",
        History => "Retry the login once",
        Context | SessionLimit | WeekLimit | ModelLimits => "▰▰▰▱▱  60%",
        Cpu | Gpu | Memory | Storage => "▰▰▱▱▱  40%",
        Environment => "Work · connected",
        EnvironmentWaiting => "Review · waiting",
        Profiles => "Claude Code · Codex",
        Github => "#42 · Retry the login",
        GithubConversation => "Reviewer · Looks good",
        GithubChecks => "Tests · passed",
        _ => "",
    }
}

fn specimen(
    ui: &mut Ui,
    cx: &mut Cx<'_, '_>,
    p: &Placed,
    width: f32,
    selected: bool,
) -> egui::Response {
    let theme = cx.theme();
    let c = p.component;
    let folded = p.starts_folded();
    let example = if folded { "" } else { sample(c) };
    let height = if example.is_empty() { 30. } else { 50. };
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click_and_drag());
    let mut name = p.label();
    if folded {
        name.insert_str(0, "▸ ");
    }
    crate::a11y::toggle(&response, selected, &name);
    if ui.is_rect_visible(rect) {
        let ink = match p.tone() {
            Tone::Plain => theme.var("--text"),
            Tone::Primary => theme.accent,
            Tone::Danger => theme.tone(tsumugi_core::standing::Tone::Error),
        };
        let paint = ui.painter();
        paint.rect_filled(rect, 4., theme.var("--raised"));
        if selected || response.hovered() {
            paint.rect_stroke(rect, 4., (1., theme.accent), egui::StrokeKind::Inside);
        }
        let mut at = rect.min + egui::vec2(8., 7.);
        let icon = if c.is_button() {
            p.button_icon()
        } else {
            Some(c.icon())
        };
        if let Some(icon) = icon {
            cx.draw.pictures.icon(
                ui,
                icon,
                egui::Rect::from_min_size(at, egui::vec2(16., 16.)),
                ink,
            );
            at.x += 22.;
        }
        if !p.icon_only || icon.is_none() {
            let title = crate::theme::line(
                paint,
                &name,
                crate::theme::bold(13.),
                ink,
                rect.right() - at.x - 6.,
            );
            paint.galley(at, title, ink);
        }
        if !example.is_empty() {
            let line = crate::theme::line(
                paint,
                example,
                egui::FontId::proportional(12.),
                theme.quiet,
                width - 16.,
            );
            paint.galley(rect.min + egui::vec2(8., 27.), line, theme.quiet);
        }
    }
    response.on_hover_text(name)
}

impl Details {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_, '_>, now: &Settings) {
        let theme = cx.theme();
        let subject = self.subject;
        let surface = now.panel.surface(subject);
        let mut edits: Vec<Edit> = Vec::new();
        parts::unboxed(ui, theme, |ui| {
            let mut restore = false;
            ui.horizontal_wrapped(|ui| {
                for (s, name, _) in SUBJECTS {
                    if crate::forms::parts::option(ui, theme, s == subject, name).clicked() {
                        (self.subject, self.tab, self.chosen) = (s, 0, None);
                    }
                }
                restore = button(ui, theme, Weight::Plain, "Restore", true);
            });
            if restore {
                let shipped = DetailsLayout::default().surface(subject);
                edits.push(Box::new(move |s| *s = shipped));
                (self.tab, self.chosen) = (0, None);
            }
            let when = SUBJECTS.iter().find(|(s, ..)| *s == subject);
            let when = when.map_or("", |(.., when)| when);
            ui.add_space(space::SM);
            note(
                ui,
                theme,
                &format!(
                    "{when} Add components from the list to a tab or to the foot, which shows under every tab, or drag them there; drag one placed to move it. Drop on the right half to place beside. Click a preview to edit its options."
                ),
            );
        });
        let tabs = surface.tabs.len();
        let shown = self.tab.min(tabs.saturating_sub(1));
        let Some(current) = surface.tabs.get(shown) else {
            return;
        };
        section(ui, theme, &format!("Tab {} of {tabs}", shown + 1));
        parts::card_item(ui, theme, |ui| {
            egui::Frame::new()
                .fill(theme.var("--side"))
                .stroke((1., theme.var("--divider")))
                .corner_radius(radius::MD)
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        for (at, tab) in surface.tabs.iter().enumerate() {
                            let r = match tab.icon() {
                                Some(icon) => glyph(ui, cx, icon, &tab.title, at == shown),
                                None => {
                                    crate::forms::parts::option(ui, theme, at == shown, &tab.title)
                                }
                            };
                            if r.clicked() || r.dnd_hover_payload::<Drag>().is_some() {
                                (self.tab, self.chosen) = (at, None);
                            }
                            if let Some(drag) = r.dnd_release_payload::<Drag>() {
                                edits.push(put(*drag, Slot::Tab(at), tab.components.len()));
                            }
                        }
                    });
                    for (slot, placed) in [
                        (Slot::Tab(shown), &current.components),
                        (Slot::Foot, &surface.foot),
                    ] {
                        if slot == Slot::Foot {
                            ui.separator();
                            let name = RichText::new("Foot · under every tab").size(12.);
                            ui.label(name.color(theme.var("--text-3")));
                        }
                        for row in preview_rows(placed) {
                            ui.horizontal(|ui| {
                                let count = row.len() as f32;
                                let width = ((ui.available_width()
                                    - (count - 1.) * ui.spacing().item_spacing.x)
                                    / count)
                                    .floor()
                                    .max(1.);
                                for at in row {
                                    let r = specimen(
                                        ui,
                                        cx,
                                        &placed[at],
                                        width,
                                        self.chosen == Some((slot, at)),
                                    );
                                    if r.clicked() {
                                        self.chosen = Some((slot, at));
                                    }
                                    r.dnd_set_drag_payload(Drag::Placed(slot, at));
                                    if let Some(drag) = r.dnd_release_payload::<Drag>() {
                                        let beside = ui.input(|i| {
                                            i.pointer
                                                .latest_pos()
                                                .is_some_and(|pos| pos.x > r.rect.center().x)
                                        });
                                        let dest = at + usize::from(beside);
                                        let index = lands(*drag, slot, dest);
                                        edits.push(put(*drag, slot, dest));
                                        if beside {
                                            edits.push(Box::new(move |s| {
                                                s.set_beside(slot, index, true)
                                            }));
                                        }
                                        self.chosen = Some((slot, index));
                                    }
                                }
                            });
                        }
                        if placed.is_empty() {
                            let r = ui.label(if slot == Slot::Foot {
                                "Drop here to fill the foot"
                            } else {
                                "Drop here to fill the tab"
                            });
                            if let Some(drag) = r.dnd_release_payload::<Drag>() {
                                edits.push(put(*drag, slot, 0));
                                self.chosen = Some((slot, 0));
                            }
                        }
                    }
                });
        });
        parts::card_item_compact(ui, theme, |ui| {
            ui.horizontal(|ui| {
                if parts::compact_icon(
                    ui,
                    cx.draw,
                    Icon::ChevronLeft,
                    "Move this tab left",
                    shown > 0,
                ) {
                    edits.push(Box::new(move |s| s.move_tab(shown, -1)));
                    self.tab = shown.saturating_sub(1);
                }
                if parts::compact_icon(
                    ui,
                    cx.draw,
                    Icon::ChevronRight,
                    "Move this tab right",
                    shown + 1 < tabs,
                ) {
                    edits.push(Box::new(move |s| s.move_tab(shown, 1)));
                    self.tab = shown + 1;
                }
                if tool(ui, theme, "Remove tab", "Remove this tab", tabs > 1) {
                    edits.push(Box::new(move |s| s.remove_tab(shown)));
                    (self.tab, self.chosen) = (shown.saturating_sub(1), None);
                }
                if tool(ui, theme, "Add tab", "Add a tab after the others", true) {
                    edits.push(Box::new(|s| s.add_tab("New tab")));
                    (self.tab, self.chosen) = (tabs, None);
                }
            });
        });
        ui.push_id((subject, shown), |ui| {
            parts::row(ui, theme, "Name of the tab", "", |ui| {
                let title = &current.title;
                cx.input(ui, "Name of the tab", title, 1, "", 220., move |s, text| {
                    let mut surface = s.panel.surface(subject);
                    if let Some(tab) = surface.tabs.get_mut(shown) {
                        tab.title = text.to_owned();
                    }
                    s.panel.set(subject, surface);
                });
            });
            parts::row(ui, theme, "Icon of the tab", "", |ui| {
                let none = "No icon: the tab shows its name";
                if let Some(icon) = icons(current.icon(), ui, cx, "Tab icon", none) {
                    edits.push(Box::new(move |s| {
                        if let Some(tab) = s.tabs.get_mut(shown) {
                            tab.icon = icon.map(|i| i.name().to_owned());
                        }
                    }));
                }
            });
        });
        self.area(
            ui,
            cx,
            Slot::Tab(shown),
            &current.components,
            shown,
            &mut edits,
        );
        section(ui, theme, "Foot · under every tab");
        self.area(ui, cx, Slot::Foot, &surface.foot, shown, &mut edits);
        self.options(ui, cx, &surface, shown, &mut edits);
        self.palette(ui, cx, &surface, shown, &mut edits);
        if !edits.is_empty() {
            cx.changes.push(Box::new(move |s| {
                let mut surface = s.panel.surface(subject);
                for edit in edits {
                    edit(&mut surface);
                }
                s.panel.set(subject, surface);
            }));
        }
    }

    /// A tab's body or the foot: the components `slot` places.
    fn area(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx<'_, '_>,
        slot: Slot,
        placed: &[Placed],
        shown: usize,
        edits: &mut Vec<Edit>,
    ) {
        let theme = cx.theme();
        let other = match slot {
            Slot::Tab(_) => Slot::Foot,
            Slot::Foot => Slot::Tab(shown),
        };
        let other_name = match other {
            Slot::Foot => "To foot",
            Slot::Tab(_) => "To tab",
        };
        for (at, p) in placed.iter().enumerate() {
            let c = p.component;
            let row = parts::card_item_compact(ui, theme, |ui| {
                let size = egui::vec2(ui.available_width(), height::COMPACT);
                ui.allocate_ui_with_layout(
                    size,
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let name = |what: &str| format!("{what} {}", c.title());
                        if parts::compact_icon(ui, cx.draw, Icon::X, &name("Take out"), true) {
                            edits.push(Box::new(move |s| s.remove(slot, at)));
                            self.chosen = None;
                        }
                        if tool(ui, theme, "Options", &name("Set how to show"), true) {
                            self.chosen = Some((slot, at));
                        }
                        if tool(ui, theme, other_name, &name(other_name), true) {
                            edits.push(put(Drag::Placed(slot, at), other, usize::MAX));
                            self.chosen = None;
                        }
                        if parts::compact_icon(
                            ui,
                            cx.draw,
                            Icon::ChevronDown,
                            &name("Move down"),
                            at + 1 < placed.len(),
                        ) {
                            edits.push(put(Drag::Placed(slot, at), slot, at + 2));
                            self.chosen = Some((slot, at + 1));
                        }
                        if parts::compact_icon(
                            ui,
                            cx.draw,
                            Icon::ChevronUp,
                            &name("Move up"),
                            at > 0,
                        ) {
                            edits.push(put(Drag::Placed(slot, at), slot, at - 1));
                            self.chosen = Some((slot, at - 1));
                        }

                        let remaining = egui::vec2(ui.available_width(), height::COMPACT);
                        ui.allocate_ui_with_layout(
                            remaining,
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                if p.beside {
                                    ui.add_space(space::XXL);
                                }
                                let id =
                                    egui::Id::unique(("details placed", format!("{slot:?}"), at));
                                ui.dnd_drag_source(id, Drag::Placed(slot, at), |ui| {
                                    let beside = if p.beside { " · beside" } else { "" };
                                    handle(ui, cx);
                                    ui.add(
                                        egui::Label::new(format!("{}{beside}", c.title()))
                                            .truncate(),
                                    )
                                    .on_hover_text(c.about());
                                });
                            },
                        );
                    },
                );
            });
            if let Some(drag) = row.response.dnd_release_payload::<Drag>() {
                edits.push(put(*drag, slot, at));
                self.chosen = Some((slot, lands(*drag, slot, at)));
            }
        }
        let empty = match (placed.is_empty(), slot) {
            (false, _) => "Drop here to put it last",
            (true, Slot::Foot) => "Nothing under the tabs. Drop components here.",
            (true, Slot::Tab(_)) => "This tab is empty. Drop components here.",
        };
        let end = parts::card_item_compact(ui, theme, |ui| {
            note(ui, theme, empty);
        })
        .response;
        if let Some(drag) = end.dnd_release_payload::<Drag>() {
            edits.push(put(*drag, slot, placed.len()));
            self.chosen = Some((slot, lands(*drag, slot, placed.len())));
        }
    }

    /// How the component chosen shows where it is placed.
    fn options(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx<'_, '_>,
        surface: &Surface,
        shown: usize,
        edits: &mut Vec<Edit>,
    ) {
        let theme = cx.theme();
        let subject = self.subject;
        // A choice of the shown tab's, or of the foot; another tab's is gone.
        let chosen = self
            .chosen
            .filter(|(slot, _)| *slot == Slot::Foot || *slot == Slot::Tab(shown));
        let Some((slot, at)) = chosen else {
            return;
        };
        let Some(p) = surface.components(slot).and_then(|l| l.get(at)) else {
            return;
        };
        let c = p.component;
        /// An edit of the component at `at` of `slot`.
        fn of(slot: Slot, at: usize, f: impl FnOnce(&mut Placed) + 'static) -> Edit {
            Box::new(move |s| {
                if let Some(p) = s.components_mut(slot).and_then(|l| l.get_mut(at)) {
                    f(p);
                }
            })
        }
        /// The same, of what a field holds once it is left.
        fn typed(
            subject: Subject,
            slot: Slot,
            at: usize,
            set: impl Fn(&mut Placed, &str) + 'static,
        ) -> impl Fn(&mut Settings, &str) + 'static {
            move |settings, text| {
                let mut surface = settings.panel.surface(subject);
                if let Some(p) = surface.components_mut(slot).and_then(|l| l.get_mut(at)) {
                    set(p, text);
                }
                settings.panel.set(subject, surface);
            }
        }
        let written = |text: &str| {
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_owned())
        };
        section(ui, theme, c.title());
        parts::card_note(ui, theme, c.about());
        ui.push_id((subject, format!("{slot:?}"), at, c.name()), |ui| {
            if c.is_button() {
                parts::row(ui, theme, "Colour", "", |ui| {
                    for tone in Tone::ALL.into_iter().rev() {
                        if parts::option(ui, theme, p.tone() == tone, tone.title()).clicked() {
                            edits.push(of(slot, at, move |p| p.tone = Some(tone)));
                        }
                    }
                });
                parts::row(ui, theme, "Label", "", |ui| {
                    let now = p.title.clone().unwrap_or_default();
                    let set = typed(subject, slot, at, move |p, text| p.title = written(text));
                    cx.input(ui, "The button's label", &now, 1, c.label(), 220., set);
                });
                parts::row(ui, theme, "Icon", "", |ui| {
                    let name = "The button's icon";
                    if let Some(icon) = icons(p.button_icon(), ui, cx, name, "No icon") {
                        let icon = icon.map_or_else(String::new, |i| i.name().to_owned());
                        edits.push(of(slot, at, |p| p.icon = Some(icon)));
                    }
                });
                parts::row(ui, theme, "Icon only", "", |ui| {
                    let mut on = p.icon_only;
                    if parts::switch(ui, theme, "Icon only", &mut on) {
                        edits.push(of(slot, at, move |p| p.icon_only = on));
                    }
                });
            }
            if c == Component::Section {
                parts::row(ui, theme, "Says", "", |ui| {
                    let now = p.title.clone().unwrap_or_default();
                    let set = typed(subject, slot, at, move |p, text| p.title = written(text));
                    cx.input(ui, "What the heading says", &now, 1, "", 220., set);
                });
            }
            if c.folds() {
                parts::row(ui, theme, "Starts folded", "", |ui| {
                    let mut on = p.starts_folded();
                    if parts::switch(ui, theme, "Starts folded", &mut on) {
                        edits.push(of(slot, at, move |p| p.set_starts_folded(on)));
                    }
                });
            }
            if c.pages() {
                let label = if c == Component::Timeline {
                    "Trees before Show all"
                } else {
                    "Rows before Show all"
                };
                parts::row(ui, theme, label, "", |ui| {
                    let now = p.shown.map(|n| n.to_string()).unwrap_or_default();
                    let set = typed(subject, slot, at, |p, text| {
                        p.shown = text.trim().parse().ok().filter(|n| *n > 0);
                    });
                    cx.input(ui, label, &now, 1, "", 80., set);
                });
            }
            if at > 0 {
                let label = "Beside the one before it";
                parts::row(ui, theme, label, "", |ui| {
                    let mut on = p.beside;
                    if parts::switch(ui, theme, label, &mut on) {
                        edits.push(Box::new(move |s| s.set_beside(slot, at, on)));
                    }
                });
            }
        });
    }

    /// The components the subject can be given.
    fn palette(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx<'_, '_>,
        surface: &Surface,
        shown: usize,
        edits: &mut Vec<Edit>,
    ) {
        let theme = cx.theme();
        section(ui, theme, "Components");
        for kind in Kind::ALL.iter().copied() {
            let offered = Component::placeable(self.subject)
                .filter(|c| *c != Component::About && c.kind() == kind);
            let offered: Vec<Component> = offered.collect();
            if offered.is_empty() {
                continue;
            }
            parts::subsection(ui, theme, kind.title(), None);
            for c in offered {
                let placed = surface.placed().any(|p| p.component == c);
                let mark = if placed { " · already placed" } else { "" };
                let name = format!("{}{mark}", c.title());
                parts::row(ui, theme, &name, c.about(), |ui| {
                    let foot = format!("Add {} to the foot", c.title());
                    if tool(ui, theme, "To foot", &foot, true) {
                        edits.push(put(Drag::New(c), Slot::Foot, usize::MAX));
                    }
                    let tab = format!("Add {} to the tab", c.title());
                    if tool(ui, theme, "To tab", &tab, true) {
                        edits.push(put(Drag::New(c), Slot::Tab(shown), usize::MAX));
                    }
                    let id = egui::Id::unique(("details palette", c.name()));
                    ui.dnd_drag_source(id, Drag::New(c), |ui| {
                        handle(ui, cx).on_hover_text("Drag onto a tab or the foot");
                    });
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_groups_neighbours_and_keeps_the_first_component() {
        let mut placed = vec![Placed::new(Component::Section); 4];
        placed[0].beside = true;
        placed[1].beside = true;
        placed[3].beside = true;
        assert_eq!(preview_rows(&placed).collect::<Vec<_>>(), [0..2, 2..4]);
        assert!(preview_rows(&[]).next().is_none());
    }

    #[test]
    fn icon_filter_ignores_case_and_surrounding_spaces() {
        assert!(filtered("  tErMinAl ").any(|i| i == Icon::Terminal));
        assert_eq!(filtered("").count(), Icon::ALL.len());
    }
}
