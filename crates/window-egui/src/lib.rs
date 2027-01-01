//! Desktop and standalone preview share one application.
use std::io::Write;
use std::time::Instant;

use eframe::egui;
use tsumugi_core::msg::Msg;
use tsumugi_model::paths;
use tsumugi_term::Palette;
use tsumugi_window_shared::themes::palette_of;

#[cfg(target_os = "macos")]
use platform::open_command;
#[cfg(target_os = "linux")]
use tsumugi_sys::desktop::open_command;
mod a11y;
mod board;
#[cfg_attr(target_os = "macos", path = "platform/browser.rs")]
mod browser;
mod capture;
mod chrome;
mod client;
mod conversation;
mod details;
mod diagrams;
mod emoji;
mod everyday;
mod focus_trail;
mod forms;
mod issues;
mod logins;
mod machines;
mod markdown;
mod metrics;
mod motion;
mod options;
mod pane_router;
mod part;
mod pictures;
#[cfg(target_os = "macos")]
mod platform;
mod preferences;
mod review;
mod settings;
mod shell;
mod sidebar;
mod socket;
use options::Options;
mod input;
#[cfg(target_os = "linux")]
mod input_context;
mod tabs;
mod terminal;
#[cfg(test)]
mod tests;
pub mod theme;
// The review, the bars and the tabs take theirs with the issues that restyle them.
#[allow(dead_code)]
mod tokens;
mod viewers;
#[cfg(target_os = "linux")]
mod wayland_drop;
mod work;
mod working_mark;

struct App {
    #[cfg(target_os = "linux")]
    drops: Option<wayland_drop::Receiver>,
    /// The next text belongs to the key just pressed.
    paired: bool,
    demo: Option<Box<terminal::Demo>>,
    state: client::State,
    input: input::Input,
    focus_trail: focus_trail::Tracker,
    router: pane_router::Router,
    tabs: tabs::Tabs,
    sidebar: sidebar::Sidebar,
    pictures: pictures::Pictures,
    scaling: preferences::Scaling,
    theme: theme::Theme,
    palette: Palette,
    options: Options,
    start: Instant,
    first: bool,
    window_title: String,
    keys: Vec<Instant>,
}

