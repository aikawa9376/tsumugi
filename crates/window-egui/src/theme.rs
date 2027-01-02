use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use eframe::egui::{
    self, Color32, FontFamily, FontId, Galley, Painter,
    containers::scroll_area::ScrollAreaOutput,
    text::{LayoutJob, TextWrapping},
};
use fontdb::{Database, Family, Query};
use tsumugi_core::icons::Icon;
use tsumugi_term::{Palette, Rgb};
use tsumugi_window_shared::themes;

pub struct Theme {
    pub palette: Palette,
    pub accent: Color32,
    pub quiet: Color32,
    tones: [Color32; 6],
    vars: HashMap<&'static str, Color32>,
}

/// A colour as the stylesheet writes it: `#rrggbb`, `#rgb` or `rgba(r,g,b,a)`.
fn css(value: &str) -> Option<Color32> {
    if let Some(hex) = value.strip_prefix('#') {
        let n = u32::from_str_radix(hex, 16).ok()?;
        let [_, r, g, b] = n.to_be_bytes();
        return match hex.len() {
            6 => Some(Color32::from_rgb(r, g, b)),
            3 => {
                let part = |shift: u32| ((n >> shift & 15) * 17) as u8;
                Some(Color32::from_rgb(part(8), part(4), part(0)))
            }
            _ => None,
        };
    }
    let mut parts = value.strip_prefix("rgba(")?.strip_suffix(')')?.split(',');
    let mut byte = || parts.next()?.trim().parse::<u8>().ok();
    let (r, g, b) = (byte()?, byte()?, byte()?);
    let alpha: f32 = parts.next()?.trim().parse().ok()?;
    Some(Color32::from_rgba_unmultiplied(
        r,
        g,
        b,
        (alpha * 255.).round() as u8,
    ))
}

/// `text` on one line, ending in an ellipsis where `width` ends.
pub fn line(
    painter: &Painter,
    text: &str,
    font: FontId,
    colour: Color32,
    width: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, colour);
    job.wrap = TextWrapping::truncate_at_width(width.max(0.));
    painter.layout_job(job)
}

/// Where the system keeps its colour emoji, and the face in that file. Set
/// once the fonts were read.
pub fn emoji_font() -> Option<(PathBuf, u32)> {
    EMOJI.get().cloned().flatten()
}
static EMOJI: OnceLock<Option<(PathBuf, u32)>> = OnceLock::new();

/// The colour of the kind of thing `icon` stands for. The icon alone carries
/// it: arrows and totals stay quiet, so that a state is what stands out.
pub fn kind(icon: Icon) -> Option<&'static str> {
    Some(match icon {
        Icon::LayoutDashboard => "--hue-project",
        Icon::Folder | Icon::FolderOpen | Icon::GitBranch => "--hue-repo",
        Icon::Message => "--hue-session",
        Icon::Terminal2 | Icon::World | Icon::Link => "--hue-port",
        Icon::File | Icon::FilePencil => "--hue-issue",
        _ => return None,
    })
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Bold".into()))
}

