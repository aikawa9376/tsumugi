mod demo;
mod dim;
mod floating;
mod foreground;
pub use demo::Demo;
pub(crate) use floating::{panel, start_floating, started};
pub(crate) use keys::input as floating_input;
pub(crate) mod gpu;
mod grid;
mod hints;
mod keys;
mod links;
mod media;
mod mouse;
#[cfg(unix)]
mod nvim;
mod reader;
mod scrollbar;
mod search;
mod selection;
mod shell;
mod signals;
mod start;
#[cfg(test)]
mod tests;
mod trail;
mod wake;
use crate::{client::State, pane_router};
use eframe::{
    egui::{self, Rect, vec2},
    egui_wgpu::RenderState,
};
pub use keys::{key, shortcuts};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use tokio::runtime::Handle;
use tsumugi_core::{
    content::{self, Area, Tab, WindowId},
    effect::Effect,
    msg::Msg,
    state::ViewState,
};
use tsumugi_model::EnvironmentId;
use tsumugi_term::{Daemon, Palette, Pane, Screen, Size};

#[derive(Default, Clone)]
pub struct Hub(Rc<RefCell<Store>>);
type Checks = (
    tokio::sync::watch::Sender<Option<(EnvironmentId, String, tsumugi_model::Agent)>>,
    Arc<std::sync::Mutex<tsumugi_window_shared::link::Links<tsumugi_window_shared::link::Link>>>,
);
#[derive(Default)]
struct Store {
    foreground: foreground::Watch,
    hints: Option<hints::Mode>,
    search: Option<search::Bar>,
    wakes: HashMap<Tab, wake::Wake>,
    frames: u64,
    checks: Option<Checks>,
    active: Option<Tab>,
    live: BTreeSet<(EnvironmentId, String)>,
    typed: std::collections::BTreeMap<EnvironmentId, std::collections::BTreeMap<u128, u64>>,
    positions: HashMap<Tab, (u32, u32)>,
    pending: Vec<start::Pending>,
    batches: Vec<start::Batch>,
    input_errors: Vec<mpsc::Receiver<String>>,
    shell: Option<shell::Pending>,
    ready: HashMap<Tab, start::Ready>,
    /// Started, and held by the host until this window has told them the colours.
    held: std::collections::HashSet<Tab>,
    context: Option<Services>,
    entries: HashMap<Tab, Entry>,
}
struct Services {
    links: tsumugi_window_shared::link::Links<tsumugi_window_shared::link::Link>,
    gpu: RenderState,
    ctx: egui::Context,
    runtime: Handle,
    palette: Palette,
}
impl Services {
    fn link(&self, env: &EnvironmentId) -> Option<&tsumugi_window_shared::link::Link> {
        self.links.get(env)
    }
    fn daemon(&self, env: &EnvironmentId) -> Option<Daemon> {
        self.link(env)
            .map(tsumugi_window_shared::link::Link::daemon)
    }
}
struct Entry {
    signals: signals::Watch,
    visible: Arc<AtomicBool>,
    seen: bool,
    output: Arc<AtomicBool>,
    attached: mpsc::Receiver<Result<Arc<Pane>, String>>,
    pane: Option<Arc<Pane>>,
    error: Option<String>,
    retry: Instant,
    display: gpu::Display,
    images: media::Images,
    palette: Palette,
    reader: Option<reader::Reader>,
    #[cfg(unix)]
    editor: Option<nvim::Editor>,
    #[cfg(unix)]
    reconnect: Option<Instant>,
    hover: links::Hover,
    mouse: mouse::Pointer,
    selection: Option<selection::Mark>,
    scroll: f32,
    bar: scrollbar::Bar,
    preedit: String,
    preedit_cursor: Option<(usize, usize)>,
}
fn number(tab: &Tab) -> Option<u128> {
    match tab {
        Tab::Session(_, s) => tsumugi_model::daemon::id_of(s),
        Tab::Terminal(_, id) => Some(*id),
        _ => None,
    }
}
impl Hub {
    /// The conversation may be open without ever mounting its console.
    pub fn prompt_key(&self, tab: &Tab, key: &tsumugi_model::Key) -> bool {
        if let Some(pane) = self.live(tab) {
            return pane.key(key);
        }
        self.enter(tab, vec![tsumugi_term::Input::Key(key.clone())])
    }
    /// Types what the host asks into the program of `tab`, shown or not.
    pub fn type_into(&self, tab: &Tab, typing: Vec<tsumugi_protocol::Typing>) -> bool {
        use tsumugi_protocol::Typing;
        use tsumugi_term::Input;
        let steps = typing.into_iter().map(|step| match step {
            Typing::Text { text } => Input::Text(text),
            Typing::Paste { text } => Input::Paste(text),
            Typing::Key { name } => Input::Key(tsumugi_model::Key::new(&name)),
            Typing::Pause { ms } => Input::Pause(Duration::from_millis(ms)),
        });
        self.enter(tab, steps.collect())
    }
    /// Through the daemon, in order, without a pane of its own.
    fn enter(&self, tab: &Tab, steps: Vec<tsumugi_term::Input>) -> bool {
        let mut store = self.0.borrow_mut();
        let (Some(id), Some(s)) = (number(tab), &store.context) else {
            return false;
        };
        let Some(daemon) = s.daemon(tab.environment()) else {
            return false;
        };
        let (tx, rx) = mpsc::channel();
        let ctx = s.ctx.clone();
        s.runtime.spawn(async move {
            if let Err(e) = daemon.input(id, &steps).await {
                let _ = tx.send(e.to_string());
                ctx.request_repaint();
            }
        });
        store.input_errors.push(rx);
        true
    }
    pub fn close(&self, tab: &Tab) {
        let mut store = self.0.borrow_mut();
        store.ready.remove(tab);
        store.entries.remove(tab);
    }
    /// This window started the terminal; one already attached was let go then.
    pub fn opened(&self, env: &EnvironmentId, id: u128) {
        let mut store = self.0.borrow_mut();
        let tab = Tab::Terminal(env.clone(), id);
        if !store.ready.contains_key(&tab) && !store.entries.contains_key(&tab) {
            store.held.insert(tab);
        }
    }
    pub(crate) fn floating_input_pane(&self, tab: &Tab) -> Option<Arc<Pane>> {
        let pane = self.live(tab)?;
        self.0
            .borrow_mut()
            .entries
            .get_mut(tab)?
            .display
            .trail
            .record_input();
        Some(pane)
    }
    pub fn live(&self, tab: &Tab) -> Option<Arc<Pane>> {
        self.0
            .borrow()
            .entries
            .get(tab)?
            .pane
            .as_ref()
            .filter(|p| !p.exited())
            .cloned()
    }
    pub fn frames(&self) -> u64 {
        self.0.borrow().frames
    }
    pub fn visual(&self, view: &ViewState) -> bool {
        view.console.reading
            && view
                .content
                .active()
                .and_then(|t| {
                    self.0
                        .borrow()
                        .entries
                        .get(t)
                        .and_then(|e| e.reader.as_ref().map(|r| r.visual))
                })
                .unwrap_or(false)
    }
    pub fn begin(
        &self,
        ctx: &egui::Context,
        gpu: Option<&RenderState>,
        state: &State,
        palette: &Palette,
    ) {
        let mut s = self.0.borrow_mut();
        if let (Some(gpu), Some(runtime), Some(links)) = (gpu, &state.runtime, &state.links) {
            if let Some((_, shared)) = &s.checks {
                *shared.lock().unwrap_or_else(|e| e.into_inner()) = links.clone();
            } else {
                let (tx, rx) = tokio::sync::watch::channel(None);
                let shared = Arc::new(std::sync::Mutex::new(links.clone()));
                let hosts = shared.clone();
                runtime.spawn(tsumugi_window_shared::dialog::dialog_checks(
                    rx,
                    move |(env, session, agent)| {
                        let link = hosts
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(&env)
                            .cloned();
                        if let Some(link) = link {
                            let req = tsumugi_protocol::Request::Redrawn { session, agent };
                            link.send(req);
                        }
                    },
                ));
                s.checks = Some((tx, shared));
            }
            let active = state.view.content.active().filter(|tab| {
                matches!(tab, Tab::Session(env, _) if state.reaches(env))
                    && !state.view.content.conversation(tab)
            });
            if s.active.as_ref() != active
                || active
                    .and_then(|tab| s.entries.get(tab))
                    .is_some_and(|e| e.output.swap(false, Ordering::Relaxed))
            {
                s.active = active.cloned();
                let target = active.and_then(|tab| match tab {
                    Tab::Session(env, id) => state
                        .view
                        .hosts
                        .session(env, id)
                        .map(|(_, session)| (env.clone(), id.clone(), session.agent)),
                    _ => None,
                });
                if let Some((tx, _)) = &s.checks {
                    tx.send_replace(target);
                }
            }
            s.context = Some(Services {
                ctx: ctx.clone(),
                links: links.clone(),
                gpu: gpu.clone(),
                runtime: runtime.clone(),
                palette: palette.clone(),
            });
        }
        for e in s.entries.values_mut() {
            e.seen = false;
        }
    }
    pub fn end(&self, view: &ViewState, window_focused: bool) {
        let floating = view
            .floating
            .focused
            .then(|| tsumugi_core::floating::shown(view))
            .flatten();
        let target = if !window_focused || tsumugi_core::overlay::holder(view).is_some() {
            None
        } else if view.floating.focused {
            floating.as_ref()
        } else if view.content.focus == Area::Console && !view.console.reading {
            view.content
                .active()
                .filter(|tab| !view.content.conversation(tab))
        } else {
            None
        };
        let mut store = self.0.borrow_mut();
        if let Some(mode) = &store.hints
            && (target != Some(&mode.tab) || !store.entries.get(&mode.tab).is_some_and(|e| e.seen))
        {
            store.hints = None;
        }
        if let Some(bar) = &store.search
            && !store.entries.get(&bar.tab).is_some_and(|e| e.seen)
        {
            store.end_search();
        }
        for (tab, e) in &mut store.entries {
            if !e.seen && !e.visible.swap(false, Ordering::Relaxed) {
                continue;
            }
            if let Some(p) = &e.pane {
                if !window_focused || !e.seen {
                    e.mouse.cancel(p);
                }
                p.focus(e.seen && target == Some(tab));
            }
            if !e.seen {
                e.reader = None;
                #[cfg(unix)]
                {
                    e.editor = None;
                    e.reconnect = None;
                }
                e.compose(String::new(), None);
            }
        }
    }
}
#[derive(Default)]
pub struct Viewer {
    hub: Hub,
    paired_text: bool,
}
impl pane_router::Pane for Viewer {
    fn editing(&self, ctx: &egui::Context) -> bool {
        let store = self.hub.0.borrow();
        store.search.as_ref().is_some_and(|bar| bar.typing(ctx))
    }

