//! The middle of the window: the console's screen and the prompt card below
//! it. Each follows its own frame counter, so output in one redraws neither
//! the other nor the rest of the window.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use dioxus::html::geometry::WheelDelta;
use dioxus::prelude::*;
use tokio::sync::mpsc;
use tsumugi_core::msg::Msg;
use tsumugi_nvim::Embedded;
use tsumugi_term::{Daemon, Palette, Pane, Picture, Screen, ScreenSummary};

use crate::components::{EmptyState, Hint, KeyHint, Spacer};
use crate::content::Tab;
use crate::icons::{Icon, IconView};
use crate::style::use_cell_height;
use crate::view::{ScreenCaret, ScreenView};

mod prompt;
mod queue;
mod reader;
mod restart;

pub(crate) use prompt::*;
pub(crate) use queue::SessionQueue;
pub(crate) use reader::*;

/// How many completions the menu shows at a time.
const MENU_ITEMS: usize = 10;

/// The first of `items` completions the menu shows `shown` at a time, having
/// shown from `top`: it moves only as far as keeps the `chosen` one in view,
/// as Neovim's own menu does.
fn menu_top(top: usize, chosen: Option<usize>, items: usize, shown: usize) -> usize {
    let top = top.min(items.saturating_sub(shown));
    match chosen {
        Some(c) if c < top => c,
        Some(c) if c >= top + shown => c + 1 - shown,
        _ => top,
    }
}

/// The completion menu's least and greatest width.
const MENU_WIDTH: (f64, f64) = (260.0, 520.0);

/// Where a scroll bar's thumb sits and how long it is, as fractions of the
/// bar, for text of `lines` shown `rows` at a time from line `top`; `None` when
/// it all shows.
fn scroll_thumb(top: usize, rows: usize, lines: usize) -> Option<(f64, f64)> {
    if lines <= rows || rows == 0 {
        return None;
    }
    let size = rows as f64 / lines as f64;
    let top = (top as f64 / lines as f64).min(1.0 - size);
    Some((top, size))
}

/// How tall the prompt's lines stand for `rows` shown, with Neovim's grid
/// `drawn` that many rows, or not yet drawn: the card is as tall from the
/// start as it will be, or a session sized by it is sized twice.
fn lines_height(rows: usize, drawn: Option<usize>, cell_height: f64) -> f64 {
    rows.max(drawn.unwrap_or(0)) as f64 * cell_height
}

/// How far above the bottom of a grid of `rows` the completion menu sits, for
/// a menu opened at `row`. A grid that shrank under an open menu leaves the
/// row past its end.
fn menu_bottom(rows: usize, row: usize, cell_height: f64) -> f64 {
    rows.saturating_sub(row) as f64 * cell_height + 8.0
}

/// Where the completion menu starts and how wide it may be, for a cursor at
/// `x` in a grid `width` wide: at the cursor, moved left as far as the
/// menu needs to stay inside the grid.
fn menu_span(x: f64, width: f64) -> (f64, f64, f64) {
    let (least, most) = MENU_WIDTH;
    let left = x.min(width - least).max(0.0);
    let max = (width - left).min(most);
    (left, least.min(max), max)
}

/// The sessions shown in the console, by tab.
pub type Panes = Rc<RefCell<HashMap<Tab, Arc<Pane>>>>;

/// What the window holds of the sessions, kept outside the reactive state
/// and shared with its components through the context.
#[derive(Clone)]
pub struct Hub {
    /// The terminal host each environment's sessions run in.
    pub daemons: Rc<dyn Fn(&tsumugi_model::EnvironmentId) -> Daemon>,
    pub panes: Panes,
    #[cfg(unix)]
    pub(crate) guis: crate::panes::gui::Guis,
    /// The tabs whose sessions are being attached to.
    pub attaching: Rc<RefCell<std::collections::HashSet<Tab>>>,
    /// Told which pane has new output.
    pub wake: mpsc::UnboundedSender<Tab>,
    /// Notified each time a pane on screen is drawn anew, so a display
    /// that draws it elsewhere does so at once.
    pub(crate) drawn: Rc<tokio::sync::Notify>,
    /// The theme's palette, which a new theme replaces.
    pub palette: Signal<Palette>,
}

