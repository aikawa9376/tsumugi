//! The bar that searches a live console, over the top right of its pane. The
//! pane keeps what was found; this has the text, and the keys while it is
//! written in.

use super::*;
use crate::{
    pictures::Pictures,
    theme::Theme,
    tokens::{radius, space},
};
use egui::{Align, Event, Key, Layout, Modifiers, Response, Sense, TextEdit};
use std::sync::Weak;
use tsumugi_core::icons::Icon;
use tsumugi_term::{Found, HitSpan, SearchQuery};

#[cfg(test)]
mod tests;

/// How long the text rests before it is looked for.
const TYPED: Duration = Duration::from_millis(120);
/// How often the output is searched again at most.
const CHANGED: Duration = Duration::from_millis(500);
const TOOL: f32 = 26.;
const WIDE: f32 = 400.;
const COUNT: f32 = 80.;
const SAID: f32 = 20.;

pub(super) fn field() -> egui::Id {
    egui::Id::unique("console search")
}

#[derive(Debug)]
pub(super) struct Bar {
    pub tab: Tab,
    query: SearchQuery,
    /// What the pane was last told, and which pane: one attached anew knows
    /// nothing of the search.
    asked: Option<SearchQuery>,
    pane: Weak<Pane>,
    due: Option<Instant>,
    /// The field takes the keys when it is next drawn, and has its text
    /// selected.
    focus: bool,
    select: bool,
    rect: Option<Rect>,
    held: bool,
    /// The rows of the pane under the bar.
    covered: u16,
}

/// What the keys and the pointer did with the bar.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Used {
    pub closed: bool,
    pub pressed: bool,
}

/// Which console is searched: the one that has the keys.
fn target(view: &ViewState) -> Option<Tab> {
    if view.floating.focused {
        tsumugi_core::floating::shown(view)
    } else {
        keys::target(view).cloned()
    }
}

fn has_keys(view: &ViewState, tab: &Tab) -> bool {
    tsumugi_core::overlay::holder(view).is_none()
        && (view.floating.focused || view.content.focus == Area::Console)
        && target(view).as_ref() == Some(tab)
}

fn count(found: &Found, text: &str) -> String {
    let more = if found.more { "+" } else { "" };
    match found.at {
        _ if text.is_empty() || found.error.is_some() || found.alternate => String::new(),
        Some(at) => format!("{at}/{}{more}", found.count),
        None if found.done => "No matches".into(),
        None => "…".into(),
    }
}

/// What to say under the field, and whether it is a failure.
fn said(found: &Found) -> Option<(&str, bool)> {
    if found.alternate {
        return Some(("This program keeps no scrollback to search", false));
    }
    found.error.as_deref().map(|why| (why, true))
}

impl Bar {
    fn new(tab: Tab) -> Self {
        Self {
            tab,
            query: SearchQuery {
                ignore_case: true,
                ..SearchQuery::default()
            },
            asked: None,
            pane: Weak::new(),
            due: None,
            focus: true,
            select: false,
            rect: None,
            held: false,
            covered: 0,
        }
    }

    pub fn typing(&self, ctx: &egui::Context) -> bool {
        self.focus || ctx.memory(|m| m.has_focus(field()))
    }

    /// Whether the pointer is over the bar rather than the console.
    pub fn under(&self, ui: &egui::Ui) -> bool {
        self.rect.is_some_and(|rect| {
            ui.input(|i| i.pointer.interact_pos())
                .is_some_and(|pos| rect.contains(pos))
        })
    }

    fn written(&self) -> bool {
        self.asked.as_ref() != Some(&self.query)
    }

