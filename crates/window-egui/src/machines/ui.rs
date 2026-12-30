//! Connection standing indicators (dot and status pill) shared by the header,
//! sidebar, and settings window.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Ui, pos2, vec2};
use tsumugi_window_shared::connection::{Mark, Note};

use crate::{sidebar::Draw, theme::Theme};

/// Colour for a connection standing dot; `None` while connected.
pub fn dot_color(theme: &Theme, mark: Mark) -> Option<Color32> {
    match mark {
        Mark::Connected => None,
        Mark::Reaching => Some(theme.var("--run")),
        Mark::Stopped => Some(theme.var("--fail")),
    }
}

/// Colour for a connection standing pill.
pub fn note_color(theme: &Theme, note: Note) -> Color32 {
    match note {
        Note::Connecting | Note::Reconnecting => theme.var("--run"),
        Note::Offline { .. } | Note::Incompatible => theme.var("--fail"),
        Note::ReadOnly => theme.var("--text-2"),
        Note::SendUnconfirmed => theme.var("--wait"),
    }
}

/// Paints the standing dot at `center` when not connected.
pub fn paint_dot(painter: &egui::Painter, center: Pos2, theme: &Theme, mark: Mark) {
    if let Some(color) = dot_color(theme, mark) {
        painter.circle_filled(center, 3.5, color);
    }
}

/// Allocates and draws the standing dot in a horizontal layout when needed.
pub fn dot(ui: &mut Ui, theme: &Theme, mark: Mark) {
    if let Some(color) = dot_color(theme, mark) {
        let (rect, _) = ui.allocate_exact_size(vec2(9., 14.), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.5, color);
    }
}

/// Draws a standing status pill in a horizontal layout.
pub fn pill(ui: &mut Ui, draw: &mut Draw<'_>, note: Note) {
    let label = ui.painter().layout_no_wrap(
        note.text(),
        FontId::proportional(11.),
        note_color(draw.theme, note),
    );
    let width = pill_width(label.size().x, note);
    let (rect, _) = ui.allocate_exact_size(vec2(width + 4., 22.), Sense::hover());
    let mut right = rect.right() - 2.;
    paint_pill(
        ui,
        &ui.painter().clone(),
        &mut right,
        rect.center().y,
        draw,
        note,
    );
}

fn pill_width(label: f32, note: Note) -> f32 {
    label + 16. + if note.icon().is_some() { 15. } else { 0. }
}

/// Paints a standing status pill right-aligned at `*right`, updating `*right`.
pub fn paint_pill(
    ui: &mut Ui,
    painter: &egui::Painter,
    right: &mut f32,
    y: f32,
    draw: &mut Draw<'_>,
    note: Note,
) {
    let color = note_color(draw.theme, note);
    let galley = painter.layout_no_wrap(note.text(), FontId::proportional(11.), color);
    let width = pill_width(galley.size().x, note);
    let rect = Rect::from_min_size(pos2(*right - width, y - 11.), vec2(width, 22.));
    let fill = match note {
        Note::Connecting | Note::Reconnecting => "--run-tint",
        Note::Offline { .. } | Note::Incompatible => "--fail-tint",
        Note::ReadOnly => "--raised",
        Note::SendUnconfirmed => "--wait-tint",
    };
    painter.rect_filled(rect, 10., draw.theme.var(fill));
    let mut text_x = rect.left() + 8.;
    if let Some(icon) = note.icon() {
        let slot = Rect::from_center_size(pos2(text_x + 5.5, y), vec2(11., 11.));
        draw.pictures.icon(ui, icon, slot, color);
        text_x += 15.;
    }
    painter.galley(pos2(text_x, y - galley.size().y * 0.5), galley, color);
    *right = rect.left() - 6.;
}

/// Paints a small muted label right-aligned at `*right`, updating `*right`.
pub fn paint_tag(painter: &egui::Painter, right: &mut f32, y: f32, text: &str, color: Color32) {
    *right = painter
        .text(
            pos2(*right, y),
            Align2::RIGHT_CENTER,
            text,
            FontId::proportional(10.5),
            color,
        )
        .left()
        - 6.;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connected_has_no_dot_while_reaching_and_stopped_do() {
        let theme = Theme::apply(&egui::Context::default(), &tsumugi_term::Palette::default());
        assert!(dot_color(&theme, Mark::Connected).is_none());
        assert_eq!(dot_color(&theme, Mark::Reaching), Some(theme.var("--run")));
        assert!(dot_color(&theme, Mark::Stopped).is_some());
    }
}