/// Leave every key to the keymap. egui would close the window at Ctrl+Q,
/// which begins Tsumugi's own keys, whenever a text field has the focus.
fn own_keys(ctx: &egui::Context) {
    ctx.options_mut(|options| {
        options.quit_shortcuts.clear();
        options.zoom_with_keyboard = false;
    });
}

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.demo.is_none()
            && let Ok(saved) = sidebar::folds(&self.state.view)
        {
            storage.set_string("sidebar-folds", saved);
        }
    }

    /// What a scroll or a field held is of this run; the layout has a file.
    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        #[cfg(target_os = "linux")]
        if let Some(drops) = &mut self.drops {
            drops.input(ctx, raw);
        }
        let now = Instant::now();
        self.focus_trail
            .input(ctx.cumulative_frame_nr(), &raw.events);
        if self.state.view.overlays.pane_hints.is_some() {
            let mut messages = Vec::new();
            raw.events
                .retain(|event| tabs::pane_hints::retain(event, &mut messages));
            tabs::pane_hints::dispatch(ctx, &mut self.state, messages);
            return;
        }
        self.state.terminals.hint_events(&mut raw.events);
        self.input
            .guard_keys(&mut raw.events, now, Some(&self.state.view.chrome.keymap));
        if self.state.view.overlays.rename.is_some() {
            return;
        }
        let (view, hub) = (&self.state.view, &self.state.terminals);
        if conversation::queue_input(ctx, &mut raw.events)
            || hub.search_events(ctx, view, &mut raw.events)
        {
            return;
        }
        if self.demo.is_some() || egui::Popup::is_any_open(ctx) {
            return;
        }
        #[cfg(target_os = "macos")]
        platform::menu(ctx, &mut self.state);
        let mut editing = conversation::holds(
            self.state.view.content.focus,
            ctx.memory(|m| {
                m.has_focus(sidebar::filter::find()) || m.has_focus(sidebar::filter::rename_id())
            }) || self.router.editing(ctx),
        );
        let mut out = Vec::new();
        let mut skip_text = false;
        let mut previous = ctx.input(|i| i.modifiers);
        if editing || !browser::has_keys(&self.state.view) {
            terminal::shortcuts(ctx, &self.state, &mut raw.events, editing);
        }
        raw.events.retain(|event| {
            if self.state.view.overlays.pane_hints.is_some() {
                return tabs::pane_hints::retain(event, &mut out);
            }
            if let egui::Event::Key { modifiers, .. } | egui::Event::ModifiersChanged(modifiers) =
                event
            {
                if self.state.view.overlays.switcher.is_some()
                    && input::switcher_released(previous, *modifiers)
                {
                    out.push(Msg::SwitcherRelease);
                }
                previous = *modifiers;
            }
            // Only a page has a use for one pressed alone.
            if input::modifier(event) && !browser::has_keys(&self.state.view) {
                return true;
            }
            if self.sidebar.asking() && self.sidebar.input(&self.state, event) {
                return false;
            }
            if let egui::Event::Text(text) = event
                && std::mem::take(&mut skip_text)
            {
                // No key of its own makes it.
                if text == "*" && !editing {
                    self.sidebar.input(&self.state, event);
                }
                return false;
            }
            if self.state.view.overlays.confirm.is_some() {
                // One held down since before the question answers nothing.
                if let egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat: false,
                    ..
                } = event
                {
                    out.push(Msg::HeldKey(input::key(*key, *modifiers)));
                }
                return !matches!(event, egui::Event::Key { .. } | egui::Event::Text(_));
            }
            if let Some(holder) = tsumugi_core::overlay::holder(&self.state.view)
                && let Some(part) = self
                    .state
                    .parts
                    .borrow_mut()
                    .iter_mut()
                    .find(|p| p.draws(&self.state.view, holder))
            {
                return !part.input(&self.state, event, &mut out);
            }
            // A menu and a sheet being read hold the keys.
            let over = &self.state.view.overlays;
            let help = self.state.view.chrome.keys_help.is_some();
            if over.menu.is_some()
                || over.switcher.is_some()
                || over.local_issues.is_some()
                || over.report.is_some()
                || over.ended.is_some()
                || help
            {
                if let egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    ..
                } = event
                {
                    out.push(Msg::HeldKey(input::key(*key, *modifiers)));
                }
                return !matches!(event, egui::Event::Key { .. } | egui::Event::Text(_));
            }
            // The picker's field types; every other key is the picker's.
            if let Some(picker) = chrome::picker::open(&self.state.view) {
                if let egui::Event::Key {
                    key,
                    modifiers,
                    pressed,
                    ..
                } = event
                {
                    let types = chrome::picker::types(picker, *key, *modifiers);
                    if *pressed && !types {
                        out.extend(chrome::picker::press(picker, input::key(*key, *modifiers)));
                    }
                    return types;
                }
                return true;
            }
            if (editing || browser::has_keys(&self.state.view))
                && tsumugi_core::overlay::holder(&self.state.view).is_none()
                && tabs::pane_hints::window_key(&mut self.state, event)
            {
                skip_text = true;
                return false;
            }
            if !editing && let Some(keep) = self.input.review_control(&self.state.view, event, ctx)
            {
                return keep;
            }
            if !editing && self.sidebar.input(&self.state, event) {
                self.keys.push(now);
                skip_text = matches!(event, egui::Event::Key { .. });
                return false;
            }
            if conversation::input(&self.state, event, &mut out, &mut self.paired) {
                self.keys.push(now);
                return false;
            }
            if conversation::leave(self.state.view.content.focus, event) {
                if let Some(id) = ctx.memory(|m| m.focused()) {
                    ctx.memory_mut(|m| m.surrender_focus(id));
                }
                out.push(Msg::Focus(tsumugi_core::content::Area::Console));
                return false;
            }
            if !editing
                && self.state.view.content.focus != tsumugi_core::content::Area::Sidebar
                && conversation::card_key(&self.state, event)
            {
                self.keys.push(now);
                // The number it makes is not the program's under the card.
                skip_text = true;
                return false;
            }
            if !editing
                && self.state.view.content.focus != tsumugi_core::content::Area::Sidebar
                && self.router.input(&self.state, event, &mut out)
            {
                self.keys.push(now);
                return false;
            }
            if let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } = event
            {
                self.keys.push(now);
                if !editing {
                    self.state.dispatch(input::message(*key, *modifiers));
                    editing = conversation::holds(
                        self.state.view.content.focus,
                        self.state.view.tree.filtering
                            || self.state.view.sidebar.filtering
                            || self.state.view.overlays.rename.is_some(),
                    );
                    // The letter it makes is spent, wherever the keys went.
                    skip_text = true;
                    return false;
                }
            }
            editing || !matches!(event, egui::Event::Text(_))
        });
        if self.state.view.overlays.pane_hints.is_some() {
            tabs::pane_hints::dispatch(ctx, &mut self.state, out);
        } else {
            for msg in out {
                self.state.dispatch(msg);
            }
        }
    }

    /// Before each frame, and by itself while the window is out of sight: a
    /// compositor asks a window on another workspace for no frame.
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.demo.is_some() {
            return;
        }
        self.state.metrics.update(ctx);
        self.state.receive();
        // What waits unread, a pair of Escapes and the input context go by it.
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(i.focused));
        if self.state.view.chrome.focused != focused {
            self.state.dispatch(Msg::WindowFocused(focused));
        }
        let policy = self.state.view.config.settings.console.osc52;
        for msg in self.state.terminals.signals(ctx, policy, &self.state.view) {
            self.state.dispatch(msg);
        }
        self.state.timers(ctx);
        self.state.publish();
        let unread = self.state.view.tree.completions.unread_count();
        let view = &self.state.view;
        let mut caption = title(unread);
        if let Some(tab @ tsumugi_core::content::Tab::Terminal(..)) = view.content.windows.focused()
        {
            let name = pane_router::title(view, tab);
            if !name.is_empty() {
                caption.push_str(&format!(" — {name}"));
            }
        }
        if self.window_title != caption {
            self.window_title.clone_from(&caption);
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(caption));
        }
        self.work(ctx, frame.wgpu_render_state());
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let begin = Instant::now();
        let drawn = self.state.metrics.pending.len();
        if let Some(seconds) = self.options.seconds {
            let left = seconds.saturating_sub(self.start.elapsed());
            if left.is_zero() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ui.ctx().request_repaint_after(left);
            }
        }
        let frame_style = egui::Frame::NONE.fill(ui.visuals().panel_fill);
        egui::CentralPanel::default()
            .frame(frame_style)
            .show(ui, |ui| {
                if let Some(demo) = &mut self.demo {
                    if let Some(gpu) = frame.wgpu_render_state() {
                        demo.show(ui, gpu, self.start.elapsed());
                    } else {
                        ui.label("GPU is unavailable");
                    }
                } else {
                    self.scaling.show(ui.ctx(), &self.state);
                    self.shell(ui, frame.wgpu_render_state());
                }
            });
        if ui.ctx().will_discard() {
            return;
        }
        let end = Instant::now();
        if !self.state.metrics.pending.is_empty() {
            self.state.metrics.submitted(drawn);
            ui.ctx().request_repaint();
        }
        if let Some(log) = &mut self.options.log {
            if self.first {
                let _ = writeln!(log, "first_frame_us={}", (end - self.start).as_micros());
            }
            let _ = writeln!(
                log,
                "elapsed_us={} frame_us={} terminal_frames={}",
                (end - self.start).as_micros(),
                (end - begin).as_micros(),
                self.demo
                    .as_ref()
                    .map_or_else(|| self.state.terminals.frames(), |d| d.frames)
            );
            for key in &self.keys {
                let _ = writeln!(log, "latency_us={}", (end - *key).as_micros());
            }
        }
        self.keys.clear();
        self.first = false;
    }
}

