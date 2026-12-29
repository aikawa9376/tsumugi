use eframe::egui::{Color32, Id, Rect, Ui};
use std::time::Duration;

/// 30 a second cost 14 % of a core while anything works.
const FRAME_INTERVAL: Duration = Duration::from_millis(50);

fn phase(seconds: f64) -> f32 {
    (seconds.rem_euclid(2.) / 2.) as f32
}

fn may_move(active: bool, visible: bool, focused: bool, reduced_motion: bool) -> bool {
    active && visible && focused && !reduced_motion
}

/// Paint the ripple behind the mark and return the ink for its original shape.
pub(crate) fn ink(ui: &Ui, rect: Rect, color: Color32, active: bool) -> Color32 {
    if !active {
        return color;
    }
    let ctx = ui.ctx();
    let (focused, time) = ctx.input(|input| (input.focused, input.time));
    if !may_move(
        active,
        ui.is_rect_visible(rect),
        focused,
        ui.style().animation_time <= 0.,
    ) {
        return color;
    }

    let frame = ctx.cumulative_frame_nr();
    let key = Id::unique(("working-mark-frame", ctx.viewport_id()));
    let first = ctx.data_mut(|data| {
        if data.get_temp::<u64>(key) == Some(frame) {
            return false;
        }
        data.insert_temp(key, frame);
        true
    });
    if first {
        ctx.request_repaint_after(FRAME_INTERVAL);
    }

    let t = phase(time);
    let pulse = (std::f32::consts::PI * t).sin().powi(2);
    let radius = rect.width() * 0.5 + 3. * t;
    ui.painter().circle_stroke(
        rect.center(),
        radius,
        (1., color.gamma_multiply(0.24 * pulse)),
    );
    color.gamma_multiply(0.72 + 0.28 * pulse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn working_marks_repeat_every_two_seconds_even_after_long_uptime() {
        for (time, expected) in [
            (0., 0.),
            (0.5, 0.25),
            (1., 0.5),
            (2., 0.),
            (16777216.5, 0.25),
        ] {
            assert!((phase(time) - expected).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn only_visible_work_in_a_focused_window_with_motion_enabled_moves() {
        assert!(may_move(true, true, true, false));
        assert!(!may_move(false, true, true, false));
        assert!(!may_move(true, false, true, false));
        assert!(!may_move(true, true, false, false));
        assert!(!may_move(true, true, true, true));
    }
}
