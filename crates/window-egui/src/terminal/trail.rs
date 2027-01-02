use crate::motion::{self, center, hull};
use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Shape, vec2};
use felis_grid::{CursorStyle, Grapheme};
use std::time::{Duration, Instant};
use tsumugi_term::GridFrame;

#[cfg(test)]
mod tests;

const TAU_FAST: f32 = 0.022;
const TAU_SLOW: f32 = 0.052;

#[derive(Clone, Copy)]
struct Sample {
    rect: Rect,
    rows: u16,
    cols: u16,
    row: u16,
    col: u16,
    alternate: bool,
    style: CursorStyle,
    wide: bool,
    frame: u64,
}

impl Sample {
    fn corners(self) -> [Pos2; 4] {
        let w = self.rect.width() / f32::from(self.cols);
        let h = self.rect.height() / f32::from(self.rows);
        let min = self.rect.min + vec2(w * f32::from(self.col), h * f32::from(self.row));
        let mut r = Rect::from_min_size(min, vec2(if self.wide { 2. * w } else { w }, h));
        match self.style {
            CursorStyle::Bar => r.max.x = min.x + (w * 0.16).max(2.),
            CursorStyle::Underline => r.min.y = r.max.y - (h * 0.14).max(2.5),
            CursorStyle::Block => {}
        }
        [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
        ]
    }

    fn continuous(self, old: Self) -> bool {
        self.rect == old.rect
            && self.rows == old.rows
            && self.cols == old.cols
            && self.alternate == old.alternate
            && self.frame.saturating_sub(old.frame) <= 1
    }
}

fn fresh(now: Instant, input: Option<Instant>) -> bool {
    input.is_some_and(|at| now.duration_since(at) <= Duration::from_millis(250))
}

fn eligible(focused: bool, visible: bool, viewport: u32, ime: bool) -> bool {
    focused && visible && viewport == 0 && !ime
}

#[derive(Default)]
pub(super) struct Trail {
    input: Option<Instant>,
    previous: Option<Sample>,
    solver: motion::Corners,
}

impl Trail {
    pub(super) fn record_input(&mut self) {
        self.input = Some(Instant::now());
    }
    fn step(&mut self, next: Option<Sample>, now: Instant, dt: f32, may_start: bool) -> bool {
        let old = std::mem::replace(&mut self.previous, next);
        let Some(next) = next else {
            self.solver.started = None;
            return false;
        };
        let target = next.corners();
        if let Some(old) = old.filter(|s| next.continuous(*s)) {
            let rows = next.row.abs_diff(old.row);
            let cols = next.col.abs_diff(old.col);
            if (rows > 0 || cols >= 2) && may_start {
                self.solver.start(target, now, TAU_FAST, TAU_SLOW);
            } else if target != old.corners() {
                self.solver.started = None;
            }
        } else {
            self.solver.started = None;
        }
        self.solver.advance(target, now, dt)
    }
    pub(super) fn paint(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        frame: &GridFrame,
        enabled: bool,
        live: bool,
        focus: Option<&crate::focus_trail::Frame>,
    ) {
        let grid = &frame.screen;
        let c = grid.cursor();
        let now = Instant::now();
        let sample = eligible(
            (enabled || focus.is_some()) && ui.is_rect_visible(rect),
            c.visible,
            frame.viewport,
            !frame.composed.is_empty(),
        )
        .then(|| Sample {
            rect,
            rows: grid.rows(),
            cols: grid.cols(),
            row: c.row,
            col: c.col,
            alternate: frame.alternate,
            style: grid.cursor_style(),
            wide: c.col.saturating_add(1) < grid.cols()
                && grid
                    .cell(c.row, c.col + 1)
                    .is_some_and(|cell| cell.grapheme == Grapheme::Spacer),
            frame: ui.ctx().cumulative_frame_nr(),
        });
        if let (Some(focus), Some(cursor)) = (focus, sample) {
            let corners = cursor.corners();
            focus.cursor(ui, Rect::from_min_max(corners[0], corners[2]));
        }
        let sample = sample.filter(|_| enabled);
        if !self.step(sample, now, motion::dt(ui), !live || fresh(now, self.input)) {
            return;
        }
        let target = sample.unwrap().corners();
        let (points, n) = hull(self.solver.current, target);
        let points = &points[..n];
        let bg = frame.palette.background;
        let light =
            0.2126 * f32::from(bg.r) + 0.7152 * f32::from(bg.g) + 0.0722 * f32::from(bg.b) > 127.5;
        let head =
            if light { 0.22 } else { 0.28 } * (self.solver.distance(target) / 6.).clamp(0., 1.);
        let rgb = frame.palette.cursor;
        let channel = |v: u8| if frame.reverse { 255 - v } else { v };
        let color = |factor: f32| {
            Color32::from_rgba_unmultiplied(
                channel(rgb.r),
                channel(rgb.g),
                channel(rgb.b),
                (255. * head * factor).round() as u8,
            )
        };
        let mut mesh = Mesh::default();
        mesh.colored_vertex(center(points), color(0.6));
        for &p in points {
            mesh.colored_vertex(p, color(if target.contains(&p) { 1. } else { 0.2 }));
        }
        for i in 0..n as u32 {
            mesh.add_triangle(0, i + 1, (i + 1) % n as u32 + 1);
        }
        ui.painter()
            .with_clip_rect(rect.intersect(ui.clip_rect()))
            .add(Shape::mesh(mesh));
        ui.ctx().request_repaint();
    }
}
