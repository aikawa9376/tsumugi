//! VTE is optional at runtime; GTK objects stay on the desktop's UI thread.
use crate::native_layer::Layer;
use crate::shell::Ui;
use dioxus::prelude::*;
use gtk::glib::translate::{FromGlibPtrNone, ToGlibPtr};
use gtk::prelude::*;
use std::cell::OnceCell;
use std::ffi::{CString, c_char, c_void};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tsumugi_core::content::{Area, Tab};
use tsumugi_core::msg::Msg;
use tsumugi_core::settings::TerminalRenderer;
use tsumugi_term::{Palette, Rgb, Size};

type Pointer = *mut c_void;

struct Api {
    new: unsafe extern "C" fn() -> *mut gtk::ffi::GtkWidget,
    feed: unsafe extern "C" fn(Pointer, *const c_char, isize),
    font: unsafe extern "C" fn(Pointer, *const gtk::pango::ffi::PangoFontDescription),
    columns: unsafe extern "C" fn(Pointer) -> libc::c_long,
    rows: unsafe extern "C" fn(Pointer) -> libc::c_long,
    width: unsafe extern "C" fn(Pointer) -> libc::c_long,
    height: unsafe extern "C" fn(Pointer) -> libc::c_long,
    colors: unsafe extern "C" fn(
        Pointer,
        *const gtk::gdk::ffi::GdkRGBA,
        *const gtk::gdk::ffi::GdkRGBA,
        Pointer,
        usize,
    ),
    cursor: unsafe extern "C" fn(Pointer, *const gtk::gdk::ffi::GdkRGBA),
    input: unsafe extern "C" fn(Pointer, libc::c_int),
}
impl Api {
    fn load() -> Result<Self, String> {
        let library = CString::new(
            std::env::var("TSUMUGI_VTE_LIBRARY").unwrap_or_else(|_| "libvte-2.91.so.0".into()),
        )
        .map_err(|e| e.to_string())?;
        // GTypes retain code pointers: keep the library loaded for the process.
        // SAFETY: dlopen validates the NUL-terminated library path.
        let handle = unsafe { libc::dlopen(library.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if handle.is_null() {
            return Err(
                "GTK3 VTE is not installed (libvte-2.91.so.0); using the built-in display".into(),
            );
        }
        macro_rules! symbol {
            ($name:literal, $ty:ty) => {{
                // SAFETY: the handle remains open and the symbol is NUL-terminated.
                let pointer = unsafe { libc::dlsym(handle, concat!($name, "\0").as_ptr().cast()) };
                if pointer.is_null() {
                    return Err(concat!("Missing VTE symbol: ", $name).into());
                }
                // SAFETY: the signature matches VTE's public GTK3 C API.
                unsafe { std::mem::transmute::<Pointer, $ty>(pointer) }
            }};
        }
        Ok(Self {
            new: symbol!(
                "vte_terminal_new",
                unsafe extern "C" fn() -> *mut gtk::ffi::GtkWidget
            ),
            feed: symbol!(
                "vte_terminal_feed",
                unsafe extern "C" fn(Pointer, *const c_char, isize)
            ),
            font: symbol!(
                "vte_terminal_set_font",
                unsafe extern "C" fn(Pointer, *const gtk::pango::ffi::PangoFontDescription)
            ),
            columns: symbol!(
                "vte_terminal_get_column_count",
                unsafe extern "C" fn(Pointer) -> libc::c_long
            ),
            rows: symbol!(
                "vte_terminal_get_row_count",
                unsafe extern "C" fn(Pointer) -> libc::c_long
            ),
            width: symbol!(
                "vte_terminal_get_char_width",
                unsafe extern "C" fn(Pointer) -> libc::c_long
            ),
            height: symbol!(
                "vte_terminal_get_char_height",
                unsafe extern "C" fn(Pointer) -> libc::c_long
            ),
            colors: symbol!(
                "vte_terminal_set_colors",
                unsafe extern "C" fn(
                    Pointer,
                    *const gtk::gdk::ffi::GdkRGBA,
                    *const gtk::gdk::ffi::GdkRGBA,
                    Pointer,
                    usize,
                )
            ),
            cursor: symbol!(
                "vte_terminal_set_color_cursor",
                unsafe extern "C" fn(Pointer, *const gtk::gdk::ffi::GdkRGBA)
            ),
            input: symbol!(
                "vte_terminal_set_input_enabled",
                unsafe extern "C" fn(Pointer, libc::c_int)
            ),
        })
    }
}
thread_local! {
    static API: OnceCell<Result<Rc<Api>, String>> = const { OnceCell::new() };
}
fn api() -> Result<Rc<Api>, String> {
    API.with(|api| api.get_or_init(|| Api::load().map(Rc::new)).clone())
}
pub(crate) fn available() -> Result<(), String> {
    api().map(|_| ())
}

struct Native {
    widget: gtk::Widget,
    api: Rc<Api>,
    layer: Layer,
}
impl Native {
    fn new(api: Rc<Api>, layer: Layer) -> Self {
        // SAFETY: VTE returns a floating GtkWidget; the wrapper sinks its
        // reference. GTK is initialized by Dioxus on this thread.
        let widget = unsafe { gtk::Widget::from_glib_none((api.new)()) };
        match crate::bundled_font::native_map() {
            Ok(map) => widget.set_font_map(Some(&map)),
            Err(error) => tracing::warn!(%error, "native terminal fonts could not be registered"),
        }
        widget.set_can_focus(false);
        layer.fixed.put(&widget, 0, 0);
        let native = Self { widget, api, layer };
        // No PTY is attached. VTE only presents the host's authoritative screen.
        // SAFETY: this is a live VTE object on its owning thread.
        unsafe {
            (native.api.input)(native.pointer(), 0);
        }
        native.feed("\x1b[?1049h\x1b[?7l");
        native
    }
    fn pointer(&self) -> Pointer {
        let pointer: *mut gtk::ffi::GtkWidget = self.widget.to_glib_none().0;
        pointer.cast()
    }
    fn feed(&self, text: &str) {
        // SAFETY: widget and bytes remain live throughout the synchronous call.
        unsafe {
            (self.api.feed)(self.pointer(), text.as_ptr().cast(), text.len() as isize);
        }
    }
    fn font(&self, family: &str, pixels: f64, weight: u16) {
        let mut font = gtk::pango::FontDescription::new();
        let family = if family.is_empty() {
            "JetBrainsMono Nerd Font Mono"
        } else {
            family
        };
        font.set_family(&format!("{family},JetBrainsMono Nerd Font Mono,monospace"));
        font.set_absolute_size(pixels * f64::from(gtk::pango::SCALE));
        // SAFETY: Pango accepts numeric weights, bounded by Settings.
        font.set_weight(unsafe { gtk::glib::translate::from_glib(i32::from(weight)) });
        // SAFETY: the font pointer is borrowed only for the call.
        unsafe {
            (self.api.font)(self.pointer(), font.to_glib_none().0);
        }
    }
    fn colors(&self, palette: &Palette) {
        fn rgba(c: Rgb) -> gtk::gdk::RGBA {
            gtk::gdk::RGBA::new(
                f64::from(c.r) / 255.0,
                f64::from(c.g) / 255.0,
                f64::from(c.b) / 255.0,
                1.0,
            )
        }
        let fg = rgba(palette.foreground);
        let bg = rgba(palette.background);
        let cursor = rgba(palette.cursor);
        // SAFETY: pointers are borrowed for the calls; ANSI colors are supplied
        // explicitly by each frame, so there is no palette array to borrow.
        unsafe {
            (self.api.colors)(
                self.pointer(),
                fg.to_glib_none().0,
                bg.to_glib_none().0,
                std::ptr::null_mut(),
                0,
            );
            (self.api.cursor)(self.pointer(), cursor.to_glib_none().0);
        }
    }
    fn rect(&self, [x, y, w, h]: [f64; 4]) {
        self.layer
            .fixed
            .move_(&self.widget, x.round() as i32, y.round() as i32);
        self.widget
            .set_size_request(w.floor().max(1.0) as i32, h.floor().max(1.0) as i32);
    }
    fn size(&self) -> Size {
        // SAFETY: these getters inspect our live VTE object on the GTK thread.
        unsafe {
            Size {
                cols: (self.api.columns)(self.pointer()).clamp(1, 1000) as u16,
                rows: (self.api.rows)(self.pointer()).clamp(1, 1000) as u16,
                cell_width: (self.api.width)(self.pointer()).max(1) as f64,
                cell_height: (self.api.height)(self.pointer()).max(1) as f64,
            }
        }
    }
}
impl Drop for Native {
    fn drop(&mut self) {
        // SAFETY: the wrapper retains a reference even if the parent closed.
        // Destroying the display never ends the host's terminal.
        unsafe {
            self.widget.destroy();
        }
    }
}

enum Display {
    Vte(Native),
    Kitty(Box<super::kitty::Kitty>),
}
impl Display {
    fn widget(&self) -> &gtk::Widget {
        match self {
            Self::Vte(native) => &native.widget,
            Self::Kitty(kitty) => kitty.widget.upcast_ref(),
        }
    }
    fn font(&self, family: &str, pixels: f64, weight: u16) {
        if let Self::Vte(native) = self {
            native.font(family, pixels, weight);
        }
    }
    fn colors(&self, palette: &Palette) {
        if let Self::Vte(native) = self {
            native.colors(palette);
        }
    }
    fn rect(&self, rect: [f64; 4]) {
        match self {
            Self::Vte(native) => native.rect(rect),
            Self::Kitty(kitty) => kitty.rect(rect),
        }
    }
    fn feed(&mut self, screen: &tsumugi_term::Screen, focused: bool) {
        match self {
            Self::Vte(native) => native.feed(&super::frame(screen, focused)),
            Self::Kitty(kitty) => kitty.feed(screen, focused),
        }
    }
    fn poll(&mut self) -> Result<Option<Size>, String> {
        match self {
            Self::Vte(native) => Ok(Some(native.size())),
            Self::Kitty(kitty) => kitty.poll(),
        }
    }
    /// Whether the display is starting, so its size is worth asking for soon.
    fn settling(&self) -> bool {
        match self {
            Self::Vte(_) => false,
            Self::Kitty(kitty) => kitty.settling(),
        }
    }
    /// Shows kitty's window again if the X server has taken it off the screen.
    fn remap(&self) {
        if let Self::Kitty(kitty) = self {
            kitty.remap();
        }
    }
    fn cover(&self, size: [f64; 2], cover: Option<[f64; 4]>) {
        if let Self::Kitty(kitty) = self {
            kitty.cover(size, cover);
        }
    }
}

/// A single overlay follows the focused terminal. Other splits, session
/// consoles, images, GUI Neovims and the reader keep their existing displays.
pub(crate) fn use_native_layer(ui: &Ui) {
    let size = use_signal(|| None);
    use_context_provider(|| super::NativeSize(size));
    let changed = use_hook(|| Rc::new(tokio::sync::Notify::new()));
    // What decides whether, where and how the display shows: when any of it
    // moves, the display follows at once instead of at some later tick.
    use_effect({
        let (app, hub, local) = (ui.app, ui.hub.clone(), ui.local);
        let changed = changed.clone();
        move || {
            let _ = app.content.read();
            let _ = app.overlays.read();
            let _ = app.picker.read();
            let _ = app.chrome.read();
            let _ = app.console.read();
            let _ = app.config.read();
            let _ = hub.palette.read();
            let _ = local.frame.read();
            let _ = local.attached.read();
            changed.notify_one();
        }
    });
    let ui = ui.clone();
    use_future(move || {
        let (ui, changed) = (ui.clone(), changed.clone());
        async move {
            follow(ui, size, changed).await;
        }
    });
}

/// What woke the display to follow the page.
enum Woke {
    /// The wait for anything else ran out.
    Tick,
    /// A pane on screen drawn anew.
    Drawn,
    /// The window's own state changed: the tab, a dialog, the settings.
    State,
    /// The page's script spoke, or ended.
    Message(Option<Message>),
    /// The GPU layer showed its first frame of a view, or gave up.
    Gpu(Result<(), String>),
}

use super::{GRACE, Grace, Message, Reading};

/// The console's rectangle and its banner's, as the page last said them.
type Said = (Option<[f64; 4]>, Option<[f64; 4]>);

/// The console's place as the display last took it.
#[derive(Default)]
struct Shown {
    rect: Option<[f64; 4]>,
    cover: Option<Option<[f64; 4]>>,
}

/// The page's own script, reporting where the focused console is whenever
/// it moves, so nothing has to ask. It reports the first layout at once and
/// the same layout never twice.
struct Watch {
    pane: u128,
    eval: document::Eval,
}

impl Watch {
    fn start(pane: u128) -> Self {
        let script = r#"
            window.__tsumugiNativeLayout?.stop();
            const selector = '#focused-console > .console-screen[data-native-pane="PANE"]';
            let stopped = false, queued = false, last = '', observed = null;
            const measure = () => {
              queued = false;
              if (stopped) return;
              const c = document.querySelector(selector);
              let message;
              if (!c || !c.isConnected) {
                message = { event: 'layout', rect: null, cover: null };
              } else {
                if (c !== observed) {
                  resize.disconnect();
                  for (const e of [c, c.parentElement, document.documentElement]) resize.observe(e);
                  observed = c;
                }
                const r = c.getBoundingClientRect(), s = getComputedStyle(c);
                const l = parseFloat(s.paddingLeft), t = parseFloat(s.paddingTop);
                const rr = parseFloat(s.paddingRight), b = parseFloat(s.paddingBottom);
                // The prompt card floats over the screen's foot; the terminal
                // stops above it, as the built-in display's rows do.
                const card = parseFloat(getComputedStyle(c.parentElement).getPropertyValue('--composer')) || 0;
                const rect = [r.x + l, r.y + t, r.width - l - rr, r.height - t - b - card];
                const banner = c.parentElement.querySelector(':scope > .direct-banner');
                const cover = banner ? banner.getBoundingClientRect() : null;
                message = {
                  event: 'layout',
                  rect,
                  cover: cover ? [cover.x - rect[0], cover.y - rect[1], cover.width, cover.height] : null,
                };
              }
              const key = JSON.stringify(message);
              if (key !== last) { last = key; dioxus.send(message); }
            };
            const queue = () => { if (!queued && !stopped) { queued = true; requestAnimationFrame(measure); } };
            const resize = new ResizeObserver(queue);
            const mutation = new MutationObserver(queue);
            mutation.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['style', 'class'] });
            const focus = () => dioxus.send({ event: 'focus' });
            window.addEventListener('focus', focus);
            window.addEventListener('resize', queue);
            document.addEventListener('transitionend', queue);
            // What no observer sees, such as a move that resizes nothing.
            const timer = setInterval(queue, 1000);
            window.__tsumugiNativeLayout = { stop() {
              stopped = true; resize.disconnect(); mutation.disconnect(); clearInterval(timer);
              window.removeEventListener('focus', focus); window.removeEventListener('resize', queue);
              document.removeEventListener('transitionend', queue);
            } };
            measure();
            while (!stopped) { if ((await dioxus.recv()) === 'stop') window.__tsumugiNativeLayout.stop(); }
        "#
        .replace("PANE", &pane.to_string());
        Self {
            pane,
            eval: document::eval(&script),
        }
    }
    async fn next(&mut self) -> Option<Message> {
        self.eval.recv::<Message>().await.ok()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.eval.send("stop");
    }
}