    /// The keys that are the bar's own are taken out of `events`; the rest is
    /// the field's. Returns the steps to take through the matches, `true`
    /// towards the older ones.
    fn keys(&mut self, events: &mut Vec<Event>, now: Instant) -> (Used, Vec<bool>, bool) {
        let mut used = Used::default();
        let (mut steps, mut paste) = (Vec::new(), false);
        // The letter a key with Alt makes comes right after it.
        let mut letter = false;
        events.retain_mut(|event| {
            let after = std::mem::take(&mut letter);
            let (key, modifiers) = match event {
                Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    ..
                } => (*key, *modifiers),
                // What follows Escape was typed for no field.
                Event::Text(_) => return !after && !used.closed,
                Event::Paste(_) | Event::Ime(_) => return !used.closed,
                _ => return true,
            };
            if used.closed {
                return false;
            }
            match key {
                Key::Escape => used.closed = true,
                // The text is not looked for yet: what it finds first is next.
                Key::Enter if self.written() => self.due = Some(now),
                Key::Enter => steps.push(!modifiers.shift),
                // It would lead to a button, and the next key to the program.
                Key::Tab => {}
                Key::C | Key::R if modifiers.matches_exact(Modifiers::ALT) => {
                    letter = true;
                    self.turn(key == Key::R);
                    self.due = Some(now);
                }
                _ => match keys::clipboard(key, modifiers, false) {
                    Some(keys::Clipboard::Copy) => {
                        *event = Event::Copy;
                        return true;
                    }
                    Some(keys::Clipboard::Cut) => {
                        *event = Event::Cut;
                        return true;
                    }
                    Some(keys::Clipboard::Paste) => paste = true,
                    None => return true,
                },
            }
            false
        });
        (used, steps, paste)
    }

    fn turn(&mut self, regex: bool) {
        let what = if regex {
            &mut self.query.regex
        } else {
            &mut self.query.ignore_case
        };
        *what = !*what;
    }

    /// Searches when it is time to, and returns the matches in view.
    pub fn search(&mut self, ctx: &egui::Context, pane: &Arc<Pane>) -> Vec<HitSpan> {
        let now = Instant::now();
        if !self.pane.ptr_eq(&Arc::downgrade(pane)) {
            self.pane = Arc::downgrade(pane);
            self.asked = None;
            self.due = Some(now);
        } else if self.due.is_none() && pane.search_stale() {
            self.due = Some(now + CHANGED);
        }
        match self.due {
            Some(due) if due > now => ctx.request_repaint_after(due - now),
            Some(_) => {
                self.due = None;
                if self.written() {
                    pane.search(&self.query);
                    self.asked = Some(self.query.clone());
                } else {
                    pane.search_again();
                }
            }
            None => {}
        }
        pane.follow_search(self.covered);
        pane.search_hits()
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        cell: f32,
        pane: &Pane,
        theme: &Theme,
        pictures: &mut Pictures,
    ) -> Used {
        let found = pane.search_found();
        let said = said(&found);
        let high = TOOL + space::SM * 2.;
        let size = vec2(
            WIDE.min(rect.width()),
            high + if said.is_some() { SAID } else { 0. },
        );
        let bar = Rect::from_min_size(egui::pos2(rect.right() - size.x, rect.top()), size);
        self.rect = Some(bar);
        self.covered = (size.y / cell).ceil() as u16;
        let mut used = Used {
            closed: false,
            pressed: self.pressed(ui),
        };
        ui.painter().rect(
            bar,
            radius::MD,
            theme.var("--panel"),
            (1., theme.var("--line-strong")),
            egui::StrokeKind::Inside,
        );
        let row = Rect::from_min_size(bar.min, vec2(size.x, high)).shrink(space::SM);
        let mut line = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("console search")
                .max_rect(row)
                .layout(Layout::right_to_left(Align::Center)),
        );
        let ui = &mut line;
        ui.set_clip_rect(bar.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing = vec2(space::XS, 0.);
        let mut icon = |ui: &mut egui::Ui, icon, name| {
            let (r, slot, ink) = tool(ui, theme, None, name);
            pictures.icon(ui, icon, slot.shrink(5.), ink);
            r.on_hover_text(name).clicked()
        };
        used.closed = icon(ui, Icon::X, "Close (Escape)");
        if icon(ui, Icon::ChevronDown, "Newer match (Shift+Enter)") {
            self.step(pane, false);
        }
        if icon(ui, Icon::ChevronUp, "Older match (Enter)") {
            self.step(pane, true);
        }
        let (slot, _) = ui.allocate_exact_size(vec2(COUNT, TOOL), Sense::hover());
        ui.painter().text(
            slot.right_center() - vec2(space::SM, 0.),
            egui::Align2::RIGHT_CENTER,
            count(&found, &self.query.text),
            egui::FontId::proportional(11.),
            theme.var("--text-2"),
        );
        for (face, regex, name) in [
            (".*", true, "Regular expression (Alt+R)"),
            ("Aa", false, "Match case (Alt+C)"),
        ] {
            let on = if regex {
                self.query.regex
            } else {
                !self.query.ignore_case
            };
            let (r, slot, ink) = tool(ui, theme, Some(on), name);
            ui.painter().text(
                slot.center(),
                egui::Align2::CENTER_CENTER,
                face,
                egui::FontId::monospace(12.),
                ink,
            );
            if r.on_hover_text(name).clicked() {
                self.turn(regex);
                self.due = Some(Instant::now());
                ui.ctx().request_repaint();
            }
        }
        let typed = ui.add(
            TextEdit::singleline(&mut self.query.text)
                .id(field())
                .desired_width(ui.available_width().max(TOOL))
                .frame(
                    egui::Frame::NONE
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .fill(theme.var("--raised"))
                        .corner_radius(radius::SM),
                )
                .hint_text("Search the console"),
        );
        crate::a11y::field(&typed, "Search the console");
        if typed.changed() {
            self.due = Some(Instant::now() + TYPED);
            ui.ctx().request_repaint_after(TYPED);
        }
        if std::mem::take(&mut self.focus) || used.pressed {
            typed.request_focus();
        }
        if std::mem::take(&mut self.select) {
            select_all(ui.ctx(), &self.query.text);
        }
        if let Some((text, fails)) = said {
            let ink = theme.var(if fails { "--fail" } else { "--text-2" });
            let at = egui::pos2(row.left() + space::BASE, row.bottom());
            ui.painter().text(
                at,
                egui::Align2::LEFT_TOP,
                text,
                egui::FontId::proportional(11.),
                ink,
            );
        }
        used
    }

    fn step(&self, pane: &Pane, older: bool) {
        pane.search_step(older);
        pane.follow_search(self.covered);
    }

    /// Whether the pointer pressed the bar, or lets go of it: egui takes the
    /// focus from the field at either.
    fn pressed(&mut self, ui: &egui::Ui) -> bool {
        let (down, up) = ui.input(|i| (i.pointer.any_pressed(), i.pointer.any_released()));
        if down {
            self.held = self.under(ui);
        }
        let pressed = self.held && (down || up);
        self.held &= !up;
        pressed
    }
}