struct Desktop {
    build: String,
    described: Option<&'static str>,
}

// A second window always runs in a separate process.
static DESKTOP: std::sync::OnceLock<Desktop> = std::sync::OnceLock::new();

/// The caller has settled the instance and claimed its window socket.
pub fn launch(
    build: String,
    described: Option<&'static str>,
) -> Result<(), Box<dyn std::error::Error>> {
    DESKTOP
        .set(Desktop { build, described })
        .map_err(|_| "Window already started")?;
    std::fs::create_dir_all(tsumugi_window_shared::window_socket::kept_path(""))?;
    run(Options::default())
}

pub fn preview() -> Result<(), Box<dyn std::error::Error>> {
    run(Options::read()?)
}

fn title(unread: usize) -> String {
    let described = DESKTOP
        .get()
        .and_then(|d| d.described)
        .filter(|_| cfg!(debug_assertions));
    tsumugi_core::chrome::title(described, unread)
}

fn kept(name: &str, preview: &str) -> std::path::PathBuf {
    if DESKTOP.get().is_some() {
        tsumugi_window_shared::window_socket::kept_path(name)
    } else {
        paths::instance_state().join(preview)
    }
}

/// What the desktop knows every window of this program by.
fn app_id(desktop: bool) -> &'static str {
    if desktop { "tsumugi" } else { "tsumugi-egui" }
}