impl Hub {
    /// The terminal host `environment`'s sessions run in.
    pub fn daemon(&self, environment: &tsumugi_model::EnvironmentId) -> Daemon {
        (self.daemons)(environment)
    }
}

/// The window's own handles on the focused window's console, its reader and
/// the prompt, which stay out of the view state: their Neovims, the frames
/// they are drawn again by and the sizes they are drawn at.
#[derive(Clone, Copy)]
pub(crate) struct Consoles {
    /// Moves when a pane on screen has new output.
    pub frame: Signal<u64>,
    /// Moves when a pane is started, for what the console says around it.
    pub attached: Signal<u64>,
    pub nvim: Signal<Option<Arc<Embedded>>>,
    pub prompt_frame: Signal<u64>,
    /// The line the prompt shows from, and how many it has.
    pub prompt_view: Signal<(usize, usize)>,
    /// The lines the prompt shows.
    pub prompt_rows: Signal<usize>,
    /// The console read in a Neovim of its own, while the console says it
    /// is read.
    pub reader: Signal<Option<Arc<Embedded>>>,
    pub reader_frame: Signal<u64>,
    /// The line and column the reader shows from, which images follow.
    pub reader_view: Signal<(usize, usize)>,
    /// How many lines the reader holds, and how many of them are the screen,
    /// the last.
    pub read_rows: Signal<(usize, usize)>,
    pub cell_width: Signal<f64>,
    /// How large the focused window's console is drawn.
    pub console_box: Signal<(f64, f64)>,
    pub composer_height: Signal<f64>,
    pub prompt_width: Signal<f64>,
    pub prompts: crate::prompts::Prompts,
    /// The wheel over the reader, by lines.
    pub scroll_reader: Callback<i32>,
    /// A click on the reader, at a column and a row of it.
    pub click_reader: Callback<(usize, usize)>,
}

impl Consoles {
    /// Whether the prompt's Neovim is inserting.
    pub(crate) fn writing(&self) -> bool {
        self.nvim
            .peek()
            .as_ref()
            .is_some_and(|n| n.state().mode().starts_with("insert"))
    }

    /// Start writing in the prompt, whatever mode it was left in: a draft
    /// asks for its first prompt.
    pub(crate) fn start_writing(&self) {
        if let Some(nv) = self.nvim.peek().clone() {
            spawn(async move {
                let _ = nv.start_writing().await;
            });
        }
    }
}

pub use tsumugi_window_shared::prompt::mode_of;

fn console_frame(
    native: bool,
    gui: Option<Screen>,
    summary: impl FnOnce() -> ScreenSummary,
    screen: impl FnOnce() -> Screen,
    pictures: impl FnOnce() -> Vec<Picture>,
) -> (ScreenSummary, Option<(Screen, Vec<Picture>)>) {
    let (screen, pictures) = match gui {
        Some(screen) => (screen, Vec::new()),
        None if native => return (summary(), None),
        None => (screen(), pictures()),
    };
    let summary = ScreenSummary {
        cols: screen.cols,
        rows: screen.rows,
        background: screen.background,
        caret: screen.caret,
    };
    (summary, (!native).then_some((screen, pictures)))
}

fn native_page(mut summary: ScreenSummary, focused: bool, ended: bool) -> (ScreenSummary, bool) {
    if !focused {
        summary.caret = None;
    }
    (summary, ended)
}