pub fn color(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

pub(crate) fn compact_scroll_margin(width: f32) -> egui::Margin {
    use crate::tokens::space;
    let right = if width <= 180. {
        space::BASE + space::XS
    } else {
        space::LG
    };
    egui::Margin {
        right: right as i8,
        ..Default::default()
    }
}

pub(crate) trait ScrollExt: Sized {
    fn show_scroll<R>(
        self,
        ui: &mut egui::Ui,
        theme: &Theme,
        add: impl FnOnce(&mut egui::Ui) -> R,
    ) -> ScrollAreaOutput<R> {
        self.show_scroll_viewport(ui, theme, |ui, _| add(ui))
    }

    fn show_scroll_viewport<R>(
        self,
        ui: &mut egui::Ui,
        theme: &Theme,
        add: impl FnOnce(&mut egui::Ui, egui::Rect) -> R,
    ) -> ScrollAreaOutput<R>;

    fn show_scroll_rows<R>(
        self,
        ui: &mut egui::Ui,
        theme: &Theme,
        row: f32,
        rows: usize,
        add: impl FnOnce(&mut egui::Ui, std::ops::Range<usize>) -> R,
    ) -> ScrollAreaOutput<R>;
}

// egui paints the handle from the parent Ui's widget strokes. Controls inside
// the viewport and after it must keep their own colours.
fn inked<R>(
    ui: &mut egui::Ui,
    theme: &Theme,
    show: impl FnOnce(&mut egui::Ui, std::sync::Arc<egui::Style>) -> R,
) -> R {
    let original = ui.style().clone();
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.fg_stroke.color = theme.var("--text-2");
    widgets.hovered.fg_stroke.color = theme.var("--text");
    widgets.active.fg_stroke.color = theme.var("--text");
    widgets.open.fg_stroke.color = theme.var("--text");
    let output = show(ui, original.clone());
    ui.set_style(original);
    output
}

impl ScrollExt for egui::ScrollArea {
    fn show_scroll_viewport<R>(
        self,
        ui: &mut egui::Ui,
        theme: &Theme,
        add: impl FnOnce(&mut egui::Ui, egui::Rect) -> R,
    ) -> ScrollAreaOutput<R> {
        inked(ui, theme, |ui, original| {
            self.show_viewport(ui, |ui, viewport| {
                ui.set_style(original);
                add(ui, viewport)
            })
        })
    }

    fn show_scroll_rows<R>(
        self,
        ui: &mut egui::Ui,
        theme: &Theme,
        row: f32,
        rows: usize,
        add: impl FnOnce(&mut egui::Ui, std::ops::Range<usize>) -> R,
    ) -> ScrollAreaOutput<R> {
        inked(ui, theme, |ui, original| {
            self.show_rows(ui, row, rows, |ui, range| {
                ui.set_style(original);
                add(ui, range)
            })
        })
    }
}

impl Theme {
    pub fn tone(&self, tone: tsumugi_core::standing::Tone) -> Color32 {
        use tsumugi_core::standing::Tone::*;
        self.tones[match tone {
            Working => 0,
            Attention => 1,
            Error => 2,
            Done => 3,
            Idle => 4,
            Dropped => 5,
        }]
    }
    /// The old window's colour of that name, so both windows look the same.
    pub fn var(&self, name: &str) -> Color32 {
        self.vars.get(name).copied().unwrap_or(self.quiet)
    }
    pub fn apply(ctx: &egui::Context, palette: &Palette) -> Self {
        let c = themes::colours(palette);
        let vars: HashMap<_, _> = themes::window(palette)
            .vars
            .iter()
            .filter_map(|(name, value)| Some((*name, css(value)?)))
            .collect();
        let var = |name: &str| vars.get(name).copied().unwrap_or(color(c.panel));
        let (theme, mut visuals) = if c.dark {
            (egui::Theme::Dark, egui::Visuals::dark())
        } else {
            (egui::Theme::Light, egui::Visuals::light())
        };
        visuals.panel_fill = color(c.panel);
        visuals.window_fill = color(c.panel);
        visuals.override_text_color = Some(color(c.text));
        visuals.hyperlink_color = color(c.accent);
        visuals.text_cursor.blink = false;
        visuals.selection.bg_fill = var("--select");
        visuals.selection.stroke.color = color(c.text);
        visuals.extreme_bg_color = var("--raised");
        visuals.text_edit_bg_color = Some(var("--raised"));
        visuals.widgets.noninteractive.bg_stroke.color = var("--divider");
        for (widget, fill) in [
            (&mut visuals.widgets.inactive, "--raised"),
            (&mut visuals.widgets.hovered, "--select"),
            (&mut visuals.widgets.active, "--select"),
            (&mut visuals.widgets.open, "--select"),
        ] {
            widget.bg_fill = var(fill);
            widget.weak_bg_fill = var(fill);
            widget.bg_stroke.color = var("--focus-line");
        }
        ctx.set_theme(theme);
        ctx.set_visuals_of(theme, visuals);
        ctx.global_style_mut(|style| {
            use crate::tokens::space;
            let bar = &mut style.spacing.scroll;
            bar.floating = true;
            bar.floating_width = space::SM;
            bar.bar_width = space::MD;
            bar.bar_outer_margin = space::MD / 2.;
            bar.floating_allocated_width = 0.;
            bar.handle_min_length = space::XXL;
            bar.foreground_color = true;
            bar.dormant_background_opacity = 0.;
            bar.active_background_opacity = 0.;
            bar.interact_background_opacity = 0.;
            bar.dormant_handle_opacity = 0.22;
            bar.active_handle_opacity = 0.42;
            bar.interact_handle_opacity = 0.72;
        });
        Self {
            palette: palette.clone(),
            accent: color(c.accent),
            quiet: color(c.quiet),
            tones: [
                color(palette.ansi[4]),
                color(palette.ansi[3]),
                color(palette.ansi[1]),
                color(palette.ansi[2]),
                color(c.quiet),
                var("--dropped"),
            ],
            vars,
        }
    }
}

/// The font of `id`, read from its file as it is needed rather than copied:
/// those for Japanese and for emoji are tens of megabytes.
fn mapped(db: &mut Database, id: fontdb::ID) -> Option<egui::FontData> {
    // SAFETY: a package replaces a font's file rather than write into it, so
    // what is mapped stays as it was read.
    let (data, index) = unsafe { db.make_shared_face_data(id) }?;
    Some(egui::FontData::from_blob(data, index))
}

// egui reads no WOFF2 and picks no weight out of a variable font.
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const INTER_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-Bold.ttf");

pub fn fonts(ctx: &egui::Context) {
    ctx.set_fonts(definitions());
}

fn definitions() -> egui::FontDefinitions {
    let mut db = Database::new();
    db.load_system_fonts();
    EMOJI.get_or_init(|| {
        let face = db.face(db.query(&Query {
            families: &[Family::Name("Noto Color Emoji")],
            ..Default::default()
        })?)?;
        match &face.source {
            fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => {
                Some((path.clone(), face.index))
            }
            fontdb::Source::Binary(_) => None,
        }
    });
    let mut fonts = egui::FontDefinitions::default();
    let mut install = |name: &str, families: &[Family<'_>], family: FontFamily| {
        let Some(id) = db.query(&Query {
            weight: if name.starts_with("Bold") {
                fontdb::Weight::BOLD
            } else {
                fontdb::Weight::NORMAL
            },
            families,
            ..Default::default()
        }) else {
            eprintln!("No system font found for {name}");
            return;
        };
        if let Some(data) = mapped(&mut db, id) {
            fonts.font_data.insert(name.into(), data.into());
            fonts
                .families
                .entry(family)
                .or_default()
                .insert(0, name.into());
        }
    };
    let japanese = [
        Family::Name("Noto Sans CJK JP"),
        Family::Name("Noto Sans JP"),
        Family::Name("Hiragino Sans"),
        Family::Name("IPAexGothic"),
        Family::Name("Yu Gothic"),
    ];
    let code = [
        Family::Monospace,
        Family::Name("Noto Sans Mono"),
        Family::Name("DejaVu Sans Mono"),
        Family::Name("Menlo"),
        Family::Name("Liberation Mono"),
    ];
    let mode = FontFamily::Name("Bold Code".into());
    install("Code", &code, FontFamily::Monospace);
    install("Bold Code", &code, mode.clone());
    // Each goes before those already there: Inter, Japanese, then the rest.
    let families = [
        Family::Name("Noto Sans"),
        Family::Name("DejaVu Sans"),
        Family::SansSerif,
    ];
    let bold = FontFamily::Name("Bold".into());
    install("Interface", &families, FontFamily::Proportional);
    install("Japanese", &japanese, FontFamily::Proportional);
    install("Bold", &families, bold.clone());
    install("Bold Japanese", &japanese, bold.clone());
    for (name, data, family) in [
        ("Inter", INTER, FontFamily::Proportional),
        ("Bold Inter", INTER_BOLD, bold.clone()),
    ] {
        let data = egui::FontData::from_static(data);
        fonts.font_data.insert(name.into(), data.into());
        let list = fonts.families.entry(family).or_default();
        list.insert(0, name.into());
    }
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    fonts.families.entry(bold).or_default().extend(fallback);
    if fonts.font_data.contains_key("Japanese") {
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("Japanese".into());
    }
    let fallback = fonts.families[&FontFamily::Monospace].clone();
    let mode = fonts.families.entry(mode).or_default();
    if fonts.font_data.contains_key("Bold Japanese") {
        mode.push("Bold Japanese".into());
    }
    mode.extend(fallback);
    // The marks of bots and what names hold, where no other font has them.
    for (name, family) in [
        ("Symbols", "Noto Sans Symbols"),
        ("Symbols 2", "Noto Sans Symbols 2"),
        ("Symbols 3", "Adwaita Sans"),
        ("Symbols 4", "DejaVu Sans"),
        // Last, as it draws in colours what the others draw as text.
        ("Emoji", "Noto Color Emoji"),
        ("Emoji 2", "Apple Color Emoji"),
    ] {
        let query = Query {
            families: &[Family::Name(family)],
            ..Default::default()
        };
        let Some(data) = db.query(&query).and_then(|id| mapped(&mut db, id)) else {
            continue;
        };
        fonts.font_data.insert(name.into(), data.into());
        for list in fonts.families.values_mut() {
            list.push(name.into());
        }
    }
    fonts
}

/// Adds a field that stands in a selected row, its selected text in a colour
/// apart from the row's.
pub fn in_row(
    ui: &mut egui::Ui,
    add: impl FnOnce(&mut egui::Ui) -> egui::Response,
) -> egui::Response {
    let visuals = ui.visuals();
    let ink = text_in_row(visuals.extreme_bg_color, visuals.hyperlink_color);
    let row = std::mem::replace(&mut ui.visuals_mut().selection.bg_fill, ink);
    let response = add(ui);
    ui.visuals_mut().selection.bg_fill = row;
    response
}

fn text_in_row(field: Color32, accent: Color32) -> Color32 {
    field.lerp_to_gamma(accent, 0.45)
}

/// How tall the cap of a key is.
const CAP: f32 = 20.;

/// Keys as the bindings write them, a cap for each of a sequence.
pub fn keycap(ui: &mut egui::Ui, keys: &str, theme: &Theme) {
    let chords = chords(ui, keys, theme);
    let wide = caps_width(&chords);
    // A size of its own: a frame would grow to the height of its row.
    let (rect, r) = ui.allocate_exact_size(egui::vec2(wide, CAP), egui::Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, keys));
    let (painter, edge) = (ui.painter(), theme.var("--line-strong"));
    let mut x = rect.left();
    for chord in chords {
        let size = egui::vec2(chord.size().x + 10., CAP);
        let cap = egui::Rect::from_min_size(egui::pos2(x, rect.top()), size);
        painter.rect_filled(cap, 4., edge);
        let mut top = cap.shrink(1.);
        top.max.y -= 1.;
        painter.rect_filled(top, 3., theme.var("--raised"));
        let ink = theme.var("--kbd-text");
        painter.galley(top.center() - chord.size() / 2., chord, ink);
        x = cap.right() + 4.;
    }
}

