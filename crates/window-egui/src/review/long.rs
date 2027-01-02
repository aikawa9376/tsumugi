//! Lines longer than the tab is wide: broken into rows, or drawn from where
//! the user scrolled across to.
use crate::tokens::{radius, space};
use eframe::egui::{self, FontId, Ui, epaint::text::FontsView};

pub(super) const TAB: &str = "    ";

pub(super) fn font() -> FontId {
    FontId::monospace(12.)
}

/// How wide `text` is drawn, its tabs as four spaces.
fn width_of(fonts: &mut FontsView<'_>, text: &str) -> f32 {
    let font = font();
    let cell = fonts.glyph_width(&font, ' ');
    if text.is_ascii() {
        let tabs = text.bytes().filter(|b| *b == b'\t').count();
        return (text.len() + 3 * tabs) as f32 * cell;
    }
    text.chars()
        .map(|c| match c {
            '\t' => 4. * cell,
            c => fonts.glyph_width(&font, c),
        })
        .sum()
}

/// How wide the widest of `lines` is drawn.
pub(super) fn widest<'a>(ui: &Ui, lines: impl Iterator<Item = &'a str>) -> f32 {
    ui.fonts_mut(|fonts| lines.map(|line| width_of(fonts, line)).fold(0., f32::max))
}

/// The bytes of `text` a new row starts at, for rows `width` wide.
fn breaks(text: &str, width: f32, mut wide: impl FnMut(char) -> f32) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut across = 0.;
    for (at, c) in text.char_indices() {
        let one = wide(c);
        if across + one > width && across > 0. {
            starts.push(at);
            across = 0.;
        }
        across += one;
    }
    starts
}

/// Where each of `lines` breaks to fit `width`, with an empty list for one
/// that fits.
pub(super) fn wrapped<'a>(
    ui: &Ui,
    lines: impl Iterator<Item = (&'a str, bool)>,
    width: f32,
) -> Vec<Vec<usize>> {
    let font = font();
    ui.fonts_mut(|fonts| {
        let cell = fonts.glyph_width(&font, ' ');
        lines
            .map(|(line, may)| {
                if !may || width_of(fonts, line) <= width {
                    return Vec::new();
                }
                breaks(line, width, |c| match c {
                    '\t' => 4. * cell,
                    c => fonts.glyph_width(&font, c),
                })
            })
            .collect()
    })
}

/// `piece`, which starts at byte `from` of its line, with the line's
/// `breaks` and its tabs written out.
pub(super) fn broken(piece: &str, from: usize, breaks: &[usize]) -> String {
    let mut out = String::with_capacity(piece.len() + 4);
    let mut at = 0;
    for &start in breaks {
        if start < from || start >= from + piece.len() {
            continue;
        }
        out.push_str(&piece[at..start - from]);
        out.push('\n');
        at = start - from;
    }
    out.push_str(&piece[at..]);
    out.replace('\t', TAB)
}

/// How far across the lines are scrolled after this frame's wheel and drag,
/// with the bar that shows it at the bottom of `rect`.
pub(super) fn across(
    ui: &mut Ui,
    rect: egui::Rect,
    held: f32,
    over: f32,
    theme: &crate::theme::Theme,
) -> f32 {
    if over <= 0. {
        return 0.;
    }
    let mut held = held.min(over);
    if ui.rect_contains_pointer(rect) {
        held -= ui.input(|i| i.smooth_scroll_delta().x);
    }
    let track = rect
        .with_min_y(rect.bottom() - space::LG)
        .with_max_x(rect.right() - space::LG);
    if track.width() <= space::XXL {
        return held.clamp(0., over);
    }
    let long = (track.width() * rect.width() / (rect.width() + over)).max(space::XXL);
    let room = track.width() - long;
    let bar = ui.interact(track, ui.scope_id().with("across"), egui::Sense::drag());
    if room > 0. {
        held += bar.drag_delta().x * over / room;
    }
    let held = held.clamp(0., over);
    let left = track.left() + room * held / over;
    let active = bar.hovered() || bar.dragged();
    let height = if active { space::MD } else { space::SM };
    let bar_rect = egui::Rect::from_min_size(
        egui::pos2(left, track.bottom() - 3. - height),
        [long, height].into(),
    );
    let ink = if active {
        theme.var("--text-3")
    } else {
        theme.var("--line-strong")
    };
    ui.painter().rect_filled(bar_rect, radius::SM, ink);
    held
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_line_breaks_where_the_row_is_full_and_keeps_every_letter() {
        let wide = |c: char| if c.is_ascii() { 1. } else { 2. };
        assert_eq!(breaks("abcdef", 4., wide), [4]);
        assert_eq!(breaks("abc日本", 4., wide), [3]);
        assert!(breaks("abcd", 4., wide).is_empty());
        let line = "ab\tcd";
        assert_eq!(broken(&line[..2], 0, &[2]), "ab");
        assert_eq!(broken(&line[2..], 2, &[2]), "\n    cd");
    }
}