async fn message(watch: &mut Option<Watch>) -> Option<Message> {
    match watch {
        Some(watch) => watch.next().await,
        None => std::future::pending().await,
    }
}

/// How often the display looks again with nothing to tell it to.
const IDLE: Duration = Duration::from_secs(1);
/// How often it looks while a display starts or has just changed, which
/// kitty answers with its new size a moment later.
const BUSY: Duration = Duration::from_millis(33);
/// How long a change keeps it looking that often.
const SETTLING: Duration = Duration::from_secs(1);

async fn follow(
    ui: Ui,
    mut shown_size: Signal<Option<(Tab, Size)>>,
    changed: Rc<tokio::sync::Notify>,
) {
    let desktop = dioxus::desktop::window();
    let mut native: Option<Display> = None;
    let mut last_frame = None;
    let mut shown = Shown::default();
    let mut last_font = None;
    let mut last_palette = None;
    let mut last_tab = None;
    let mut last_renderer = None;
    let mut failed = false;
    let mut watch: Option<Watch> = None;
    let mut watch_retry = Instant::now();
    // What the page last said of the console: nothing yet, or its layout.
    let mut said: Option<Said> = None;
    let mut grace = Grace::default();
    let mut refocused = false;
    let mut busy_until = Instant::now();
    let mut gpu: Option<super::gpu::Console> = None;
    let mut gpu_face = None;
    loop {
        let waiting = if grace.waiting() {
            // The grace is over at some moment nothing else announces.
            GRACE / 6
        } else if Instant::now() < busy_until || native.as_ref().is_some_and(Display::settling) {
            BUSY
        } else {
            IDLE
        };
        // The page tells where its console is; a frame drawn is shown at once
        // rather than at some later look, which would hold a key's echo back.
        let woke = tokio::select! {
            () = tokio::time::sleep(waiting) => Woke::Tick,
            () = ui.hub.drawn.notified() => Woke::Drawn,
            () = changed.notified() => Woke::State,
            said = message(&mut watch) => Woke::Message(said),
            told = super::gpu::next(&mut gpu) => Woke::Gpu(told),
        };
        match woke {
            Woke::Message(Some(Message::Layout { rect, cover })) => said = Some((rect, cover)),
            Woke::Message(Some(Message::Focus)) => refocused = true,
            Woke::Message(None) => {
                tracing::debug!("the page's layout script ended");
                watch = None;
                said = None;
                watch_retry = Instant::now() + IDLE;
            }
            Woke::Gpu(Err(error)) => {
                tracing::warn!(%error, "the page draws the console again");
                gpu = None;
                failed = true;
            }
            Woke::Gpu(Ok(())) | Woke::Tick | Woke::Drawn | Woke::State => {}
        }
        let app = ui.app;
        let renderer = super::gpu::renderer(app.config.peek().settings.console.renderer);
        if last_renderer != Some(renderer) {
            native = None;
            gpu = None;
            last_frame = None;
            shown = Shown::default();
            last_font = None;
            last_palette = None;
            last_renderer = Some(renderer);
            failed = false;
            watch = None;
            said = None;
        }
        if renderer == TerminalRenderer::Builtin {
            // A font the layer cannot draw may give way to one it can.
            let config = app.config.peek();
            let s = &config.settings;
            let face = Some((s.font_family.clone(), s.font_weight));
            if face != gpu_face {
                gpu_face = face;
                failed = false;
            }
        }
        let tab = app.active();
        let pane = tab
            .as_ref()
            .and_then(|t| ui.hub.panes.borrow().get(t).cloned());
        let active = !failed && super::eligible(app, &ui.hub, tab.as_ref(), pane.as_deref());
        if !active {
            if let Some(native) = &native {
                if native.widget().is_visible() {
                    tracing::debug!("native terminal display hidden");
                }
                native.widget().hide();
            }
            if let Some(gpu) = &mut gpu {
                gpu.hide();
            }
            if shown_size.peek().is_some() {
                shown_size.set(None);
            }
            last_frame = None;
            // The page's script has nothing to report while nothing is shown.
            watch = None;
            said = None;
            grace.found();
            continue;
        }
        let Some(pane) = pane else { continue };
        if watch.as_ref().is_some_and(|w| w.pane != pane.id()) {
            watch = None;
            said = None;
        }
        if watch.is_none() && Instant::now() >= watch_retry {
            watch = Some(Watch::start(pane.id()));
        }
        // Until the page has said where its console is, the display stays as
        // it was.
        let Some((rect, cover)) = said else { continue };
        let zoom = crate::scaling::current();
        let Some(Reading { rect, cover }) = Reading::of(rect, cover, zoom) else {
            // The page redraws its layout in steps, so a console missing for
            // a moment is not one that is gone.
            if grace.lost(Instant::now()) {
                if let Some(display) = &native {
                    if display.widget().is_visible() {
                        tracing::debug!(
                            pane = %pane.id(),
                            "native terminal display hidden: the page holds no console"
                        );
                    }
                    display.widget().hide();
                }
                if let Some(gpu) = &mut gpu {
                    gpu.hide();
                }
                if shown_size.peek().is_some() {
                    shown_size.set(None);
                }
                last_frame = None;
            }
            continue;
        };
        grace.found();
        let font = {
            let config = app.config.peek();
            let s = &config.settings;
            (s.font_family.clone(), s.font_size * zoom, s.font_weight)
        };
        if renderer == TerminalRenderer::Builtin {
            let console = match &mut gpu {
                Some(console) => console,
                slot @ None => {
                    let made = Layer::of(&desktop)
                        .and_then(|layer| super::gpu::Console::new(layer, changed.clone()));
                    match made {
                        Ok(console) => slot.insert(console),
                        Err(error) => {
                            tracing::warn!(%error, "the page draws the console");
                            failed = true;
                            continue;
                        }
                    }
                }
            };
            let focused = app.focus() == Area::Console;
            match console.follow(pane.clone(), Reading { rect, cover }, zoom, &font, focused) {
                Ok(Some(size)) => {
                    if pane.dims() != (size.cols, size.rows) {
                        pane.resize(size);
                    }
                    let next_size = tab.map(|t| (t, size));
                    if *shown_size.peek() != next_size {
                        shown_size.set(next_size);
                    }
                }
                // A view on its way leaves the last one up; a hidden layer
                // leaves the console to the page.
                Ok(None) if console.showing() => {}
                Ok(None) => {
                    if shown_size.peek().is_some() {
                        shown_size.set(None);
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "the page draws the console again");
                    gpu = None;
                    failed = true;
                    if shown_size.peek().is_some() {
                        shown_size.set(None);
                    }
                }
            }
            continue;
        }
        // kitty takes its font only as it starts.
        if matches!(native, Some(Display::Kitty(_))) && last_font.as_ref() != Some(&font) {
            native = None;
            last_font = None;
            last_frame = None;
            shown = Shown::default();
            continue;
        }
        if native.is_none() {
            let layer = match Layer::of(&desktop) {
                Ok(layer) => layer,
                Err(error) => {
                    tracing::warn!(%error);
                    continue;
                }
            };
            let started = match renderer {
                TerminalRenderer::Vte => api().map(|api| Display::Vte(Native::new(api, layer))),
                TerminalRenderer::Kitty => super::kitty::Kitty::new(layer, &font.0, font.1)
                    .map(|k| Display::Kitty(Box::new(k))),
                TerminalRenderer::Builtin => unreachable!(),
            };
            match started {
                Ok(display) => {
                    native = Some(display);
                    busy_until = Instant::now() + SETTLING;
                }
                Err(error) => {
                    tracing::warn!(%error);
                    // The window's log goes nowhere a user sees once it is
                    // started from a launcher.
                    app.dispatch(Msg::Notice(error));
                    failed = true;
                    continue;
                }
            }
        }
        let display = native.as_mut().expect("created above");
        if last_font.as_ref() != Some(&font) {
            display.font(&font.0, font.1, font.2);
            last_font = Some(font);
            last_frame = None;
        }
        let palette = ui.hub.palette.peek().clone();
        if last_palette.as_ref() != Some(&palette) {
            display.colors(&palette);
            last_palette = Some(palette);
            last_frame = None;
        }
        let geometry_changed = shown.rect != Some(rect);
        if geometry_changed {
            display.rect(rect);
            shown.rect = Some(rect);
            last_frame = None;
            // The display answers a new size a moment later.
            busy_until = Instant::now() + SETTLING;
        }
        let hidden = !display.widget().is_visible();
        if hidden {
            tracing::debug!(pane = %pane.id(), "native terminal display shown");
            busy_until = Instant::now() + SETTLING;
        }
        display.widget().show();
        // The X server may have unmapped kitty's window while it was out of
        // sight or the window was not the active one.
        if hidden || std::mem::take(&mut refocused) {
            display.remap();
        }
        let size = match display.poll() {
            Ok(Some(size)) => size,
            Ok(None) => continue,
            Err(error) => {
                tracing::warn!(%error);
                app.dispatch(Msg::Notice(error));
                native = None;
                shown_size.set(None);
                failed = true;
                continue;
            }
        };
        if geometry_changed || shown.cover != Some(cover) {
            display.cover([rect[2], rect[3]], cover);
            shown.cover = Some(cover);
        }
        let css_size = Size {
            cell_width: size.cell_width / zoom,
            cell_height: size.cell_height / zoom,
            ..size
        };
        let next_size = tab.clone().map(|t| (t, css_size));
        if *shown_size.peek() != next_size {
            shown_size.set(next_size);
        }
        let focused = app.focus() == Area::Console;
        let revision = (*ui.local.frame.peek(), focused, css_size);
        if last_tab != tab || last_frame != Some(revision) {
            let mut screen = pane.screen();
            if screen.cols != usize::from(size.cols) || screen.rows != usize::from(size.rows) {
                pane.resize(css_size);
                screen = pane.screen();
            }
            display.feed(&screen, focused);
            last_frame = Some(revision);
            last_tab = tab;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_term::{Daemon, Pane, Spawn};

    fn settle() {
        let until = std::time::Instant::now() + Duration::from_millis(160);
        while std::time::Instant::now() < until {
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn text(native: &Native) -> String {
        use std::ffi::CStr;
        // SAFETY: the production API has already loaded GTK3 VTE for this process.
        unsafe {
            let library = libc::dlopen(
                c"libvte-2.91.so.0".as_ptr(),
                libc::RTLD_NOW | libc::RTLD_LOCAL,
            );
            assert!(!library.is_null());
            let pointer = libc::dlsym(library, c"vte_terminal_get_text".as_ptr());
            assert!(!pointer.is_null());
            let get = std::mem::transmute::<
                Pointer,
                unsafe extern "C" fn(Pointer, Pointer, Pointer, Pointer) -> *mut c_char,
            >(pointer);
            let text = get(
                native.pointer(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            assert!(!text.is_null());
            let owned = CStr::from_ptr(text).to_string_lossy().into_owned();
            gtk::glib::ffi::g_free(text.cast());
            libc::dlclose(library);
            owned
        }
    }
    async fn wait_line(pane: &Pane, expected: &str) {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if pane.screen().text().iter().any(|l| l.trim() == expected) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
    }
    #[tokio::test]
    #[ignore = "requires a GTK display and GTK3 VTE; run on Wayland and X11"]
    async fn native_display_preserves_the_managed_terminal_across_hiding_resizing_and_recreation() {
        gtk::init().unwrap();
        let dir = tempfile::Builder::new()
            .prefix("vte-")
            .tempdir_in(tsumugi_sys::local::temp_dir())
            .unwrap();
        tsumugi_sys::fs::set_mode(dir.path(), 0o700).unwrap();
        let socket = dir.path().join("d.sock");
        let task = crate::native_test_daemon::serve_process(socket.clone());
        let daemon = Daemon::new(socket);
        tokio::time::timeout(Duration::from_secs(5), async {
            while daemon.sessions().await.is_err() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let id = daemon
            .spawn(Spawn {
                program: "/bin/bash".into(),
                args: vec!["--noprofile".into(), "--norc".into(), "-i".into()],
                cwd: dir.path().into(),
                cols: 80,
                rows: 24,
                ..Spawn::default()
            })
            .await
            .unwrap();
        let palette = Palette::default();
        let pane = Pane::attach(&daemon, id, Size::new(80, 24), &palette, || {})
            .await
            .unwrap();
        daemon
            .press(id, b"retained=kept; printf '\\nNATIVE_INPUT_OK\\n'\r")
            .await
            .unwrap();
        wait_line(&pane, "NATIVE_INPUT_OK").await;
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_title("Tsumugi VTE integration check");
        window.set_default_size(720, 480);
        let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let page = gtk::DrawingArea::new();
        parent.pack_start(&page, true, true, 0);
        window.add(&parent);
        let layer = Layer::over(&page).unwrap();
        assert!(layer.passes_input());
        let api = api().unwrap();
        crate::bundled_font::native_map().unwrap();
        let native = Native::new(api.clone(), layer.clone());
        native.font("", 15.0, 400);
        native.colors(&palette);
        native.rect([0.0, 0.0, 640.0, 360.0]);
        window.show_all();
        settle();
        assert!(
            !native.widget.can_focus(),
            "keyboard/IME focus belongs to the page"
        );
        let before = native.size();
        pane.resize(before);
        native.feed(&super::super::frame(&pane.screen(), true));
        settle();
        assert!(text(&native).contains("NATIVE_INPUT_OK"));
        let description =
            gtk::pango::FontDescription::from_string("JetBrainsMono Nerd Font Mono 15");
        let font = native
            .widget
            .pango_context()
            .load_font(&description)
            .unwrap();
        eprintln!(
            "Native font selected: {}; matching families: {:?}",
            font.describe(),
            native
                .widget
                .pango_context()
                .list_families()
                .iter()
                .filter(|f| f.name().contains("JetBrains"))
                .map(|f| f.name())
                .collect::<Vec<_>>()
        );
        assert!(
            font.describe().family().unwrap().contains("JetBrains"),
            "the bundled font must be available to VTE"
        );
        native.widget.hide();
        assert!(daemon.sessions().await.unwrap().iter().any(|s| s.id == id));
        drop(native);
        let native = Native::new(api, layer);
        native.font("", 15.0, 400);
        native.rect([0.0, 0.0, 320.0, 240.0]);
        native.widget.show();
        settle();
        let after = native.size();
        assert!(after.cols < before.cols);
        assert!(after.rows < before.rows);
        pane.resize(after);
        daemon
            .press(id, b"printf '\\nREATTACH_%s\\n' \"$retained\"\r")
            .await
            .unwrap();
        wait_line(&pane, "REATTACH_kept").await;
        native.feed(&super::super::frame(&pane.screen(), true));
        settle();
        assert!(text(&native).contains("REATTACH_kept"));
        assert_eq!(pane.id(), id);
        assert!(daemon.sessions().await.unwrap().iter().any(|s| s.id == id));
        drop(native);
        // SAFETY: all widgets are owned on this GTK thread.
        unsafe {
            window.destroy();
        }
        daemon.end(id).await.unwrap();
        task.abort();
        println!(
            "VTE_NATIVE_OK input=true hide=true recreate=true resize={}x{}->{}x{} retained=true",
            before.cols, before.rows, after.cols, after.rows
        );
    }
}
