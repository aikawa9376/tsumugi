//! The console panel: the console's settings, then the prompt's.
use super::widgets::Cx;
use crate::forms::parts::section;
use eframe::egui::Ui;
use std::sync::mpsc;
use tsumugi_core::{
    fonts,
    settings::{OptionAsAlt, Osc52, Settings, TerminalRenderer},
};

/// The weights a font is offered in.
const WEIGHTS: [(u16, &str); 9] = [
    (100, "Thin"),
    (200, "Extra light"),
    (300, "Light"),
    (400, "Regular"),
    (500, "Medium"),
    (600, "Semibold"),
    (700, "Bold"),
    (800, "Extra bold"),
    (900, "Black"),
];

/// The monospace families installed, read off the window's thread.
#[derive(Default)]
pub struct Fonts {
    reading: Option<mpsc::Receiver<Vec<String>>>,
    installed: Option<Vec<String>>,
}

impl Fonts {
    fn installed(&mut self, ctx: &eframe::egui::Context) -> Option<&[String]> {
        if self.installed.is_none() && self.reading.is_none() {
            let (send, receive) = mpsc::channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = send.send(tsumugi_window_shared::installed_fonts::installed());
                ctx.request_repaint();
            });
            self.reading = Some(receive);
        }
        if let Some(Ok(installed)) = self.reading.as_ref().map(mpsc::Receiver::try_recv) {
            self.installed = Some(installed);
            self.reading = None;
        }
        self.installed.as_deref()
    }
}

pub fn show(ui: &mut Ui, cx: &mut Cx<'_, '_>, now: &Settings, installed: &mut Fonts) {
    let theme = cx.theme();
    section(ui, theme, "Console");
    let renderers = [
        (TerminalRenderer::Builtin, "Built-in"),
        (TerminalRenderer::Vte, "VTE (Linux)"),
        (TerminalRenderer::Kitty, "kitty (Linux, X11)"),
    ];
    cx.choice(
        ui,
        "Terminal display",
        "kitty draws the focused session or terminal console; VTE draws terminal tabs. Switching keeps the running program. Images and Neovim GUI tabs use the built-in display.",
        now.console.renderer,
        renderers.map(|(r, name)| (r, name.to_string())),
        |s, r| s.console.renderer = r,
    );
    let installed = installed.installed(ui.ctx());
    let families = fonts::choices(installed, &now.font_family);
    cx.choice(
        ui,
        "Font",
        "The family the console and the prompt are drawn in, among the monospace ones installed and tsumugi's own, which stands behind any other for Nerd Font glyphs.",
        now.font_family.clone(),
        families.into_iter().map(|c| (c.value, c.label)),
        |s, family| s.font_family = family,
    );
    cx.number(
        ui,
        "Size",
        "In points; a line is as tall as the size needs.",
        now.font_size,
        |s, n| s.font_size = n,
    );
    let sides = [
        (OptionAsAlt::Both, "Both"),
        (OptionAsAlt::Left, "Left only"),
        (OptionAsAlt::Right, "Right only"),
        (OptionAsAlt::None, "Neither"),
    ];
    cx.choice(
        ui,
        "Option as Alt",
        "Which Option keys send Alt (Meta) to what runs in the console; the others type what macOS makes of the key.",
        now.console.option_as_alt,
        sides.map(|(side, name)| (side, name.to_string())),
        |s, side| s.console.option_as_alt = side,
    );
    cx.toggle(
        ui,
        "Terminal clipboard writes",
        "Allow programs to copy text up to 1 MiB with OSC 52. Programs cannot read the system clipboard through OSC 52.",
        now.console.osc52 == Osc52::Write,
        |s, on| s.console.osc52 = if on { Osc52::Write } else { Osc52::Disabled },
    );
    cx.toggle(
        ui,
        "Blinking cursor",
        "The console's cursor blinks when the program lets it.",
        now.console.cursor_blink,
        |s, on| s.console.cursor_blink = on,
    );
    let set = now.console.minimum_contrast;
    let mut contrasts = vec![
        (1., "Off".to_string()),
        (3., "Low (3:1)".to_string()),
        (4.5, "Medium (4.5:1)".to_string()),
        (7., "High (7:1)".to_string()),
    ];
    if !contrasts.iter().any(|(ratio, _)| *ratio == set) {
        contrasts.push((set, format!("{set}:1")));
    }
    cx.choice(
        ui,
        "Minimum contrast",
        "Text too close to its background is lightened or darkened until it can be read, in every colour a program uses.",
        set,
        contrasts,
        |s, ratio| s.console.minimum_contrast = ratio,
    );
    cx.toggle(
        ui,
        "Dim unfocused panes",
        "Where a tab shows two or more panes, the consoles without the keys fade a little.",
        now.console.dim_unfocused,
        |s, on| s.console.dim_unfocused = on,
    );
    cx.choice(
        ui,
        "Weight",
        "Bold text is drawn heavier than this.",
        now.font_weight,
        WEIGHTS.map(|(w, name)| (w, name.to_string())),
        |s, w| s.font_weight = w,
    );
    cx.toggle(
        ui,
        "Ligatures",
        "Join operators such as -> and => when the font supports it.",
        now.console.ligatures,
        |s, on| s.console.ligatures = on,
    );
    cx.text(
        ui,
        "OpenType features",
        "With ligatures on, use these four-character tags. Prefix a tag with - to disable it. Leave blank for calt and liga.",
        &now.console.font_features.join(", "),
        1,
        "calt, liga, ss01",
        |s, text| s.console.set_font_features(text),
    );
    super::neovim::show(ui, cx, "console");
    section(ui, theme, "Prompt");
    cx.number(
        ui,
        "Fewest lines",
        "The prompt is never shorter than this.",
        now.prompt_min_rows,
        |s, n| s.prompt_min_rows = n,
    );
    cx.number(
        ui,
        "Most lines",
        "Past this the prompt scrolls inside.",
        now.prompt_max_rows,
        |s, n| s.prompt_max_rows = n,
    );
    super::neovim::show(ui, cx, "prompt");
}