/// What the pane of `tab` shows.
#[component]
pub fn ConsoleScreen(
    tab: Tab,
    frame: Signal<u64>,
    cell_width: f64,
    focused: bool,
    #[props(default)] active_view: bool,
) -> Element {
    let ch = use_cell_height();
    let active = crate::panes::use_active_frame();
    let split = crate::panes::use_split_frame();
    let hub = use_context::<Hub>();
    let app = use_context::<crate::bridge::AppCtx>();
    let remote = app.remote_status_of(tab.environment()).is_some();
    let pane = hub.panes.borrow().get(&tab).cloned();
    let native = pane
        .as_deref()
        .filter(|_| active_view)
        .and_then(|pane| crate::native_terminal::paint_size(app, &hub, &tab, pane));
    let layered = native.is_some();
    // The native layer consumes cells independently. Only the surrounding
    // page, including its invisible input caret, follows this memo.
    let page = use_memo(use_reactive(
        (&tab, &active_view, &layered, &focused, &remote),
        {
            let hub = hub.clone();
            move |(tab, active_view, layered, focused, remote)| {
                let revision = if active_view { active() } else { split() };
                if layered && let Some(pane) = hub.panes.borrow().get(&tab) {
                    #[cfg(unix)]
                    if hub.gui(&tab).is_some() {
                        return Err(revision);
                    }
                    let ended = if remote {
                        pane.program_exited()
                    } else {
                        pane.exited()
                    };
                    return Ok((pane.id(), native_page(pane.summary(), focused, ended)));
                }
                Err(revision)
            }
        },
    ));
    let _ = page();
    let mut rest = use_signal(|| 0.0);
    let Some(pane) = pane else {
        return rsx! {
            EmptyState { "Attaching…" }
        };
    };
    #[cfg(unix)]
    let gui = hub.gui(&tab);
    #[cfg(unix)]
    let editor = gui.as_ref().map(|gui| gui.screen());
    #[cfg(not(unix))]
    let editor = None;
    let (summary, view) = console_frame(
        native.is_some(),
        editor,
        || pane.summary(),
        || pane.screen(),
        || pane.pictures(),
    );
    let background = summary.background.hex();
    let rows = summary.rows as f64;
    let hit_width = native.map_or(cell_width, |s| s.cell_width);
    let hit_height = native.map_or(ch, |s| s.cell_height);
    let mut frame = frame;
    // An image the session drew is looked at whole rather than clicked
    // through to the program, which a picture gives nothing to point at.
    let onclick = {
        let pane = pane.clone();
        #[cfg(unix)]
        let gui = gui.clone();
        move |at: (usize, usize)| {
            #[cfg(unix)]
            if let Some(gui) = gui.clone() {
                spawn(async move {
                    let _ = gui.click(at.0, at.1).await;
                });
                return;
            }
            let target = {
                let hosts = app.hosts.peek();
                let readings = app.readings.peek();
                let work = hosts.joined(tab.environment(), &readings);
                drawn_at(&tab, &pane.pictures(), at, work, |rows| {
                    let screen = pane.screen();
                    rows.filter_map(|i| screen.lines.get(i).map(tsumugi_term::Line::text))
                        .collect()
                })
            };
            match target {
                Some(thing) => app.dispatch(Msg::LightboxOpen(thing)),
                None => pane.click(at.0, at.1),
            }
        }
    };
    let onwheel = {
        let pane = pane.clone();
        move |e: WheelEvent| {
            let by = match e.delta() {
                WheelDelta::Pixels(v) => v.y / hit_height,
                WheelDelta::Lines(v) => v.y,
                WheelDelta::Pages(v) => v.y * rows,
            };
            let (lines, left) = lines_back(*rest.peek(), by);
            rest.set(left);
            if lines != 0 {
                let at = e.element_coordinates();
                let (col, row) = cell_at(at.x - 12.0, at.y - 10.0, hit_width, hit_height);
                #[cfg(unix)]
                if let Some(gui) = gui.clone() {
                    spawn(async move {
                        let _ = gui.wheel(lines, col, row).await;
                    });
                    return;
                }
                pane.wheel(lines, col, row);
                *frame.write() += 1;
            }
        }
    };
    rsx! {
        div { class: "console-screen", "data-native-pane": "{pane.id()}", style: "background:{background}", onwheel,
            // Under a native display the page's copy is never seen, and
            // drawing it at each key keeps the page from the keys.
            if let Some((screen, pictures)) = view {
                ScreenView { screen, cell_width, show_cursor: focused, pictures }
            } else if let Some(at) = summary.caret.filter(|_| focused) {
                ScreenCaret { at, cell_width: hit_width, cell_height: hit_height }
            }
            Clicks { cell_width: hit_width, cell_height: Some(hit_height), onclick }
        }
        if if remote { pane.program_exited() } else { pane.exited() } {
            EmptyState { kind: "detached", title: "Ended",
                div { "What ran here has exited." }
            }
        }
    }
}

