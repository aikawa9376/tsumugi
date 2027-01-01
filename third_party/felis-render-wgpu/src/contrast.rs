//! Keeps text a minimum contrast from its cell's background, whichever way
//! its colour was named: indexed, direct or the theme's own.

use felis_grid::{AttrFlags, Grapheme, ScreenBuffer};
use felis_render_core::{
    appearance::{FrameState, RowCells, resolve_cell},
    display_list::{AtlasKind, RowPaint},
    palette::ResolvedTheme,
};

/// What WCAG adds to both luminances for the light a screen reflects.
const FLARE: f32 = 0.05;

pub(crate) struct Contrast<'a> {
    pub(crate) screen: &'a ScreenBuffer,
    pub(crate) theme: &'a ResolvedTheme,
    pub(crate) frame: FrameState,
    /// The WCAG ratio, over 1.
    pub(crate) ratio: f32,
    pub(crate) cell_width: f32,
}

impl Contrast<'_> {
    /// Recolours the glyphs and lines of `row`, which `paint` holds alone.
    pub(crate) fn apply(&self, row: u16, paint: &mut RowPaint) {
        let Some(cells) = RowCells::of_screen(self.screen, row) else {
            return;
        };
        let frame = self.frame.row(row, &cells);
        let lifted = |color: [f32; 4], x: f32, width: f32| {
            let middle = ((x + width / 2.0) / self.cell_width).max(0.0) as u16;
            // A glyph may overhang its cell, which then is the one beside
            // the glyph's middle that has its colour.
            let near = [
                Some(middle),
                middle.checked_sub(1),
                middle.checked_add(1),
                middle.checked_sub(2),
            ];
            let (col, look) = near
                .into_iter()
                .flatten()
                .filter(|&col| col < cells.cols)
                .map(|col| (col, resolve_cell(&cells, &frame, self.theme, col)))
                .find(|(_, look)| look.fg == color)?;
            let cell = cells.cell(cells.char_span(col).0);
            // Text in its background's own colour is hidden on purpose.
            if look.fg[..3] == look.bg[..3] || is_drawing(cell.grapheme) {
                return None;
            }
            let faint = cells
                .styles
                .resolve(cell.style)
                .flags
                .contains(AttrFlags::FAINT);
            // Half the way, so faint text still stands behind the rest.
            let ratio = if faint {
                f32::midpoint(1.0, self.ratio)
            } else {
                self.ratio
            };
            Some(lift(look.fg, look.bg, ratio))
        };
        for glyph in &mut paint.glyphs {
            if glyph.atlas == AtlasKind::Mono
                && let Some(color) = lifted(glyph.color, glyph.origin_px[0], glyph.size_px[0])
            {
                glyph.color = color;
            }
        }
        for deco in &mut paint.decos {
            if let Some(color) = lifted(deco.color, deco.origin_px[0], deco.size_px[0]) {
                deco.color = color;
            }
        }
    }
}

/// Whether a cell holds a piece of a picture, whose colour has to match the
/// pieces and backgrounds it touches: box drawing, blocks, the mosaics of the
/// legacy computing blocks and Powerline's separators.
const fn is_drawing(grapheme: Grapheme) -> bool {
    matches!(
        grapheme,
        Grapheme::Char(
            '\u{2500}'..='\u{259F}'
            | '\u{E0B0}'..='\u{E0D7}'
            | '\u{1CC00}'..='\u{1CEBF}'
            | '\u{1FB00}'..='\u{1FBFF}',
        )
    )
}

fn luminance([r, g, b, _]: [f32; 4]) -> f32 {
    0.0722f32.mul_add(b, 0.2126f32.mul_add(r, 0.7152 * g))
}

fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + FLARE) / (a.min(b) + FLARE)
}

/// `fg` mixed with white or black until it stands `ratio` from `bg`, or as far
/// as it goes; itself when it does already. Linear RGBA.
fn lift(fg: [f32; 4], bg: [f32; 4], ratio: f32) -> [f32; 4] {
    let (f, b) = (luminance(fg), luminance(bg));
    if contrast(f, b) >= ratio {
        return fg;
    }
    let lighter = ratio.mul_add(b + FLARE, -FLARE);
    let darker = (b + FLARE) / ratio - FLARE;
    // Light text stays light and dark text dark where there is room for it.
    let up = match (f >= b, lighter <= 1.0, darker >= 0.0) {
        (true, true, _) => true,
        (false, _, true) => false,
        _ => contrast(1.0, b) >= contrast(0.0, b),
    };
    let [red, green, blue, alpha] = fg;
    if up {
        if f >= 1.0 {
            return fg;
        }
        let white = ((lighter - f) / (1.0 - f)).clamp(0.0, 1.0);
        let mix = |c: f32| (1.0 - c).mul_add(white, c);
        [mix(red), mix(green), mix(blue), alpha]
    } else {
        if f <= 0.0 {
            return fg;
        }
        let kept = (darker / f).clamp(0.0, 1.0);
        [red * kept, green * kept, blue * kept, alpha]
    }
}

#[cfg(test)]
mod tests {
    use felis_grid::{Attributes, Cell, Color};
    use felis_render_core::{
        display_list::GlyphDraw,
        palette::{Theme, srgb_to_linear_rgba},
    };

