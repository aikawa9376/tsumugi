//! An optional native display for terminal tabs. The terminal host still owns
//! the screen and input modes; changing the display never starts a program.

use dioxus::prelude::*;
use tsumugi_core::content::Tab;
use tsumugi_term::Size;

#[derive(Clone, Copy)]
pub(crate) struct NativeSize(Signal<Option<(Tab, Size)>>);

/// Subscribes to the native size, independently of the page font's metrics.
pub(crate) fn size_for(tab: &Tab) -> Option<Size> {
    let size = try_consume_context::<NativeSize>()?;
    display_size(size.0.read().as_ref(), tab, || false)
}

fn display_size(
    shown: Option<&(Tab, Size)>,
    tab: &Tab,
    switching: impl FnOnce() -> bool,
) -> Option<Size> {
    let (current, size) = shown?;
    (current == tab || switching()).then_some(*size)
}

/// The overlay stays up while the page measures its next console. Its cell
/// metrics can place the caret meanwhile, but must never resize the new PTY.
pub(crate) fn paint_size(
    app: crate::bridge::AppCtx,
    hub: &crate::console::Hub,
    tab: &Tab,
    pane: &tsumugi_term::Pane,
) -> Option<Size> {
    let size = try_consume_context::<NativeSize>()?;
    display_size(size.0.read().as_ref(), tab, || {
        eligible(app, hub, Some(tab), Some(pane))
    })
}

fn eligible(
    app: crate::bridge::AppCtx,
    hub: &crate::console::Hub,
    tab: Option<&Tab>,
    pane: Option<&tsumugi_term::Pane>,
) -> bool {
    #[cfg(unix)]
    if tab.is_some_and(|t| hub.gui(t).is_some()) {
        return false;
    }
    #[cfg(not(unix))]
    let _ = hub;
    let renderer = app.config.peek().settings.console.renderer;
    let conversation = app.content.peek().reading_conversation();
    #[cfg(target_os = "linux")]
    let (renderer, on_gpu) = (
        gpu::renderer(renderer),
        !conversation && gpu::requested(renderer, tab),
    );
    #[cfg(not(target_os = "linux"))]
    let on_gpu = false;
    (on_gpu || presents(renderer, tab, conversation))
        && pane.is_some_and(|p| p.pictures().is_empty() && !p.exited())
        && !app.console.peek().reading
        && app.held().is_empty()
        && app.content.peek().drag.is_none()
        && app.content.peek().moving.is_none()
        && app.chrome.peek().panels.drag.is_none()
}

#[cfg(target_os = "linux")]
mod gpu;
#[cfg(target_os = "linux")]
mod kitty;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use kitty::available as kitty_available;
#[cfg(target_os = "linux")]
pub(crate) use kitty::display as kitty_display;
#[cfg(target_os = "linux")]
pub(crate) use linux::{available, use_native_layer};

#[cfg(not(target_os = "linux"))]
pub(crate) fn available() -> Result<(), String> {
    Err("VTE is available on Linux only".into())
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn kitty_available() -> Result<(), String> {
    Err("Embedded kitty is available on Linux with X11/XWayland only".into())
}

/// The GDK backends a window whose consoles `renderer` draws opens with, given
/// the X server `display` names: kitty's window is embedded through X11,
/// which a Wayland window cannot hold. Without an X server, opening through
/// X11 would leave no window at all.
#[cfg(any(target_os = "linux", test))]
fn backends(
    renderer: tsumugi_core::settings::TerminalRenderer,
    display: Option<&std::ffi::OsStr>,
) -> Option<&'static str> {
    let reachable = display.is_some_and(|d| !d.is_empty());
    (renderer == tsumugi_core::settings::TerminalRenderer::Kitty && reachable).then_some("x11")
}

/// Opens this window through X11 when kitty is to draw its consoles. GDK
/// reads this once, as the window opens, so it must come first.
#[cfg(target_os = "linux")]
pub(crate) fn choose_backend() {
    let Some(preferences) = crate::client_settings::chosen() else {
        return;
    };
    if let Some(chosen) = backends(
        preferences.console.renderer,
        std::env::var_os("DISPLAY").as_deref(),
    ) {
        // Only this process: the work it starts keeps the user's backend.
        gtk::gdk::set_allowed_backends(chosen);
    }
}