/// A quiet button of the bar, with where its face goes and in what colour.
fn tool(
    ui: &mut egui::Ui,
    theme: &Theme,
    on: Option<bool>,
    name: &str,
) -> (Response, Rect, egui::Color32) {
    let (slot, r) = ui.allocate_exact_size(vec2(TOOL, TOOL), Sense::click());
    match on {
        Some(on) => crate::a11y::toggle(&r, on, name),
        None => crate::a11y::button(&r, name),
    }
    let hot = r.hovered() || r.has_focus();
    let on = on == Some(true);
    if on || hot {
        let ground = theme.var(if on { "--accent-tint" } else { "--select" });
        ui.painter().rect_filled(slot, radius::MD, ground);
    }
    let ink = match (on, hot) {
        (true, _) => "--accent",
        (_, true) => "--text",
        _ => "--text-2",
    };
    (r, slot, theme.var(ink))
}

fn select_all(ctx: &egui::Context, text: &str) {
    use egui::text::{CCursor, CCursorRange};
    let mut state = TextEdit::load_state(ctx, field()).unwrap_or_default();
    let all = CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()));
    state.cursor.set_char_range(Some(all));
    state.store(ctx, field());
}

impl Store {
    /// Puts the bar away. The view stays where it is.
    pub(super) fn end_search(&mut self) {
        let Some(bar) = self.search.take() else {
            return;
        };
        if let Some(pane) = bar.pane.upgrade() {
            pane.end_search();
        }
        if let Some(s) = &self.context {
            s.ctx.memory_mut(|m| m.surrender_focus(field()));
            s.ctx.request_repaint();
        }
    }
}

impl Hub {
    /// Opens the bar over the console that has the keys, or takes them back
    /// to it.
    pub(crate) fn search(&self, view: &ViewState) -> Option<Msg> {
        let tab = target(view)?;
        let mut store = self.0.borrow_mut();
        let e = store.entries.get_mut(&tab)?;
        e.pane.as_ref().filter(|p| !p.exited())?;
        #[cfg(unix)]
        if e.editor.is_some() {
            return Some(Msg::Notice("Neovim searches its own text, with /.".into()));
        }
        e.reader = None;
        e.compose(String::new(), None);
        store.hints = None;
        if let Some(bar) = store.search.as_mut().filter(|bar| bar.tab == tab) {
            bar.focus = true;
            bar.select = true;
        } else {
            store.end_search();
            store.search = Some(Bar::new(tab));
        }
        if let Some(s) = &store.context {
            s.ctx.request_repaint();
        }
        None
    }

    /// Gives the keys to the field while it is written in, and none of them
    /// to anything else: whether it is.
    pub(crate) fn search_events(
        &self,
        ctx: &egui::Context,
        view: &ViewState,
        events: &mut Vec<Event>,
    ) -> bool {
        let mut store = self.0.borrow_mut();
        let Some(bar) = store.search.as_mut().filter(|bar| bar.typing(ctx)) else {
            return false;
        };
        if !has_keys(view, &bar.tab) {
            bar.focus = false;
            ctx.memory_mut(|m| m.surrender_focus(field()));
            return false;
        }
        // Opened since the last frame, the field is not drawn yet.
        ctx.memory_mut(|m| m.request_focus(field()));
        let (used, steps, paste) = bar.keys(events, Instant::now());
        if paste {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
        if let Some(pane) = bar.pane.upgrade() {
            for older in steps {
                pane.search_step(older);
            }
        }
        if used.closed {
            store.end_search();
            ctx.memory_mut(|m| m.surrender_focus(field()));
        }
        true
    }
}