/// The console as its reader shows it: Neovim's grid in the console's
/// place, with its command line or message on the last row. The wheel is
/// told to `onscroll`, in lines back, or forward when negative, and a click
/// to `onclick`, by the reader's column and row.
#[component]
pub fn ReaderScreen(
    reader: Signal<Option<Arc<Embedded>>>,
    reader_frame: Signal<u64>,
    cell_width: f64,
    focused: bool,
    /// The console's images, placed over the reader's rows.
    pictures: Vec<tsumugi_term::Picture>,
    onscroll: EventHandler<i32>,
    onclick: EventHandler<(usize, usize)>,
) -> Element {
    let ch = use_cell_height();
    let _ = reader_frame();
    let Some(r) = reader() else {
        return rsx! {};
    };
    let (screen, cmdline, message) = {
        let s = r.state();
        (
            s.screen(),
            s.cmdline().cloned(),
            s.message().map(str::to_string),
        )
    };
    // The grid's last row, past the screen's top padding: the command line
    // or a message covers it while it shows, as with Vim's `cmdheight=0`.
    let line_top = 10.0 + screen.rows.saturating_sub(1) as f64 * ch;
    let rows = screen.rows as f64;
    let mut rest = use_signal(|| 0.0);
    let onwheel = move |e: WheelEvent| {
        let by = match e.delta() {
            WheelDelta::Pixels(v) => v.y / ch,
            WheelDelta::Lines(v) => v.y,
            WheelDelta::Pages(v) => v.y * rows,
        };
        let (lines, left) = lines_back(*rest.peek(), by);
        rest.set(left);
        if lines != 0 {
            onscroll.call(lines);
        }
    };
    rsx! {
        div {
            class: "console-screen",
            // Images stop at the grid's end.
            style: "bottom:auto;height:{line_top + ch}px",
            onwheel,
            ScreenView { screen, cell_width, show_cursor: focused, pictures }
            Clicks { cell_width, onclick }
            if let Some(cmd) = cmdline {
                div { class: "console-reader-line", style: "top:{line_top}px", "{cmd.firstc}{cmd.text}" }
            } else if let Some(m) = message {
                div { class: "console-reader-line", style: "top:{line_top}px", "{m}" }
            }
        }
    }
}

/// The lightbox target for the topmost session picture at (column, row).
fn drawn_at(
    tab: &Tab,
    pictures: &[tsumugi_term::Picture],
    at: (usize, usize),
    work: Option<tsumugi_core::host::Work<'_>>,
    rows: impl FnOnce(std::ops::Range<usize>) -> Vec<String>,
) -> Option<Tab> {
    let (x, y) = (at.0 as f32 + 0.5, at.1 as f32 + 0.5);
    let p = pictures.iter().rev().find(|p| {
        let [left, top, w, h] = p.dst;
        (left..left + w).contains(&x) && (top..top + h).contains(&y)
    })?;
    tsumugi_core::console::picture::target(tab, p.shows, p.size, p.dst[1], work, rows, |copies| {
        tsumugi_term::picture::closest(&p.url, copies)
    })
}

/// The cell, by column and row, at `x` and `y` pixels from the grid's top left.
fn cell_at(x: f64, y: f64, cell_width: f64, cell_height: f64) -> (usize, usize) {
    let cell = |at: f64, size: f64| (at / size).floor().max(0.0) as usize;
    (cell(x, cell_width), cell(y, cell_height))
}

/// A layer over the grid that tells `onclick` of the cell clicked.
#[component]
fn Clicks(
    cell_width: f64,
    cell_height: Option<f64>,
    onclick: EventHandler<(usize, usize)>,
) -> Element {
    let ch = cell_height.unwrap_or(use_cell_height());
    rsx! {
        div {
            class: "console-clicks",
            onclick: move |e: Event<MouseData>| {
                let at = e.element_coordinates();
                onclick.call(cell_at(at.x, at.y, cell_width, ch));
            },
        }
    }
}