fn presents(
    renderer: tsumugi_core::settings::TerminalRenderer,
    tab: Option<&Tab>,
    conversation: bool,
) -> bool {
    use tsumugi_core::settings::TerminalRenderer::{Kitty, Vte};
    // A conversation is drawn by the page in the console's place.
    !conversation
        && matches!(
            (renderer, tab),
            (Kitty, Some(Tab::Session(..) | Tab::Terminal(..))) | (Vte, Some(Tab::Terminal(..)))
        )
}

/// What the page's script says of the focused console.
#[cfg(any(target_os = "linux", test))]
#[derive(serde::Deserialize, Debug, PartialEq)]
#[serde(tag = "event", rename_all = "lowercase")]
enum Message {
    /// The console's rectangle in CSS pixels, and what a banner covers of
    /// it, relative to it; `None` for a console the page does not hold.
    Layout {
        rect: Option<[f64; 4]>,
        cover: Option<[f64; 4]>,
    },
    /// The page's window regained the keyboard focus.
    Focus,
}

/// The console's rectangle and what a banner covers of it, in the window's
/// pixels.
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Copy, PartialEq, Debug)]
struct Reading {
    rect: [f64; 4],
    cover: Option<[f64; 4]>,
}

#[cfg(any(target_os = "linux", test))]
impl Reading {
    /// `None` when the page holds no console to draw in, or one too small to
    /// hold a cell, such as the page's own layout caught half way.
    fn of(rect: Option<[f64; 4]>, cover: Option<[f64; 4]>, zoom: f64) -> Option<Self> {
        let rect = rect.filter(|r| r.iter().all(|v| v.is_finite()) && r[2] > 1.0 && r[3] > 1.0)?;
        let cover = cover
            .filter(|c| c.iter().all(|v| v.is_finite()) && c[2] > 0.0 && c[3] > 0.0)
            .map(|c| c.map(|v| v * zoom));
        Some(Self {
            rect: rect.map(|v| v * zoom),
            cover,
        })
    }
}

/// How long the page may hold no usable console before the display leaves
/// it: the page redraws its layout in steps, and a display hidden for one of
/// them shows as a flash.
#[cfg(any(target_os = "linux", test))]
const GRACE: std::time::Duration = std::time::Duration::from_millis(300);

/// Tells a console that is gone for good from one the page is redrawing.
#[cfg(any(target_os = "linux", test))]
#[derive(Default)]
struct Grace {
    since: Option<std::time::Instant>,
}

#[cfg(any(target_os = "linux", test))]
impl Grace {
    fn found(&mut self) {
        self.since = None;
    }
    /// Whether the console has been missing for the whole grace, as of `now`.
    fn lost(&mut self, now: std::time::Instant) -> bool {
        now.duration_since(*self.since.get_or_insert(now)) >= GRACE
    }
    /// Whether a miss is being given its grace.
    fn waiting(&self) -> bool {
        self.since.is_some()
    }
}