    use super::*;

    const DARK: [u8; 3] = [0x19, 0x23, 0x30];
    const LIGHT: [u8; 3] = [0xF6, 0xF2, 0xEE];

    fn linear(rgb: [u8; 3]) -> [f32; 4] {
        srgb_to_linear_rgba(rgb, 1.0)
    }

    fn between(a: [f32; 4], b: [f32; 4]) -> f32 {
        contrast(luminance(a), luminance(b))
    }

    #[test]
    fn a_colour_too_near_its_background_is_brought_to_the_ratio_and_no_further() {
        for (fg, bg) in [
            ([0x2B, 0x3B, 0x51], DARK),
            ([0x00, 0x00, 0x80], DARK),
            ([0x00, 0x00, 0x00], DARK),
            ([0xE5, 0xE5, 0x10], LIGHT),
            ([0xFF, 0xFF, 0xFF], LIGHT),
            ([0xB0, 0xB0, 0xB0], [0x80, 0x80, 0x80]),
        ] {
            let (fg, bg) = (linear(fg), linear(bg));
            for ratio in [3.0, 4.5] {
                let got = between(lift(fg, bg, ratio), bg);
                assert!((got - ratio).abs() < 0.01, "{fg:?} on {bg:?}: {got}");
            }
        }
    }

    #[test]
    fn a_colour_that_stands_out_already_is_left_as_it_is() {
        for (fg, bg) in [([0xCD, 0xCE, 0xCF], DARK), ([0x3D, 0x2B, 0x5A], LIGHT)] {
            let (fg, bg) = (linear(fg), linear(bg));
            assert_eq!(lift(fg, bg, 4.5), fg);
        }
    }

    #[test]
    fn a_ratio_out_of_reach_ends_at_white_or_black() {
        let grey = linear([0x80, 0x80, 0x80]);
        let got = lift(linear([0x70, 0x70, 0x70]), grey, 21.0);
        assert_eq!(got, [0.0, 0.0, 0.0, 1.0]);
        let got = lift(linear([0x30, 0x30, 0x30]), linear([0, 0, 0]), 21.0);
        assert!(got.iter().all(|c| (c - 1.0).abs() < 1e-4), "{got:?}");
    }

    /// The colour a glyph in a cell of `attrs` is painted in, before and
    /// after.
    fn painted(grapheme: Grapheme, attrs: Attributes) -> ([f32; 4], [f32; 4]) {
        let mut screen = ScreenBuffer::with_scrollback(1, 4, 0);
        let style = screen.style_table_mut().intern(attrs);
        let cell = Cell {
            grapheme,
            style,
            ..Cell::default()
        };
        screen.set_cell(0, 2, cell);
        let theme = ResolvedTheme::new(&Theme {
            bg: linear(DARK),
            ..Theme::default()
        });
        let frame = FrameState::for_screen(&screen, false, 0, None, false, None, 0);
        let cells = RowCells::of_screen(&screen, 0).expect("the row");
        let before = resolve_cell(&cells, &frame.row(0, &cells), &theme, 2).fg;
        let mut paint = RowPaint::default();
        paint.glyphs.push(GlyphDraw {
            origin_px: [17.0, 2.0],
            size_px: [6.0, 10.0],
            atlas: AtlasKind::Mono,
            src_min_px: [0.0, 0.0],
            src_max_px: [6.0, 10.0],
            color: before,
        });
        Contrast {
            screen: &screen,
            theme: &theme,
            frame,
            ratio: 4.5,
            cell_width: 8.0,
        }
        .apply(0, &mut paint);
        (before, paint.glyphs[0].color)
    }

    fn colored(fg: Color, flags: AttrFlags) -> Attributes {
        Attributes {
            fg,
            flags,
            ..Attributes::default()
        }
    }

    #[test]
    fn indexed_and_direct_colours_are_both_lifted() {
        for fg in [Color::Indexed(0), Color::Rgb(0x2B, 0x3B, 0x51)] {
            let (_, after) = painted(Grapheme::Ascii(b'x'), colored(fg, AttrFlags::empty()));
            assert!((between(after, linear(DARK)) - 4.5).abs() < 0.01);
        }
    }

    #[test]
    fn faint_text_is_lifted_less_than_other_text() {
        let fg = Color::Rgb(0x2B, 0x3B, 0x51);
        let (_, after) = painted(Grapheme::Ascii(b'x'), colored(fg, AttrFlags::FAINT));
        assert!((between(after, linear(DARK)) - 2.75).abs() < 0.01);
    }

    #[test]
    fn drawings_and_text_hidden_in_its_background_keep_their_colour() {
        let near = Color::Rgb(0x2B, 0x3B, 0x51);
        for c in ['─', '█', '\u{E0B0}', '\u{1FB00}'] {
            let (before, after) = painted(Grapheme::Char(c), colored(near, AttrFlags::empty()));
            assert_eq!(before, after, "{c}");
        }
        let [r, g, b] = DARK;
        let hidden = Attributes {
            bg: Color::Rgb(r, g, b),
            ..colored(Color::Rgb(r, g, b), AttrFlags::empty())
        };
        let (before, after) = painted(Grapheme::Ascii(b'x'), hidden);
        assert_eq!(before, after);
    }
}
