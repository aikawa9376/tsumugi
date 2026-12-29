use eframe::egui::{self, Color32, FontFamily};
use fontdb::{Database, Family, Query};
use tsumugi_term::{Palette, Rgb};
use tsumugi_window_shared::themes;

pub mod portrait {
    pub const TAB: f32 = 18.0;
    pub const ROW: f32 = 20.0;
    pub const DETAIL: f32 = 28.0;
    pub const HERO: f32 = 48.0;
}

pub struct Theme {
    pub accent: Color32,
    pub quiet: Color32,
}

fn color(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

impl Theme {
    pub fn apply(ctx: &egui::Context, palette: &Palette) -> Self {
        let c = themes::colours(palette);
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
        ctx.set_theme(theme);
        ctx.set_visuals_of(theme, visuals);
        Self {
            accent: color(c.accent),
            quiet: color(c.quiet),
        }
    }
}

pub fn fonts(ctx: &egui::Context) {
    let mut db = Database::new();
    db.load_system_fonts();
    let mut fonts = egui::FontDefinitions::default();
    let mut install = |name: &str, families: &[Family<'_>], family: FontFamily| {
        let Some(id) = db.query(&Query {
            families,
            ..Default::default()
        }) else {
            eprintln!("No system font found for {name}");
            return;
        };
        if let Some(data) = db.with_face_data(id, |bytes, index| {
            let mut data = egui::FontData::from_owned(bytes.to_vec());
            data.index = index;
            data
        }) {
            fonts.font_data.insert(name.into(), data.into());
            fonts
                .families
                .entry(family)
                .or_default()
                .insert(0, name.into());
        }
    };
    install(
        "Japanese",
        &[
            Family::Name("Noto Sans CJK JP"),
            Family::Name("Noto Sans JP"),
            Family::Name("Hiragino Sans"),
            Family::Name("IPAexGothic"),
            Family::Name("Yu Gothic"),
        ],
        FontFamily::Proportional,
    );
    install(
        "Code",
        &[
            Family::Monospace,
            Family::Name("DejaVu Sans Mono"),
            Family::Name("Menlo"),
            Family::Name("Liberation Mono"),
        ],
        FontFamily::Monospace,
    );
    if fonts.font_data.contains_key("Japanese") {
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("Japanese".into());
    }
    ctx.set_fonts(fonts);
}