#[cfg(any(target_os = "linux", test))]
fn frame(screen: &tsumugi_term::Screen, focused: bool) -> String {
    use std::fmt::Write as _;
    let mut out = String::from("\x1b[?25l\x1b[0m");
    let bg = screen.background;
    let _ = write!(out, "\x1b[48;2;{};{};{}m", bg.r, bg.g, bg.b);
    for row in 0..screen.rows {
        let _ = write!(out, "\x1b[{};1H\x1b[2K", row + 1);
        let Some(line) = screen.lines.get(row) else {
            continue;
        };
        let mut col = 0;
        for run in &line.runs {
            let style = run.style;
            let bg = style.bg.unwrap_or(screen.background);
            let fg = style.fg;
            // Place runs at the host's columns despite font fallback widths.
            let _ = write!(
                out,
                "\x1b[{};{}H\x1b[0m\x1b[38;2;{};{};{}m\x1b[48;2;{};{};{}m",
                row + 1,
                col + 1,
                fg.r,
                fg.g,
                fg.b,
                bg.r,
                bg.g,
                bg.b
            );
            for (on, code) in [
                (style.bold, 1),
                (style.italic, 3),
                (style.underline(), 4),
                (style.strike, 9),
            ] {
                if on {
                    let _ = write!(out, "\x1b[{code}m");
                }
            }
            out.extend(
                run.text
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c }),
            );
            col += run.width;
        }
        let _ = write!(out, "\x1b[0m\x1b[48;2;{};{};{}m", bg.r, bg.g, bg.b);
    }
    if let Some(cursor) = screen.cursor.filter(|_| focused) {
        let shape = match cursor.shape {
            tsumugi_term::CursorShape::Block => 2,
            tsumugi_term::CursorShape::Underline => 4,
            tsumugi_term::CursorShape::Beam => 6,
        } - u8::from(cursor.blink);
        let _ = write!(
            out,
            "\x1b[{};{}H\x1b[{shape} q\x1b[?25h",
            cursor.row + 1,
            cursor.col + 1
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_term::{Cursor, CursorShape, Line, Palette, Run, Screen, Style};

    #[test]
    fn only_paint_can_borrow_the_visible_display_during_a_switch() {
        let env = tsumugi_model::EnvironmentId::unbound();
        let first = Tab::Session(env.clone(), "one".into());
        let next = Tab::Session(env, "two".into());
        let size = Size::new(80, 24);
        let shown = Some((first.clone(), size));
        assert_eq!(display_size(None, &next, || true), None);
        assert_eq!(
            display_size(shown.as_ref(), &first, || unreachable!()),
            Some(size)
        );
        assert_eq!(display_size(shown.as_ref(), &next, || false), None);
        assert_eq!(display_size(shown.as_ref(), &next, || true), Some(size));
    }

    #[test]
    fn a_window_drawing_with_kitty_opens_through_x11_when_an_x_server_is_there() {
        use std::ffi::OsStr;
        use tsumugi_core::settings::TerminalRenderer::{Builtin, Kitty, Vte};
        let display = Some(OsStr::new(":0"));
        assert_eq!(backends(Kitty, display), Some("x11"));
        assert_eq!(
            backends(Kitty, None),
            None,
            "without an X server it stays where GDK puts it"
        );
        assert_eq!(backends(Kitty, Some(OsStr::new(""))), None);
        assert_eq!(backends(Builtin, display), None);
        assert_eq!(
            backends(Vte, display),
            None,
            "VTE also draws in a Wayland window"
        );
    }

    #[test]
    fn kitty_presents_agent_sessions_and_terminals_without_covering_other_content() {
        use tsumugi_core::settings::TerminalRenderer::{Builtin, Kitty, Vte};
        let environment = tsumugi_model::EnvironmentId::unbound();
        let session = Tab::Session(environment.clone(), "agent".into());
        let terminal = Tab::Terminal(environment.clone(), 1);
        let draft = Tab::draft(environment, "/repo");
        assert!(presents(Kitty, Some(&session), false));
        assert!(presents(Kitty, Some(&terminal), false));
        assert!(!presents(Kitty, Some(&draft), false));
        assert!(!presents(Kitty, None, false));
        assert!(!presents(Vte, Some(&session), false));
        assert!(presents(Vte, Some(&terminal), false));
        assert!(!presents(Builtin, Some(&session), false));
        assert!(!presents(Builtin, Some(&terminal), false));
    }

    #[test]
    fn a_session_whose_conversation_is_shown_is_not_presented_natively() {
        use tsumugi_core::settings::TerminalRenderer::Kitty;
        let session = Tab::Session(tsumugi_model::EnvironmentId::unbound(), "agent".into());
        assert!(presents(Kitty, Some(&session), false));
        assert!(!presents(Kitty, Some(&session), true));
    }

    #[test]
    fn a_console_missing_for_a_moment_is_given_its_grace_and_only_one_missing_throughout_is_lost() {
        use std::time::{Duration, Instant};
        let t = Instant::now();
        let mut grace = Grace::default();
        assert!(!grace.waiting());
        assert!(!grace.lost(t));
        assert!(grace.waiting());
        assert!(!grace.lost(t + Duration::from_millis(100)));
        assert!(!grace.lost(t + GRACE - Duration::from_millis(1)));
        assert!(grace.lost(t + GRACE));
        grace.found();
        assert!(!grace.waiting());
        assert!(
            !grace.lost(t + Duration::from_secs(5)),
            "a miss after a find starts its own grace"
        );
        assert!(!grace.lost(t + Duration::from_secs(5) + Duration::from_millis(299)));
        assert!(grace.lost(t + Duration::from_secs(5) + GRACE));
    }

    #[test]
    fn a_reading_is_the_page_s_console_in_the_window_s_pixels_or_nothing_usable() {
        let rect = Some([10.0, 20.0, 300.0, 200.0]);
        let cover = Some([0.0, 0.0, 300.0, 20.0]);
        assert_eq!(
            Reading::of(rect, cover, 2.0),
            Some(Reading {
                rect: [20.0, 40.0, 600.0, 400.0],
                cover: Some([0.0, 0.0, 600.0, 40.0]),
            })
        );
        assert_eq!(Reading::of(rect, None, 1.0).unwrap().cover, None);
        assert_eq!(
            Reading::of(rect, Some([0.0, 0.0, 0.0, 20.0]), 1.0)
                .unwrap()
                .cover,
            None,
            "an empty banner covers nothing"
        );
        for rect in [
            None,
            Some([0.0, 0.0, 1.0, 200.0]),
            Some([0.0, 0.0, 300.0, 0.0]),
            Some([0.0, f64::NAN, 300.0, 200.0]),
            Some([0.0, 0.0, f64::INFINITY, 200.0]),
        ] {
            assert_eq!(Reading::of(rect, None, 1.0), None, "{rect:?}");
        }
    }

    #[test]
    fn the_page_s_messages_are_a_layout_or_a_focus() {
        let layout: Message =
            serde_json::from_str(r#"{"event":"layout","rect":[1,2,3,4],"cover":null}"#).unwrap();
        assert_eq!(
            layout,
            Message::Layout {
                rect: Some([1.0, 2.0, 3.0, 4.0]),
                cover: None
            }
        );
        let gone: Message =
            serde_json::from_str(r#"{"event":"layout","rect":null,"cover":null}"#).unwrap();
        assert_eq!(
            gone,
            Message::Layout {
                rect: None,
                cover: None
            }
        );
        let focus: Message = serde_json::from_str(r#"{"event":"focus"}"#).unwrap();
        assert_eq!(focus, Message::Focus);
        assert!(serde_json::from_str::<Message>(r#"{"event":"other"}"#).is_err());
    }

    fn sample() -> Screen {
        let palette = Palette::default();
        Screen {
            cols: 8,
            rows: 2,
            lines: vec![
                Line {
                    runs: vec![Run {
                        text: "日本\x1b".into(),
                        width: 5,
                        wide: true,
                        apart: true,
                        style: Style {
                            fg: palette.foreground,
                            bg: None,
                            bold: true,
                            italic: true,
                            underline_style: Some(tsumugi_term::UnderlineStyle::Single),
                            underline_color: None,
                            strike: true,
                        },
                    }],
                },
                Line { runs: vec![] },
            ],
            cursor: Some(Cursor {
                row: 1,
                col: 2,
                shape: CursorShape::Beam,
                blink: false,
            }),
            caret: Some((1, 2)),
            background: palette.background,
        }
    }

    #[test]
    fn repaint_clears_old_text_preserves_styles_and_does_not_interpret_cells_as_controls() {
        let rendered = frame(&sample(), true);
        assert!(rendered.contains("日本 "));
        assert!(rendered.contains("\x1b[38;2;"));
        assert!(rendered.contains("\x1b[1m"));
        assert!(rendered.contains("\x1b[3m"));
        assert!(rendered.contains("\x1b[4m"));
        assert!(rendered.contains("\x1b[9m"));
        assert!(
            rendered.contains("\x1b[2;1H\x1b[2K"),
            "an empty row erases what it held"
        );
        assert!(rendered.contains("\x1b[2;3H\x1b[6 q\x1b[?25h"));
        assert!(
            !rendered.contains('\n'),
            "painting the last row must not scroll it"
        );
    }

    #[test]
    fn an_unfocused_display_hides_its_cursor_without_moving_the_programs_cursor() {
        let screen = sample();
        assert!(!frame(&screen, false).contains("\x1b[?25h"));
        assert_eq!(screen.cursor.unwrap().col, 2);
    }
}
