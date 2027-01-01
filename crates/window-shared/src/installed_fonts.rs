//! The monospace font families installed on this machine, for the console to
//! be drawn in.

use tsumugi_core::fonts::{equal_widths, monospace_families};

/// The fonts a console takes what its own font lacks from, in turn, before any
/// other. The renderer keeps some sixty of those installed, by the system's
/// order, and where more are the emoji's own is dropped: emoji stay blank.
/// Those before it draw as text what is no emoji unless asked for as one.
pub const CONSOLE_FALLBACKS: &[&str] = &[
    "Noto Sans Mono CJK JP",
    "Adwaita Mono",
    "Noto Sans Symbols",
    "Noto Sans Symbols 2",
    "Noto Color Emoji",
];

/// The monospace families installed on this machine, as the system names
/// them. Reads every font the system has, so it is slow enough to keep off
/// the window's thread.
pub fn installed() -> Vec<String> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    monospace_families(db.faces().filter_map(|f| {
        let mono = f.monospaced
            || db
                .with_face_data(f.id, |data, index| {
                    ttf_parser::Face::parse(data, index).is_ok_and(|face| draws_equal_cells(&face))
                })
                .unwrap_or(false);
        Some((f.families.first()?.0.as_str(), mono))
    }))
}

/// Whether `face` draws every letter and digit as wide, which is what the
/// console's grid needs. The font's own fixed-pitch flag is not enough:
/// Monaco, for one, leaves it unset.
fn draws_equal_cells(face: &ttf_parser::Face) -> bool {
    equal_widths(
        ('0'..='9')
            .chain('A'..='Z')
            .chain('a'..='z')
            .map(|c| face.glyph_index(c).and_then(|g| face.glyph_hor_advance(g))),
    )
}

/// Files for a private primary family. An empty list leaves discovery
/// entirely to the platform, including its aliases and variable instances.
pub fn console_faces(family: &str, weight: u16) -> Vec<std::path::PathBuf> {
    if family.is_empty() {
        static BUNDLE: std::sync::OnceLock<Vec<std::path::PathBuf>> = std::sync::OnceLock::new();
        let files = BUNDLE.get_or_init(|| {
            let dir = tsumugi_model::paths::state_dir()
                .join("tsumugi")
                .join("fonts");
            unpack(&dir).unwrap_or_default()
        });
        return bundled(files, weight);
    }
    if weight == 400 {
        return Vec::new();
    }
    use fontdb::{Database, Family, Query, Source, Style, Weight};
    static SYSTEM: std::sync::OnceLock<Database> = std::sync::OnceLock::new();
    let db = SYSTEM.get_or_init(|| {
        let mut db = Database::new();
        db.load_system_fonts();
        db
    });
    let mut files = Vec::new();
    for w in [weight, weight.max(700)] {
        for style in [Style::Normal, Style::Italic] {
            let Some(id) = db.query(&Query {
                families: &[Family::Name(family)],
                weight: Weight(w),
                style,
                ..Default::default()
            }) else {
                return Vec::new();
            };
            let Some(face) = db.face(id) else {
                return Vec::new();
            };
            if files.is_empty() && face.weight == Weight::NORMAL {
                return Vec::new();
            }
            let (Source::File(path) | Source::SharedFile(path, _)) = &face.source else {
                return Vec::new();
            };
            if !files.contains(path) {
                files.push(path.clone());
            }
        }
    }
    files
}

/// The faces of `files` for `weight`, which are regular, italic, bold and both.
fn bundled(files: &[std::path::PathBuf], weight: u16) -> Vec<std::path::PathBuf> {
    let skipped = if weight > 500 { 2 } else { 0 };
    files.iter().skip(skipped).cloned().collect()
}

/// Put the fonts built in into `dir`, once for each version of them: the
/// renderer takes files.
fn unpack(dir: &std::path::Path) -> std::io::Result<Vec<std::path::PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut files = Vec::new();
    for (style, bytes) in [
        (
            "Regular",
            include_bytes!("../../../assets/fonts/JetBrainsMonoNerdFontMono-Regular.woff2")
                .as_slice(),
        ),
        (
            "Italic",
            include_bytes!("../../../assets/fonts/JetBrainsMonoNerdFontMono-Italic.woff2")
                .as_slice(),
        ),
        (
            "Bold",
            include_bytes!("../../../assets/fonts/JetBrainsMonoNerdFontMono-Bold.woff2").as_slice(),
        ),
        (
            "BoldItalic",
            include_bytes!("../../../assets/fonts/JetBrainsMonoNerdFontMono-BoldItalic.woff2")
                .as_slice(),
        ),
    ] {
        let file = dir.join(format!("{style}-{}.ttf", bytes.len()));
        if !file.exists() {
            let data = wuff::decompress_woff2(bytes)
                .map_err(|_| std::io::Error::other("a font built in cannot be read"))?;
            // Whole or not at all: another window may be starting too.
            let mut whole = tempfile::NamedTempFile::new_in(dir)?;
            std::io::Write::write_all(&mut whole, &data)?;
            whole.persist(&file)?;
        }
        files.push(file);
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_faces_keep_nerd_icons_and_switch_to_bold_above_medium() {
        let dir = tempfile::tempdir().unwrap();
        let files = unpack(dir.path()).unwrap();
        assert_eq!(unpack(dir.path()).unwrap(), files);
        let regular = bundled(&files, 400);
        let bold = bundled(&files, 600);
        assert_eq!(regular.len(), 4);
        assert_eq!(bold, regular[2..]);
        for (index, file) in regular.iter().enumerate() {
            let data = std::fs::read(file).unwrap();
            let face = ttf_parser::Face::parse(&data, 0).unwrap();
            assert!(face.glyph_index('\u{e0b0}').is_some());
            assert_eq!(face.is_bold(), index >= 2);
            assert_eq!(face.is_italic(), index % 2 == 1);
        }
    }

    #[test]
    fn named_console_at_normal_weight_keeps_native_font_discovery() {
        assert!(console_faces("Liga Plemol Console NF", 400).is_empty());
    }

    #[test]
    fn tsumugi_s_own_font_draws_equal_cells() {
        let font = include_bytes!("../../../assets/fonts/JetBrainsMonoNerdFontMono-Regular.woff2");
        let ttf = wuff::decompress_woff2(font).unwrap();
        let face = ttf_parser::Face::parse(&ttf, 0).unwrap();
        assert!(draws_equal_cells(&face));
    }
}