/// How many lines a wheel turned by `by` lines down the page, after `rest`
/// left from turns too small to move, scrolls back; and what is left now.
fn lines_back(rest: f64, by: f64) -> (i32, f64) {
    let total = rest - by;
    let whole = total.trunc();
    (whole as i32, total - whole)
}

pub fn prompt_rows(text_rows: usize, has_images: bool, min: usize, max: usize) -> usize {
    text_rows.clamp(if has_images { 1 } else { min }, max)
}

fn prompt_state(focused: bool, answering: bool, operating: bool) -> &'static str {
    match (focused, answering, operating) {
        (_, _, true) => " dimmed",
        (true, true, _) => " answering",
        (true, false, _) => " focused",
        _ => "",
    }
}

/// The prompt card: Neovim's grid, its completion menu, command line and
/// messages, redrawn whenever `prompt_frame` moves.
#[component]
pub fn Composer(
    nvim: Signal<Option<Arc<Embedded>>>,
    prompt_frame: Signal<u64>,
    cell_width: f64,
    focused: bool,
    target: String,
    /// The tab written to, whose session's queue is listed.
    #[props(default)]
    tab: Option<Tab>,
    composer_height: Signal<f64>,
    prompt_width: Signal<f64>,
    /// Told when the card is pressed, to take the keys.
    onpick: EventHandler<()>,
    /// The keys that send what is written.
    send_keys: Option<String>,
    /// The line the prompt shows from, and how many it has.
    view: (usize, usize),
    /// The lines the prompt shows.
    rows: usize,
    /// Whether what is written is a shell line for the session.
    shell: bool,
    /// Whether the keys typed here answer the session waiting above instead.
    answering: bool,
    operating: bool,
    images: Vec<std::path::PathBuf>,
    selected_image: Option<std::path::PathBuf>,
    image_keys: Option<String>,
    onselectimage: EventHandler<std::path::PathBuf>,
    onremoveimage: EventHandler<std::path::PathBuf>,
) -> Element {
    let app = use_context::<crate::bridge::AppCtx>();
    let ui = use_context::<crate::shell::Ui>();
    let thumbs = crate::attach::use_thumbs(app.active_environment(), images.clone());
    let previews: Vec<_> = images
        .iter()
        .map(|path| (path.clone(), thumbs.read().get(path).cloned()))
        .collect();
    let ch = use_cell_height();
    let thumb = scroll_thumb(view.0, rows, view.1);
    let _ = prompt_frame();
    let cw = cell_width;
    let prompt = nvim().map(|n| {
        let s = n.state();
        (
            s.screen(),
            s.popup().cloned(),
            s.cmdline().cloned(),
            s.message().map(str::to_string),
        )
    });
    let menu_from = use_hook(|| Rc::new(Cell::new(0usize)));
    let shown_from = match prompt.as_ref().and_then(|(_, popup, ..)| popup.as_ref()) {
        Some(pm) => menu_top(menu_from.get(), pm.selected, pm.items.len(), MENU_ITEMS),
        None => 0,
    };
    menu_from.set(shown_from);
    // Placed in the grid's padding box: its content width and the padding.
    let menu = prompt
        .as_ref()
        .and_then(|(_, popup, ..)| popup.as_ref())
        .map(|pm| menu_span(14.0 + pm.col as f64 * cw, prompt_width() + 28.0));
    rsx! {
        div {
            class: format!(
                "prompt{}{}",
                prompt_state(focused, answering, operating),
                if shell { " shell" } else { "" },
            ),
            // Stopped here, or the console around the card takes the keys back.
            onmousedown: move |e: Event<MouseData>| {
                e.stop_propagation();
                onpick.call(());
            },
            // Resize events bubble: each handler stops its own, or the
            // console would take the card's size for its own.
            onresize: move |e: Event<ResizeData>| {
                e.stop_propagation();
                if let Ok(sz) = e.data().get_border_box_size() {
                    composer_height.set(sz.height);
                }
            },
            // Keyed, so one session's list is not left open over another's.
            for tab in tab.clone() {
                SessionQueue { key: "{tab:?}", tab }
            }
            if let Some((_, _, Some(cmd), _)) = &prompt {
                div { class: "vim-cmdline", "{cmd.firstc}{cmd.text}" }
            }
            div {
                class: "prompt-grid",
                onresize: move |e: Event<ResizeData>| {
                    e.stop_propagation();
                    if let Ok(sz) = e.data().get_content_box_size() {
                        prompt_width.set(sz.width);
                    }
                },
                if let Some((top, size)) = thumb {
                    div { class: "prompt-scroll",
                        div { class: "prompt-scroll-thumb", style: "top:{top * 100.0}%;height:{size * 100.0}%" }
                    }
                }
                div {
                    class: "prompt-lines",
                    style: "min-height:{lines_height(rows, prompt.as_ref().map(|(s, ..)| s.lines.len()), ch)}px",
                    if let Some((screen, _, cmd, _)) = &prompt {
                        ScreenView { screen: screen.clone(), cell_width: cw, show_cursor: focused && cmd.is_none() && !answering && selected_image.is_none() }
                    }
                }
                if let Some((screen, popup, _, _)) = &prompt {
                    if let (Some(pm), Some((left, least, most))) = (popup, menu) {
                        div {
                            class: "vim-menu",
                            style: "left:{left}px;min-width:{least}px;max-width:{most}px;bottom:{menu_bottom(screen.rows, pm.row, ch)}px",
                            for (i , item) in pm.items.iter().enumerate().skip(shown_from).take(MENU_ITEMS) {
                                div {
                                    key: "{i}",
                                    class: if pm.selected == Some(i) { "vim-menu-item selected" } else { "vim-menu-item" },
                                    span { class: "vim-menu-word", "{item.word}" }
                                    span { class: "vim-menu-detail", "{item.menu} {item.kind}" }
                                }
                                if pm.selected == Some(i) && !item.info.is_empty() {
                                    div { class: "vim-menu-info", "{item.info}" }
                                }
                            }
                        }
                    }
                }
            }
            if !images.is_empty() {
                div {
                    class: "prompt-attachments",
                    role: "group",
                    aria_label: "Attachments",
                    for (index, (path, preview)) in previews.iter().enumerate() {
                        crate::attach::Attachment {
                            key: "{index}:{path.display()}",
                            path: path.clone(),
                            onedit: {
                                let ui = ui.clone();
                                move |path| crate::annotation::open(&ui, tsumugi_core::attach::Input::Prompt, tsumugi_core::annotation::Slot { path, index })
                            },
                            thumb: preview.clone(),
                            selected: selected_image.as_ref() == Some(path),
                            onselect: move |path| onselectimage.call(path),
                            onremove: move |path| onremoveimage.call(path),
                        }
                    }
                }
            }
            div { class: "prompt-foot",
                crate::attach::AttachButton { input: tsumugi_core::attach::Input::Prompt }
                if shell {
                    span {
                        class: "prompt-shell",
                        title: "Sent, this line runs as a shell command in the session, its output added to the conversation",
                        "! shell"
                    }
                }
                span { class: "prompt-foot-target", IconView { icon: Icon::ArrowRight, size: 12 } "{target}" }
                if let Some((_, _, _, Some(msg))) = &prompt {
                    span { class: "prompt-foot-message", "{msg}" }
                }
                Spacer {}
                if !images.is_empty() {
                    if selected_image.is_some() {
                        Hint { "← → select · Delete remove · Esc return" }
                    } else if let Some(k) = image_keys {
                        KeyHint { keys: k, does: "attachments" }
                    }
                }
                for tab in tab {
                    queue::PromptSideChat { key: "{tab:?}", tab }
                }
                if answering {
                    span { class: "prompt-foot-answering", "keys answer above" }
                } else if let Some(k) = send_keys {
                    KeyHint { keys: k, does: "send" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_page_changes_only_for_visible_caret_background_geometry_or_exit() {
        let mut screen = ScreenSummary {
            cols: 80,
            rows: 25,
            background: Palette::default().background,
            caret: Some((3, 9)),
        };
        let key = native_page;
        let before = key(screen, true, false);
        let hidden = key(screen, false, false);
        assert_ne!(before, key(screen, true, true));
        screen.caret = Some((3, 10));
        assert_ne!(before, key(screen, true, false));
        assert_eq!(hidden, key(screen, false, false));
        screen.rows += 1;
        assert_ne!(hidden, key(screen, false, false));
    }

    #[test]
    fn native_frames_read_only_the_summary_until_a_click() {
        let expected = ScreenSummary {
            cols: 80,
            rows: 25,
            background: Palette::default().background,
            caret: Some((3, 9)),
        };
        let (summary, view) = console_frame(
            true,
            None,
            || expected,
            || panic!("built the grid"),
            || panic!("laid out images"),
        );
        assert_eq!(summary, expected);
        assert!(view.is_none());
    }

    #[test]
    fn a_console_picture_opens_the_known_file_above_its_top_edge() {
        use tsumugi_model::links::{ImageFile, Links, Touch};
        let mut work = tsumugi_protocol::WorkSnapshot::default();
        work.details.sessions.entry("s".into()).or_default().links = Some(Links {
            images: vec![ImageFile {
                path: "/tmp/test.png".into(),
                touch: Touch::Read,
                at_ms: None,
            }],
            ..Default::default()
        });
        let tab = Tab::Session(Default::default(), "s".into());
        let pics = [picture(7, [0., 9., 4., 8.])];
        let result = drawn_at(
            &tab,
            &pics,
            (1, 16),
            Some(tsumugi_core::host::Work::whole(&work)),
            |rows| {
                assert_eq!(rows, 5..9);
                vec!["● Read /tmp/test.png".into()]
            },
        );
        assert_eq!(
            result,
            Some(Tab::Viewer(Default::default(), "/tmp/test.png".into()))
        );
    }

    #[test]
    fn a_console_picture_without_known_files_keeps_its_pixels() {
        let tab = Tab::Session(Default::default(), "s".into());
        let pics = [picture(7, [0., 2., 4., 3.])];
        assert!(matches!(
            drawn_at(&tab, &pics, (1, 4), None, |_| panic!("no metadata")),
            Some(Tab::Drawn {
                id: 7,
                width: 64,
                height: 32,
                ..
            })
        ));
    }

    fn picture(shows: u64, dst: [f32; 4]) -> tsumugi_term::Picture {
        tsumugi_term::Picture {
            url: "data:".into(),
            shows,
            size: [64, 32],
            src: [0.0, 0.0, 64.0, 32.0],
            dst,
        }
    }

    #[test]
    fn a_click_on_a_session_s_image_finds_the_topmost_one_under_it_as_its_resources_name_it() {
        let session = Tab::Session(tsumugi_model::EnvironmentId::default(), "a".into());
        let pictures = [
            picture(1, [0.0, 0.0, 4.0, 2.0]),
            picture(2, [2.0, 1.0, 4.0, 2.0]),
        ];
        let drawn = |id| Tab::Drawn {
            environment: tsumugi_model::EnvironmentId::default(),
            session: "a".into(),
            id,
            width: 64,
            height: 32,
        };
        // (cell clicked, what is found)
        let cases = [
            ((0, 0), Some(drawn(1))),
            ((3, 1), Some(drawn(2))),
            ((5, 2), Some(drawn(2))),
            ((6, 0), None),
            ((0, 2), None),
        ];
        for (at, want) in cases {
            assert_eq!(
                drawn_at(&session, &pictures, at, None, |_| unreachable!()),
                want,
                "{at:?}"
            );
        }
        let terminal = Tab::Terminal(tsumugi_model::EnvironmentId::default(), 1);
        assert_eq!(
            drawn_at(&terminal, &pictures, (0, 0), None, |_| unreachable!()),
            None
        );
    }

    #[test]
    fn attached_prompts_use_their_actual_text_rows_instead_of_the_minimum() {
        assert_eq!(prompt_rows(1, true, 3, 12), 1);
        assert_eq!(prompt_rows(2, true, 3, 12), 2);
        assert_eq!(prompt_rows(5, true, 3, 12), 5);
        assert_eq!(prompt_rows(20, true, 3, 12), 12);
        assert_eq!(prompt_rows(0, true, 3, 12), 1);
        assert_eq!(prompt_rows(1, false, 3, 12), 3);
        assert_eq!(prompt_rows(20, false, 3, 12), 12);
    }

    #[test]
    fn the_prompt_s_lines_are_as_tall_as_its_rows_before_neovim_draws_them() {
        assert_eq!(lines_height(3, None, 17.0), 51.0);
        assert_eq!(lines_height(3, Some(0), 17.0), 51.0);
        assert_eq!(lines_height(3, Some(3), 17.0), 51.0);
        // A grid drawn taller for a moment is not cut.
        assert_eq!(lines_height(3, Some(5), 17.0), 85.0);
    }

    #[test]
    fn a_click_lands_on_the_cell_under_it() {
        assert_eq!(cell_at(0.0, 0.0, 8.0, 17.0), (0, 0));
        assert_eq!(cell_at(23.9, 34.0, 8.0, 17.0), (2, 2));
        // Past the left or the top, as a fractional pixel may be.
        assert_eq!(cell_at(-0.5, -0.5, 8.0, 17.0), (0, 0));
    }

    #[test]
    fn a_prompt_taller_than_it_shows_a_thumb_as_long_as_what_shows() {
        assert_eq!(scroll_thumb(0, 12, 12), None);
        assert_eq!(scroll_thumb(0, 12, 24), Some((0.0, 0.5)));
        assert_eq!(scroll_thumb(12, 12, 24), Some((0.5, 0.5)));
        // Never past the end of the bar.
        assert_eq!(scroll_thumb(20, 12, 24), Some((0.5, 0.5)));
    }

    #[test]
    fn a_wheel_scrolls_whole_lines_and_keeps_the_rest_for_the_next_turn() {
        // Down the page is towards the bottom, so back is up.
        assert_eq!(lines_back(0.0, -2.0), (2, 0.0));
        assert_eq!(lines_back(0.0, 0.6), (0, -0.6));
        let (n, rest) = lines_back(-0.6, 0.6);
        assert_eq!(n, -1);
        assert!((rest + 0.2).abs() < 1e-9, "{rest}");
    }

    #[test]
    fn the_menu_moves_only_as_far_as_the_choice_needs_to_stay_in_view() {
        // (shown from, chosen, items) -> shown from, ten at a time
        let table = [
            (0, Some(9), 20, 0),
            (0, Some(10), 20, 1),
            (1, Some(5), 20, 1),
            (5, Some(4), 20, 4),
            // Nothing chosen keeps the view; wrapping round goes to the end.
            (5, None, 20, 5),
            (0, Some(19), 20, 10),
            // Fewer items than before never leave the view past its end.
            (10, Some(2), 5, 0),
            (10, None, 12, 2),
        ];
        for (top, chosen, items, want) in table {
            assert_eq!(
                menu_top(top, chosen, items, 10),
                want,
                "{top} {chosen:?} {items}"
            );
        }
    }

    #[test]
    fn the_menu_sits_above_the_cursor_row_and_never_below_the_grid() {
        assert_eq!(menu_bottom(3, 1, 17.0), 2.0 * 17.0 + 8.0);
        // A grid that shrank while the menu was open.
        assert_eq!(menu_bottom(1, 2, 17.0), 8.0);
    }

    #[test]
    fn the_menu_fits_the_grid_as_close_to_the_cursor_as_possible() {
        for (cursor, width, expected) in [
            (40.0, 600.0, (40.0, 260.0, 520.0)),
            (500.0, 600.0, (340.0, 260.0, 260.0)),
            (100.0, 200.0, (0.0, 200.0, 200.0)),
        ] {
            assert_eq!(menu_span(cursor, width), expected, "{cursor} in {width}");
        }
    }

    #[test]
    fn only_the_upper_console_dims_the_prompt_and_a_choice_keeps_the_draft_legible() {
        assert_eq!(prompt_state(true, false, false), " focused");
        assert_eq!(prompt_state(true, true, false), " answering");
        assert_eq!(prompt_state(false, false, true), " dimmed");
        assert_eq!(prompt_state(false, true, true), " dimmed");
        assert_eq!(prompt_state(false, false, false), "");
    }
}
