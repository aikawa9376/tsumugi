//! Colour emoji. egui draws glyphs in one colour, so an emoji leaves a gap of
//! its width in the text and its picture from the system's font is laid there.
use eframe::egui::{Color32, ColorImage, FontId, Painter, Pos2, Rect, TextureHandle, pos2, vec2};
use std::{borrow::Cow, collections::HashMap, path::PathBuf};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme;

/// One em wide in the fonts that hold it, and no emoji itself.
const GAP: char = '\u{3000}';
/// The largest picture asked of the font, in pixels.
const LARGEST: u16 = 136;

pub struct Emoji {
    font: Option<(PathBuf, u32)>,
    /// By the height drawn, in pixels: each is made at its own size to stay sharp.
    kept: HashMap<(char, u32), Option<TextureHandle>>,
}

impl Default for Emoji {
    fn default() -> Self {
        Self {
            font: theme::emoji_font(),
            kept: HashMap::new(),
        }
    }
}

/// The character an emoji is drawn by; none for what a text font draws.
fn drawn_by(grapheme: &str) -> Option<char> {
    let first = grapheme.chars().next()?;
    let pictured = matches!(first, '\u{1f000}'..='\u{1faff}')
        || (!first.is_ascii() && grapheme.contains('\u{fe0f}'));
    pictured.then_some(first)
}

/// `text` without its emoji, where only plain text can be drawn.
pub fn plain(text: &str) -> String {
    let kept: String = text
        .graphemes(true)
        .filter(|g| drawn_by(g).is_none())
        .collect();
    kept.trim().to_owned()
}

/// `text` with a gap for each emoji, and what stands at each gap in turn.
pub(crate) fn gapped(text: &str) -> (Cow<'_, str>, Vec<Option<char>>) {
    if text.is_ascii() || !text.graphemes(true).any(|g| drawn_by(g).is_some()) {
        return (Cow::Borrowed(text), Vec::new());
    }
    let mut out = String::with_capacity(text.len());
    let mut at = Vec::new();
    for g in text.graphemes(true) {
        match drawn_by(g) {
            Some(c) => {
                out.push(GAP);
                at.push(Some(c));
            }
            None => {
                at.extend(g.chars().filter(|c| *c == GAP).map(|_| None));
                out.push_str(g);
            }
        }
    }
    (Cow::Owned(out), at)
}

impl Emoji {
    /// `text` on one line from `left`, its middle at that height, ending in an
    /// ellipsis where `width` ends. Tells how wide it came out.
    pub fn line(
        &mut self,
        painter: &Painter,
        left: Pos2,
        text: &str,
        font: FontId,
        ink: Color32,
        width: f32,
    ) -> f32 {
        let size = font.size;
        let (text, at) = gapped(text);
        let galley = theme::line(painter, &text, font, ink, width);
        let origin = pos2(left.x, left.y - galley.size().y * 0.5);
        let wide = galley.size().x;
        if !at.is_empty() {
            let gaps = galley
                .rows
                .iter()
                .flat_map(|row| row.row.glyphs.iter().map(move |g| (row.pos, g)))
                .filter(|(_, g)| g.chr == GAP);
            for ((row, glyph), emoji) in gaps.zip(at) {
                let Some(emoji) = emoji else { continue };
                let x = origin.x + row.x + glyph.pos.x + glyph.advance_width * 0.5;
                self.picture(painter, emoji, pos2(x, left.y), size * 1.1);
            }
        }
        painter.galley(origin, galley, ink);
        wide
    }

    /// Draws `text` as a picture `size` high where it is one emoji.
    pub fn alone(&mut self, painter: &Painter, center: Pos2, text: &str, size: f32) -> bool {
        match drawn_by(text) {
            Some(emoji) => self.picture(painter, emoji, center, size),
            None => false,
        }
    }

    fn picture(&mut self, painter: &Painter, emoji: char, center: Pos2, size: f32) -> bool {
        let font = &self.font;
        let scale = painter.ctx().pixels_per_point();
        let px = (size * scale).round().max(1.) as u32;
        let kept = self.kept.entry((emoji, px)).or_insert_with(|| {
            let (path, index) = font.as_ref()?;
            let image = read(&std::fs::read(path).ok()?, *index, emoji, px)?;
            Some(
                painter
                    .ctx()
                    .load_texture("emoji", image, Default::default()),
            )
        });
        let Some(tex) = kept else { return false };
        let [w, h] = tex.resolution();
        let size = vec2(w as f32, h as f32) / scale;
        // On whole pixels, or it blurs.
        let min = ((center - size * 0.5).to_vec2() * scale).round() / scale;
        let rect = Rect::from_min_size(min.to_pos2(), size);
        let whole = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        painter.image(tex.id(), rect, whole, Color32::WHITE);
        true
    }
}

fn read(font: &[u8], index: u32, emoji: char, height: u32) -> Option<ColorImage> {
    let face = ttf_parser::Face::parse(font, index).ok()?;
    let glyph = face.glyph_raster_image(face.glyph_index(emoji)?, LARGEST)?;
    if glyph.format != ttf_parser::RasterImageFormat::PNG {
        return None;
    }
    let image = image::load_from_memory_with_format(glyph.data, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let width = (image.width() * height / image.height().max(1)).max(1);
    let image = image::imageops::resize(&image, width, height, image::imageops::Triangle);
    Some(ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_emoji_leaves_a_gap_and_other_text_stays() {
        let (text, at) = gapped("🦊 きつね\u{3000}✓ ❤️ 👨‍👩‍👧");
        assert_eq!(text, "\u{3000} きつね\u{3000}✓ \u{3000} \u{3000}");
        assert_eq!(plain("🦊 きつね"), "きつね");
        assert_eq!(at, [Some('🦊'), None, Some('❤'), Some('👨')]);
    }

    #[test]
    fn text_without_emoji_is_not_copied() {
        for text in ["plain", "日本語 ★ ⚒︎", "1️ #"] {
            assert!(matches!(gapped(text), (Cow::Borrowed(_), _)), "{text}");
        }
    }
}
