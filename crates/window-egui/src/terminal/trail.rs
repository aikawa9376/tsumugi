use crate::motion;
use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Shape, vec2};
use felis_grid::{CursorStyle, Grapheme};
use std::time::{Duration, Instant};
use tsumugi_term::GridFrame;

#[cfg(test)]
mod tests;

const MAX_DURATION: Duration = Duration::from_millis(160);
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
    current: [Pos2; 4],
    started: Option<Instant>,
    tau: [f32; 4],
}

fn center(points: &[Pos2]) -> Pos2 {
    (points
        .iter()
        .map(|p| p.to_vec2())
        .fold(egui::Vec2::ZERO, |a, b| a + b)
        / points.len() as f32)
        .to_pos2()
}

impl Trail {
    pub(super) fn record_input(&mut self) {
        self.input = Some(Instant::now());
    }
    fn step(&mut self, next: Option<Sample>, now: Instant, dt: f32, may_start: bool) -> bool {
        let old = std::mem::replace(&mut self.previous, next);
        let Some(next) = next else {
            self.started = None;
            return false;
        };
        let target = next.corners();
        if let Some(old) = old.filter(|s| next.continuous(*s)) {
            let rows = next.row.abs_diff(old.row);
            let cols = next.col.abs_diff(old.col);
            if (rows > 0 || cols >= 2) && may_start {
                let dir = (center(&target) - center(&self.current)).normalized();
                let projections = target.map(|p| (p - target[0]).dot(dir));
                let min = projections.into_iter().fold(f32::INFINITY, f32::min);
                let max = projections.into_iter().fold(f32::NEG_INFINITY, f32::max);
                self.tau = projections.map(|p| {
                    egui::lerp(
                        TAU_FAST..=TAU_SLOW,
                        (max - p) / (max - min).max(f32::EPSILON),
                    )
                });
                self.started = Some(now);
            } else if target != old.corners() {
                self.started = None;
            }
        } else {
            self.started = None;
        }
        if self
            .started
            .is_some_and(|start| now.duration_since(start) < MAX_DURATION)
        {
            for ((p, to), tau) in self.current.iter_mut().zip(target).zip(self.tau) {
                *p += (to - *p) * motion::decay(dt, tau);
            }
            if self.distance(target) > motion::SETTLE_EPSILON {
                return true;
            }
        }
        self.current = target;
        self.started = None;
        false
    }

    fn distance(&self, target: [Pos2; 4]) -> f32 {
        self.current
            .iter()
            .zip(target)
            .map(|(a, b)| a.distance(b))
            .fold(0., f32::max)
    }

    pub(super) fn paint(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        frame: &GridFrame,
        enabled: bool,
        live: bool,
    ) {
        let grid = &frame.screen;
        let c = grid.cursor();
        let now = Instant::now();
        let sample = eligible(
            enabled && ui.is_rect_visible(rect),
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
        if !self.step(sample, now, motion::dt(ui), !live || fresh(now, self.input)) {
            return;
        }
        let target = sample.unwrap().corners();
        let (points, n) = hull(self.current, target);
        let points = &points[..n];
        let bg = frame.palette.background;
        let light =
            0.2126 * f32::from(bg.r) + 0.7152 * f32::from(bg.g) + 0.0722 * f32::from(bg.b) > 127.5;
        let head = if light { 0.22 } else { 0.28 } * (self.distance(target) / 6.).clamp(0., 1.);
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

fn turn(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    let u = b - a;
    let v = c - a;
    u.x * v.y - u.y * v.x
}

fn hull(a: [Pos2; 4], b: [Pos2; 4]) -> ([Pos2; 8], usize) {
    let mut sorted = [Pos2::ZERO; 8];
    sorted[..4].copy_from_slice(&a);
    sorted[4..].copy_from_slice(&b);
    sorted.sort_unstable_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let mut out = [Pos2::ZERO; 8];
    let mut n = 0;
    for _ in 0..2 {
        let mut chain = [Pos2::ZERO; 8];
        let mut len = 0;
        for p in sorted {
            while len >= 2 && turn(chain[len - 2], chain[len - 1], p) <= 0. {
                len -= 1;
            }
            chain[len] = p;
            len += 1;
        }
        out[n..n + len - 1].copy_from_slice(&chain[..len - 1]);
        n += len - 1;
        sorted.reverse();
    }
    (out, n)
}