    fn input(&mut self, state: &State, tab: &Tab, event: &egui::Event, out: &mut Vec<Msg>) -> bool {
        keys::input(state, tab, event, out, &mut self.paired_text)
    }

    fn retain(
        &mut self,
        env: &EnvironmentId,
        sessions: &BTreeSet<String>,
        terminals: &BTreeSet<u128>,
    ) {
        self.hub
            .0
            .borrow_mut()
            .wakes
            .retain(|tab, _| !matches!(tab,Tab::Session(e,id) if e==env && !sessions.contains(id)));
        let mut store = self.hub.0.borrow_mut();
        let keep = |tab: &Tab| {
            tab.environment() != env
                || match tab {
                    Tab::Session(_, s) => sessions.contains(s),
                    Tab::Terminal(_, n) => terminals.contains(n),
                    _ => false,
                }
        };
        store.positions.retain(|tab, _| keep(tab));
        store.ready.retain(|tab, _| keep(tab));
        store.entries.retain(|tab, _| keep(tab));
    }
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        id: WindowId,
        tab: &Tab,
        draw: &mut crate::sidebar::Draw<'_>,
    ) -> bool {
        self.hub = draw.state.terminals.clone();
        let Some(n) = number(tab) else { return false };
        if draw.state.view.content.conversation(tab) || !draw.state.reaches(tab.environment()) {
            return false;
        }
        let area = crate::conversation::prompt(ui, id, tab, draw);
        let background = self
            .hub
            .0
            .borrow()
            .context
            .as_ref()
            .map(|s| s.palette.background)
            .map(|bg| egui::Color32::from_rgb(bg.r, bg.g, bg.b));
        let bounds = background_bounds(ui.clip_rect(), area, ui.ctx().pixels_per_point());
        if let Some(background) = background {
            ui.painter().rect_filled(bounds, 0., background);
        }
        let shown = self
            .hub
            .0
            .borrow_mut()
            .show(ui, area, Some(id), tab, n, draw);
        if let Some(background) = background
            && dim::steps_back(
                &draw.state.view,
                id,
                self.hub.broadcast_targets(&draw.state.view).contains(&tab),
            )
        {
            dim::scrim(ui, bounds, background);
        }
        shown
    }
}

