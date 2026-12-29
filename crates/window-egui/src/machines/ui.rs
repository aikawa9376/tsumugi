//! Connection standing indicators (dot and status pill) shared by the header,
//! sidebar, and settings window.

use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use tsumugi_window_shared::connection::{Mark, Note};

use crate::{sidebar::Draw, theme::Theme};

/// Colour for a connection standing dot; `None` while connected.
pub fn dot_color(theme: &Theme, mark: Mark) -> Option<Color32> {
    match mark {
        Mark::Connected => None,
        Mark::Reaching => Some(theme.var("--wait")),
        Mark::Stopped => Some(theme.var("--fail")),
    }
}

/// Colour for a connection standing pill.
pub fn note_color(theme: &Theme, note: Note) -> Color32 {
    match note {
        Note::Connecting | Note::Reconnecting => theme.var("--run"),
        Note::Offline { .. } | Note::Incompatible => theme.var("--fail"),
        Note::ReadOnly => theme.var("--text-3"),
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
    let color = note_color(draw.theme, note);
    let fill = color.gamma_multiply(0.14);
    let stroke = Stroke::new(1., color.gamma_multiply(0.45));
    egui::Frame::NONE
        .fill(fill)
        .stroke(stroke)
        .corner_radius(9.)
        .inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                if let Some(icon) = note.icon() {
                    let (slot, _) = ui.allocate_exact_size(vec2(11., 11.), Sense::hover());
                    draw.pictures.icon(ui, icon, slot, color);
                }
                ui.label(egui::RichText::new(note.text()).size(11.).color(color));
            });
        });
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
    let font = FontId::proportional(10.5);
    let galley = painter.layout_no_wrap(note.text(), font, color);
    let icon_w = if note.icon().is_some() { 14. } else { 0. };
    let width = galley.size().x + icon_w + 12.;
    let height = 16.;
    let rect = Rect::from_min_size(pos2(*right - width, y - height * 0.5), vec2(width, height));
    painter.rect(
        rect,
        8.,
        color.gamma_multiply(0.14),
        Stroke::new(1., color.gamma_multiply(0.45)),
        StrokeKind::Inside,
    );
    let mut text_x = rect.left() + 6.;
    if let Some(icon) = note.icon() {
        let slot = Rect::from_center_size(pos2(text_x + 5.5, y), vec2(11., 11.));
        draw.pictures.icon(ui, icon, slot, color);
        text_x += 14.;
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
        assert!(dot_color(&theme, Mark::Reaching).is_some());
        assert!(dot_color(&theme, Mark::Stopped).is_some());
    }
}
