use super::*;
use crate::motion::turn;

fn sample(row: u16, col: u16) -> Sample {
    Sample {
        row,
        col,
        rect: Rect::from_min_size(Pos2::ZERO, vec2(800., 400.)),
        rows: 20,
        cols: 80,
        alternate: false,
        style: CursorStyle::Block,
        wide: false,
        frame: 1,
    }
}

#[test]
fn only_jumps_start_and_live_input_expires_after_a_quarter_second() {
    let now = Instant::now();
    for (row, col, expected) in [(0, 0, false), (0, 1, false), (0, 2, true), (1, 0, true)] {
        for age in [None, Some(250), Some(251)] {
            let mut trail = Trail::default();
            assert!(!trail.step(Some(sample(0, 0)), now, 0., true));
            let recent = fresh(now, age.map(|ms| now - Duration::from_millis(ms)));
            assert_eq!(
                trail.step(Some(sample(row, col)), now, 0.016, recent),
                expected && age == Some(250)
            );
        }
    }
}

#[test]
fn motion_snaps_by_the_deadline_and_stops_requesting_frames() {
    let mut trail = Trail::default();
    let now = Instant::now();
    trail.step(Some(sample(0, 0)), now, 0., true);
    let end = sample(19, 79);
    for ms in (0..=192).step_by(16) {
        let active = trail.step(Some(end), now + Duration::from_millis(ms), 0.016, true);
        if ms == 0 {
            assert!(active);
        }
        if ms >= 160 {
            assert!(!active);
            assert_eq!(trail.solver.current, end.corners());
        }
    }
}

#[test]
fn discontinuities_cancel_motion_and_resume_at_the_next_visible_cell() {
    let now = Instant::now();
    let jump = sample(3, 5);
    for change in [
        Sample {
            alternate: true,
            ..jump
        },
        Sample { rows: 21, ..jump },
        Sample { frame: 3, ..jump },
        Sample {
            rect: jump.rect.translate(vec2(1., 0.)),
            ..jump
        },
    ] {
        let mut t = Trail::default();
        t.step(Some(sample(0, 0)), now, 0., true);
        assert!(!t.step(Some(change), now, 0., true));
    }
    for (focus, visible, viewport, ime) in [
        (false, true, 0, false),
        (true, false, 0, false),
        (true, true, 1, false),
        (true, true, 0, true),
    ] {
        let mut t = Trail::default();
        t.step(Some(sample(0, 0)), now, 0., true);
        assert!(t.step(Some(jump), now, 0., true));
        assert!(!t.step(
            eligible(focus, visible, viewport, ime).then_some(jump),
            now,
            0.,
            true
        ));
        assert!(!t.step(Some(sample(6, 7)), now, 0., true));
    }
}

#[test]
fn diagonal_block_and_beam_have_one_convex_boundary() {
    let block = Sample {
        wide: true,
        ..sample(0, 0)
    }
    .corners();
    let beam = Sample {
        style: CursorStyle::Bar,
        ..sample(4, 5)
    }
    .corners();
    assert_eq!(block[2], egui::pos2(20., 20.));
    assert_eq!(beam[2], egui::pos2(52., 100.));
    for (a, b) in [(block, beam), (beam, block)] {
        let (points, n) = hull(a, b);
        assert!(n >= 4);
        for i in 0..n {
            for p in a.into_iter().chain(b) {
                assert!(turn(points[i], points[(i + 1) % n], p) >= 0.);
            }
        }
    }
}

#[test]
fn motion_leads_with_the_front_edge_and_settles_early_inside_half_a_point() {
    let now = Instant::now();
    let mut trail = Trail::default();
    let start = Sample {
        rect: Rect::from_min_size(Pos2::ZERO, vec2(240., 400.)),
        ..sample(0, 0)
    };
    let end = Sample { col: 2, ..start };
    trail.step(Some(start), now, 0., true);
    assert!(trail.step(Some(end), now, 0.016, true));
    assert!(trail.solver.current[1].x - trail.solver.current[0].x > 3.);
    for ms in (16..=128).step_by(16) {
        trail.step(Some(end), now + Duration::from_millis(ms), 0.016, true);
    }
    assert_eq!(trail.solver.current, end.corners());
    assert!(trail.solver.started.is_none());
}