fn viewport(desktop: bool) -> egui::ViewportBuilder {
    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id(app_id(desktop))
        .with_decorations(!desktop || !cfg!(target_os = "linux"))
        .with_title(title(0))
        .with_inner_size(if desktop {
            [1440., 900.]
        } else {
            [1200., 800.]
        });
    if let Some(icon) = chrome::header::logo(128) {
        viewport = viewport.with_icon(egui::IconData {
            rgba: icon.take_demultiplied(),
            width: 128,
            height: 128,
        });
    }
    viewport
}

fn run(options: Options) -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let desktop = DESKTOP.get().is_some();
    let native = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        clipboard_shortcuts: false,
        viewport: viewport(desktop),
        persistence_path: Some(kept("egui-window.ron", "egui-window.ron")),
        ..Default::default()
    };
    eframe::run_native(
        app_id(desktop),
        native,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            theme::fonts(ctx);
            own_keys(ctx);
            let palette = Palette::default();
            let theme = theme::Theme::apply(ctx, &palette);
            let (state, demo) = if options.terminal_demo {
                let gpu = cc.wgpu_render_state.as_ref().ok_or("GPU is unavailable")?;
                let demo = terminal::Demo::new(gpu, options.rate.unwrap_or(60))?;
                (client::State::default(), Some(Box::new(demo)))
            } else {
                let mut state = client::State::open(ctx.clone())?;
                if let Some(saved) = cc.storage.and_then(|s| s.get_string("sidebar-folds")) {
                    sidebar::restore_folds(&mut state.view, &saved);
                }
                (state, None)
            };
            Ok(Box::new(App {
                #[cfg(target_os = "linux")]
                drops: wayland_drop::Receiver::start(cc),
                state,
                demo,
                paired: false,
                input: Default::default(),
                focus_trail: Default::default(),
                router: Default::default(),
                tabs: Default::default(),
                sidebar: Default::default(),
                pictures: Default::default(),
                scaling: Default::default(),
                palette,
                theme,
                options,
                start,
                first: true,
                window_title: title(0),
                keys: Vec::new(),
            }))
        }),
    )?;
    Ok(())
}