type Chords = Vec<std::sync::Arc<egui::Galley>>;

fn chords(ui: &egui::Ui, keys: &str, theme: &Theme) -> Chords {
    let chords = keys.split(' ').filter(|k| !k.is_empty()).map(|chord| {
        let font = FontId::monospace(10.);
        let ink = theme.var("--kbd-text");
        ui.painter().layout_no_wrap(chord.to_owned(), font, ink)
    });
    chords.collect()
}

fn caps_width(chords: &Chords) -> f32 {
    let gaps = 4. * chords.len().saturating_sub(1) as f32;
    chords.iter().map(|c| c.size().x + 10.).sum::<f32>() + gaps
}

/// How wide [`keycap`] draws these keys.
pub fn keycap_width(ui: &egui::Ui, keys: &str, theme: &Theme) -> f32 {
    caps_width(&chords(ui, keys, theme))
}

/// Keys and what they do, kept together where a row of them wraps.
pub fn hint(ui: &mut egui::Ui, keys: &str, does: &str, theme: &Theme) {
    let quiet = theme.var("--text-3");
    let font = FontId::proportional(12.);
    let does = ui.painter().layout_no_wrap(does.to_owned(), font, quiet);
    let wide = keycap_width(ui, keys, theme) + 6. + does.size().x;
    let (rect, r) = ui.allocate_exact_size(egui::vec2(wide, CAP), egui::Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, does.text()));
    let mut caps = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    keycap(&mut caps, keys, theme);
    let at = rect.right_center() - egui::vec2(does.size().x, does.size().y / 2.);
    ui.painter().galley(at, does, quiet);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_scroll_margin_spares_two_pixels_in_narrow_lists() {
        assert_eq!(compact_scroll_margin(180.).right, 10);
        assert_eq!(compact_scroll_margin(181.).right, 12);
    }

    #[test]
    fn scroll_colours_leave_controls_inside_and_after_the_list_unchanged() {
        let ctx = egui::Context::default();
        let theme = Theme::apply(&ctx, &Palette::default());
        let mut drawn = ctx.run_ui(egui::RawInput::default(), |ui| {
            let before = ui.visuals().widgets.clone();
            egui::ScrollArea::vertical().show_scroll(ui, &theme, |ui| {
                assert_eq!(ui.visuals().widgets, before);
            });
            assert_eq!(ui.visuals().widgets, before);
        });
        drawn.textures_delta.clear();
    }

    #[test]
    fn floating_scrollbars_leave_the_content_width_unchanged() {
        let ctx = egui::Context::default();
        Theme::apply(&ctx, &Palette::default());
        let bar = ctx.global_style().spacing.scroll;
        assert!(bar.floating && bar.foreground_color);
        assert_eq!(bar.floating_allocated_width, 0.);
        assert_eq!(
            (bar.floating_width, bar.bar_width, bar.bar_outer_margin),
            (4., 6., 3.)
        );
        assert_eq!(bar.handle_min_length, 24.);
        assert_eq!(
            [
                bar.dormant_background_opacity,
                bar.active_background_opacity,
                bar.interact_background_opacity
            ],
            [0.; 3]
        );
    }

    #[test]
    fn selected_text_stands_out_inside_the_selected_row() {
        let ctx = egui::Context::default();
        let theme = Theme::apply(&ctx, &Palette::default());
        let selection = text_in_row(theme.var("--raised"), theme.accent);
        assert_ne!(selection, theme.var("--select"));
        assert_ne!(selection, theme.var("--raised"));
    }

    #[test]
    fn every_colour_this_window_names_is_one_of_the_old_windows() {
        let theme = Theme::apply(&egui::Context::default(), &Palette::default());
        let source = [
            include_str!("theme.rs"),
            include_str!("shell.rs"),
            include_str!("tabs/split.rs"),
            include_str!("sidebar/filter.rs"),
            include_str!("conversation/mod.rs"),
            include_str!("conversation/view.rs"),
            include_str!("conversation/prompt.rs"),
            include_str!("pictures.rs"),
            include_str!("sidebar/mod.rs"),
            include_str!("sidebar/row.rs"),
            include_str!("tabs/mod.rs"),
            include_str!("tabs/bar.rs"),
            include_str!("chrome/header.rs"),
            include_str!("chrome/status_bar.rs"),
            include_str!("chrome/menu.rs"),
            include_str!("chrome/picker.rs"),
            include_str!("chrome/banner.rs"),
            include_str!("conversation/draft.rs"),
            include_str!("conversation/inline.rs"),
            include_str!("conversation/view.rs"),
            include_str!("markdown.rs"),
            include_str!("details/mod.rs"),
            include_str!("details/rows.rs"),
            include_str!("review/mod.rs"),
            include_str!("browser/toolbar.rs"),
        ]
        .concat();
        let names: Vec<_> = source
            .split("var(\"")
            .skip(1)
            .filter_map(|rest| rest.split_once('"'))
            .map(|(name, _)| name)
            .filter(|name| name.starts_with("--"))
            .collect();
        assert!(names.len() > 5);
        for name in names {
            assert!(theme.vars.contains_key(name), "{name}");
        }
    }

    #[test]
    fn mode_font_falls_back_to_the_code_fonts() {
        let fonts = definitions();
        let mode = &fonts.families[&FontFamily::Name("Bold Code".into())];
        assert!(mode.ends_with(&fonts.families[&FontFamily::Monospace]));
    }

    #[test]
    fn bold_code_draws_japanese_in_bold() {
        let fonts = definitions();
        let list = &fonts.families[&FontFamily::Name("Bold Code".into())];
        let at = |name: &str| list.iter().position(|n| n == name);
        // Which of the system's fonts are there depends on the machine.
        if fonts.font_data.contains_key("Bold Japanese") {
            let bold = at("Bold Japanese").unwrap();
            assert!(at("Bold Code") < Some(bold));
            assert!(at("Japanese").is_none_or(|plain| bold < plain));
        }
    }

    #[test]
    fn latin_is_drawn_in_inter_and_colour_emoji_come_last() {
        let fonts = definitions();
        for (family, first) in [
            (FontFamily::Proportional, "Inter"),
            (FontFamily::Name("Bold".into()), "Bold Inter"),
        ] {
            let list = &fonts.families[&family];
            assert_eq!(list[0], first);
            let at = |name: &str| list.iter().position(|n| n == name);
            // Which of the system's fonts are there depends on the machine.
            if let (Some(japanese), Some(other)) = (at("Japanese"), at("Interface")) {
                assert!(japanese < other);
            }
            if let Some(emoji) = at("Emoji") {
                assert!(list[emoji..].iter().all(|n| n.starts_with("Emoji")));
            }
        }
    }

    #[test]
    fn work_that_was_dropped_looks_unlike_idle_work() {
        use tsumugi_core::standing::Tone;
        let theme = Theme::apply(&egui::Context::default(), &Palette::default());
        assert_ne!(theme.tone(Tone::Dropped), theme.tone(Tone::Idle));
    }

    #[test]
    fn a_colour_is_read_as_the_stylesheet_writes_it() {
        assert_eq!(css("#102030"), Some(Color32::from_rgb(16, 32, 48)));
        assert_eq!(css("#fff"), Some(Color32::WHITE));
        assert_eq!(css("rgba(0,0,0,0.5)"), Some(Color32::from_black_alpha(128)));
        assert_eq!(css("red"), None);
    }

    #[test]
    fn the_kinds_of_things_have_colours_of_their_own_and_arrows_none() {
        let theme = Theme::apply(&egui::Context::default(), &Palette::default());
        let kinds = [Icon::Folder, Icon::Message, Icon::Terminal2, Icon::File].map(kind);
        let colours: std::collections::HashSet<_> =
            kinds.iter().map(|name| theme.vars[name.unwrap()]).collect();
        assert_eq!(colours.len(), kinds.len());
        assert!(theme.vars.contains_key("--hue-project"));
        assert_eq!(kind(Icon::ChevronDown), None);
    }
}
