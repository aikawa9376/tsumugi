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