/// A clause of what is being composed, which egui counts in characters and
/// felis in bytes.
pub(crate) fn preedit_bytes(text: &str, chars: std::ops::Range<usize>) -> Option<(usize, usize)> {
    let offset = |n| {
        text.char_indices()
            .map(|(i, _)| i)
            .chain([text.len()])
            .nth(n)
    };
    Some((offset(chars.start)?, offset(chars.end)?))
}

fn cell_at(rect: Rect, size: &Size, pos: egui::Pos2) -> (u16, u16) {
    let d = pos - rect.min;
    (
        ((d.y / size.cell_height as f32) as u16).min(size.rows - 1),
        ((d.x / size.cell_width as f32) as u16).min(size.cols - 1),
    )
}

fn grid_rect(area: Rect, scale: f32) -> Rect {
    let area = area.shrink(crate::tokens::space::LG);
    let snap = |p: egui::Pos2| ((p.to_vec2() * scale).round() / scale).to_pos2();
    Rect::from_min_max(snap(area.min), snap(area.max))
}

impl Store {
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        area: Rect,
        id: Option<WindowId>,
        tab: &Tab,
        n: u128,
        draw: &mut crate::sidebar::Draw<'_>,
    ) -> bool {
        let view = &draw.state.view;
        let out = &mut *draw.out;
        let Store {
            context,
            entries,
            ready,
            held,
            wakes,
            frames,
            ..
        } = self;
        let Some(s) = context else { return false };
        if content::runs_nothing(&view.hosts, tab) {
            entries.remove(tab);
            if let Some((message, tail)) = content::exit_of(&view.hosts, tab) {
                ui.label(message);
                ui.monospace(tail);
            } else {
                if content::rest_of(&view.hosts, tab).is_none() {
                    ui.label("Program unavailable");
                }
            }
            wake::show(
                ui,
                s,
                draw.theme,
                tab,
                content::rest_of(&view.hosts, tab),
                wakes,
            );
            return true;
        }
        wakes.remove(tab);
        let scale = ui.ctx().pixels_per_point();
        let rect = grid_rect(area, scale);
        if !ui.is_visible() || !rect.is_positive() || !ui.is_rect_visible(rect) {
            return true;
        }
        let settings = &view.config.settings;
        let font = settings.font_size as f32 * scale;
        if entries
            .get(tab)
            .is_some_and(|e| e.error.is_some() && Instant::now() >= e.retry)
        {
            entries.remove(tab);
        }
        if !entries.contains_key(tab) {
            let Some(link) = s.link(tab.environment()).cloned() else {
                ui.label("Host unavailable");
                return true;
            };
            match Entry::new(
                ui.ctx(),
                s,
                link,
                n,
                rect,
                font,
                settings,
                ready.remove(tab),
                held.remove(tab),
            ) {
                Ok(e) => {
                    // An already attached shell can be silent from here
                    // on. Let the focus check see the new entry once.
                    if e.pane.is_some() && view.chrome.keymap.has_programs() {
                        ui.ctx().request_repaint();
                    }
                    entries.insert(tab.clone(), e);
                }
                Err(err) => {
                    ui.label(err);
                    return true;
                }
            }
        }
        let e = entries.get_mut(tab).unwrap();
        if !e.display.matches_font(settings) {
            match gpu::Display::new(&s.gpu, font, settings) {
                Ok(display) => e.display = display,
                Err(err) => {
                    ui.label(err);
                    return true;
                }
            }
        }
        e.display.keep_contrast(settings);
        e.seen = true;
        e.visible.store(true, Ordering::Relaxed);
        if let Some(p) = &e.pane
            && p.exited()
            && e.error.is_none()
        {
            if p.program_exited() {
                if let Tab::Terminal(env, id) = tab
                    && tsumugi_core::tree::terminals(view.hosts.work(env))
                        .iter()
                        .any(|t| {
                            t.id == *id && t.program != tsumugi_model::TerminalProgram::Command
                        })
                {
                    out.push(Msg::ShellClosed {
                        environment: env.clone(),
                        id: *id,
                    });
                } else if let Tab::Terminal(env, id) = tab
                    && view.content.is_fresh(env, *id)
                {
                    // `receive` lets it go in the next frame, which an exited
                    // pane asks for no more.
                    ui.ctx().request_repaint();
                }
                ui.label("Program exited");
                return true;
            }
            e.fail("Terminal disconnected".into());
        }
        if let Some(err) = &e.error {
            ui.label(err.as_str());
            ui.ctx()
                .request_repaint_after(e.retry.saturating_duration_since(Instant::now()));
            return true;
        }
        let Some(p) = e.pane.clone() else {
            ui.label("Attaching…");
            return true;
        };
        if e.palette != s.palette {
            p.set_palette(&s.palette);
            e.palette = s.palette.clone();
        }
        let focused = (if let Some(id) = id {
            view.content.windows.focused_window() == Some(id)
                && view.content.focus == Area::Console
                && !view.floating.focused
        } else {
            view.floating.focused
        }) && tsumugi_core::overlay::holder(view).is_none();
        if !focused && !e.preedit.is_empty() {
            e.compose(String::new(), None);
        }
        let size = e.display.resize(rect, scale, font);
        if e.display.changed {
            e.mouse.cancel(&p);
            e.images.dirty.store(true, Ordering::Relaxed);
            p.resize(physical_size(size, scale));
            e.selection = None;
        }
        if !view.console.reading || view.content.active() != Some(tab) {
            e.reader = None;
        }
        #[cfg(unix)]
        {
            if e.editor.as_ref().is_some_and(nvim::Editor::ended) {
                e.editor = None;
                e.reconnect = Some(Instant::now() + Duration::from_secs(2));
            }
            if e.editor.is_none() {
                if let Some(at) = e.reconnect
                    && at > Instant::now()
                {
                    ui.ctx()
                        .request_repaint_after(at.saturating_duration_since(Instant::now()));
                } else {
                    e.editor = nvim::Editor::attach(s, view, tab, size, e.visible.clone());
                }
            }
        }
        #[cfg(unix)]
        // Kept until Neovim answers: the first tries come before its socket.
        if let Some(editor) = &e.editor
            && editor.ready()
            && let Some((line, col)) = self.positions.remove(tab)
        {
            editor.cursor(line, col);
        }
        let hinting = focused && self.hints.as_ref().is_some_and(|mode| &mode.tab == tab);
        #[cfg(unix)]
        let unread = e.reader.is_none() && e.editor.is_none();
        #[cfg(not(unix))]
        let unread = e.reader.is_none();
        if !unread && self.search.take_if(|bar| &bar.tab == tab).is_some() {
            p.end_search();
        }
        let mut bar = self.search.as_mut().filter(|bar| &bar.tab == tab);
        let typing = bar.as_ref().is_some_and(|bar| bar.typing(ui.ctx()));
        let focused = focused && !hinting && !typing;
        let under = !e.mouse.held() && bar.as_ref().is_some_and(|bar| bar.under(ui));
        if !hinting && !under {
            e.pointer(ui, rect, id, tab, view, out, &p, size);
        }
        #[cfg(unix)]
        let editor = e.editor.as_mut().and_then(|g| g.frame(size, &e.palette));
        #[cfg(not(unix))]
        let editor: Option<Arc<Screen>> = None;
        let reader = editor.is_none() && e.reader.as_ref().is_some_and(|r| !r.snapshot);
        let screen = editor.or_else(|| e.reader.as_mut()?.frame(ui, size, out));
        let overlay = reader && screen.is_some();
        let live = screen.is_none() && e.reader.is_none();
        let caret = screen
            .as_ref()
            .map_or_else(|| p.summary().caret, |screen| screen.caret);
        let source = match screen {
            Some(screen) => gpu::Source::Editor(screen, &e.palette, &e.preedit),
            None => gpu::Source::Live(
                &p,
                e.selection.as_ref().and_then(|mark| {
                    let frame = e.display.previous.as_ref()?;
                    mark.visible(&frame.screen, p.scrolled())
                }),
            ),
        };
        let hits = bar.as_mut().map(|bar| bar.search(ui.ctx(), &p));
        e.display.mark(hits.unwrap_or_default());
        if let Err(err) = e.display.paint(
            ui,
            rect,
            source,
            focused.then_some(&draw.state.focus_frame),
            &settings.console,
            e.preedit_cursor,
        ) {
            e.fail(err);
            ui.ctx().request_repaint();
        }
        if overlay && let Some(reader) = &e.reader {
            e.images
                .show(ui, rect, &p, e.display.cell_px(), reader.offset());
        } else {
            e.images.hide();
        }
        if let Some(frame) = &e.display.previous {
            if hinting {
                if !self
                    .hints
                    .as_mut()
                    .is_some_and(|mode| mode.paint(ui, rect, size, draw.theme, &frame.screen))
                {
                    self.hints = None;
                    ui.ctx().request_repaint();
                }
            } else {
                e.hover.paint(ui, rect, draw.theme, &frame.screen);
            }
        }
        if live {
            e.scrollbar(ui, rect, &p, draw.theme, size);
        } else {
            e.bar = Default::default();
        }
        if let Some(bar) = bar {
            let cell = size.cell_height as f32;
            let used = bar.show(ui, rect, cell, &p, draw.theme, draw.pictures);
            if used.pressed {
                out.extend(match id {
                    // A session's prompt has the keys when its window is chosen.
                    Some(id) => vec![Msg::WindowFocus(id), Msg::Focus(Area::Console)],
                    None => vec![Msg::FloatingFocus],
                });
            }
            if used.closed {
                p.end_search();
                self.search = None;
                ui.memory_mut(|m| m.surrender_focus(search::field()));
                ui.ctx().request_repaint();
            }
        }
        *frames += std::mem::take(&mut e.display.submissions);
        if focused && let Some((row, col)) = caret {
            let origin = rect.min
                + vec2(
                    col as f32 * size.cell_width as f32,
                    row as f32 * size.cell_height as f32,
                );
            ui.ctx().output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Normal,
                    rect,
                    cursor_rect: Rect::from_min_size(origin, vec2(1., size.cell_height as f32)),
                    should_interrupt_composition: false,
                })
            });
        }
        true
    }
}
impl Entry {
    #[allow(clippy::too_many_arguments)]
    fn new(
        ctx: &egui::Context,
        s: &Services,
        link: tsumugi_window_shared::link::Link,
        id: u128,
        rect: Rect,
        font: f32,
        settings: &tsumugi_core::settings::Settings,
        ready: Option<start::Ready>,
        held: bool,
    ) -> Result<Self, String> {
        let mut display = gpu::Display::new(&s.gpu, font, settings)?;
        let scale = ctx.pixels_per_point();
        let size = physical_size(display.resize(rect, scale, font), scale);
        let (tx, attached) = mpsc::channel();
        let mut images = media::Images::default();
        let output;
        let (visible, pane, palette, signals) = if let Some(r) = ready {
            r.pane.resize(size);
            output = r.output;
            images.dirty = r.dirty;
            (r.visible, Some(r.pane), r.palette, r.signals)
        } else {
            let visible = Arc::new(AtomicBool::new(true));
            let on = visible.clone();
            output = Arc::new(AtomicBool::new(true));
            let changed = output.clone();

            let dirty = images.dirty.clone();
            dirty.store(true, Ordering::Relaxed);
            let ctx = ctx.clone();
            let palette = s.palette.clone();
            s.runtime.spawn(async move {
                let wake = ctx.clone();
                let result = Pane::attach(&link.daemon(), id, size, &palette, move || {
                    dirty.store(true, Ordering::Relaxed);
                    changed.store(true, Ordering::Relaxed);
                    if on.load(Ordering::Relaxed) {
                        wake.request_repaint();
                    }
                })
                .await;
                if held {
                    if let Ok(pane) = &result {
                        let _ = tokio::time::timeout(Duration::from_secs(5), pane.fenced()).await;
                    }
                    link.send(tsumugi_protocol::Request::Release { id });
                }
                let result = result.map(Arc::new).map_err(|err| err.to_string());
                if tx.send(result).is_ok() {
                    ctx.request_repaint();
                }
            });
            (visible, None, s.palette.clone(), signals::Watch::default())
        };
        Ok(Self {
            signals,
            visible,
            seen: true,
            output,
            attached,
            pane,
            error: None,
            retry: Instant::now(),
            display,
            images,
            palette,
            reader: None,
            #[cfg(unix)]
            editor: None,
            #[cfg(unix)]
            reconnect: None,
            hover: Default::default(),
            mouse: Default::default(),
            selection: None,
            scroll: 0.,
            bar: Default::default(),
            preedit: String::new(),
            preedit_cursor: None,
        })
    }
    fn fail(&mut self, error: String) {
        self.error = Some(error);
        self.retry = Instant::now() + Duration::from_secs(2);
    }
    fn compose(&mut self, text: String, range: Option<std::ops::Range<usize>>) {
        self.preedit_cursor = range.and_then(|r| preedit_bytes(&text, r));
        if let Some(p) = &self.pane {
            p.compose(text.clone());
        }
        self.preedit = text;
    }
    fn copied(&self) -> Option<String> {
        let frame = self.display.previous.as_ref()?;
        Some(self.selection.as_ref()?.text(&frame.screen, frame.viewport))
    }
}
fn physical_size(size: Size, scale: f32) -> Size {
    Size {
        cell_width: (size.cell_width * f64::from(scale)).round(),
        cell_height: (size.cell_height * f64::from(scale)).round(),
        ..size
    }
}

fn dimensions([w, h]: [u32; 2], [x, y]: [u32; 2], scale: f32) -> Size {
    Size {
        cols: (w / x.max(1)).clamp(1, 1000) as u16,
        rows: (h / y.max(1)).clamp(1, 1000) as u16,
        cell_width: x as f64 / scale as f64,
        cell_height: y as f64 / scale as f64,
    }
}

fn background_bounds(clip: Rect, area: Rect, scale: f32) -> Rect {
    let mut bounds = area.expand(4.).intersect(clip);
    // The split draws its focus rule before the pane.
    bounds.min.y += scale.recip();
    bounds
}
