//! What the details panel is made of: its tabs, each with the components it
//! holds, and its foot, filled with the components the subject can be given,
//! by their buttons or by dragging.
use super::widgets::Cx;
use crate::{
    forms::parts::{self, Weight, button, note, section},
    theme::Theme,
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

/// A button with an icon's job, named for assistive technology.
fn tool(ui: &mut Ui, theme: &Theme, label: &str, name: &str, enabled: bool) -> bool {
    let text = RichText::new(label).size(12.).color(theme.var("--text"));
    let response = ui.add_enabled(enabled, egui::Button::new(text).fill(theme.var("--raised")));
    let name = name.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
    response.on_hover_text(name).clicked()
}

fn icons(
    current: Option<Icon>,
    ui: &mut Ui,
    theme: &Theme,
    name: &str,
    none: &str,
) -> Option<Option<Icon>> {
    let mut picked = current;
    let every = Icon::ALL.iter().map(|i| (Some(*i), i.name().to_owned()));
    let options = std::iter::once((None, none.to_owned())).chain(every);
    parts::select(ui, theme, &mut false, name, &mut picked, options).then_some(picked)
}

impl Details {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_, '_>, now: &Settings) {
        let theme = cx.theme();
        let subject = self.subject;
        let surface = now.panel.surface(subject);
        let mut edits: Vec<Edit> = Vec::new();
        let mut restore = false;
        ui.horizontal_wrapped(|ui| {
            for (s, name, _) in SUBJECTS {
                if ui.selectable_label(s == subject, name).clicked() {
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
        note(
            ui,
            theme,
            &format!(
                "{when} Add components from the list to a tab or to the foot, which shows under every tab, or drag them there; drag one placed to move it. Its options say how it shows."
            ),
        );
        let tabs = surface.tabs.len();
        let shown = self.tab.min(tabs.saturating_sub(1));
        let Some(current) = surface.tabs.get(shown) else {
            return;
        };
        section(ui, theme, &format!("Tab {} of {tabs}", shown + 1));
        ui.horizontal_wrapped(|ui| {
            for (at, tab) in surface.tabs.iter().enumerate() {
                if ui.selectable_label(at == shown, &tab.title).clicked() {
                    (self.tab, self.chosen) = (at, None);
                }
            }
        });
        ui.horizontal(|ui| {
            if tool(ui, theme, "◀", "Move this tab left", shown > 0) {
                edits.push(Box::new(move |s| s.move_tab(shown, -1)));
                self.tab = shown.saturating_sub(1);
            }
            if tool(ui, theme, "▶", "Move this tab right", shown + 1 < tabs) {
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
                if let Some(icon) = icons(current.icon(), ui, theme, "Tab icon", none) {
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
            theme,
            Slot::Tab(shown),
            &current.components,
            shown,
            &mut edits,
        );
        section(ui, theme, "Foot · under every tab");
        self.area(ui, theme, Slot::Foot, &surface.foot, shown, &mut edits);
        self.options(ui, cx, &surface, shown, &mut edits);
        self.palette(ui, theme, &surface, shown, &mut edits);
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
        theme: &Theme,
        slot: Slot,
        placed: &[Placed],
        shown: usize,
        edits: &mut Vec<Edit>,
    ) {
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
            let row = ui.horizontal(|ui| {
                if p.beside {
                    ui.add_space(24.);
                }
                let id = egui::Id::unique(("details placed", format!("{slot:?}"), at));
                ui.dnd_drag_source(id, Drag::Placed(slot, at), |ui| {
                    let beside = if p.beside { " · beside" } else { "" };
                    ui.label(format!("⠿ {}{beside}", c.title()))
                        .on_hover_text(c.about());
                });
                let name = |what: &str| format!("{what} {}", c.title());
                if tool(ui, theme, "▲", &name("Move up"), at > 0) {
                    edits.push(put(Drag::Placed(slot, at), slot, at - 1));
                    self.chosen = Some((slot, at - 1));
                }
                if tool(ui, theme, "▼", &name("Move down"), at + 1 < placed.len()) {
                    edits.push(put(Drag::Placed(slot, at), slot, at + 2));
                    self.chosen = Some((slot, at + 1));
                }
                if tool(ui, theme, other_name, &name(other_name), true) {
                    edits.push(put(Drag::Placed(slot, at), other, usize::MAX));
                    self.chosen = None;
                }
                if tool(ui, theme, "Options", &name("Set how to show"), true) {
                    self.chosen = Some((slot, at));
                }
                if tool(ui, theme, "✕", &name("Take out"), true) {
                    edits.push(Box::new(move |s| s.remove(slot, at)));
                    self.chosen = None;
                }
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
        let end = ui.label(RichText::new(empty).size(12.).color(theme.var("--text-3")));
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
        note(ui, theme, c.about());
        ui.push_id((subject, format!("{slot:?}"), at, c.name()), |ui| {
            if c.is_button() {
                parts::row(ui, theme, "Colour", "", |ui| {
                    for tone in Tone::ALL.into_iter().rev() {
                        if ui
                            .selectable_label(p.tone() == tone, tone.title())
                            .clicked()
                        {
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
                    if let Some(icon) = icons(p.button_icon(), ui, theme, name, "No icon") {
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
                    let mut on = p.folded == Some(true);
                    if parts::switch(ui, theme, "Starts folded", &mut on) {
                        edits.push(of(slot, at, move |p| p.folded = on.then_some(true)));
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
        theme: &Theme,
        surface: &Surface,
        shown: usize,
        edits: &mut Vec<Edit>,
    ) {
        section(ui, theme, "Components");
        for kind in Kind::ALL.iter().copied() {
            let offered = Component::placeable(self.subject).filter(|c| c.kind() == kind);
            let offered: Vec<Component> = offered.collect();
            if offered.is_empty() {
                continue;
            }
            ui.add_space(6.);
            ui.label(RichText::new(kind.title()).font(crate::theme::bold(13.)));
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
                        ui.label("⠿").on_hover_text("Drag onto a tab or the foot");
                    });
                });
            }
        }
    }
}
