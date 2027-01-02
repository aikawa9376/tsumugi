use eframe::egui::{self, Color32, Id, Pos2, Rect, Shape, Ui};
use std::time::{Duration, Instant};

pub(crate) const SETTLE_EPSILON: f32 = 0.5;

pub(crate) fn enabled(ui: &egui::Ui, setting_on: bool) -> bool {
    allowed(
        setting_on,
        ui.ctx().input(|i| i.focused),
        ui.style().animation_time,
    )
}

pub(crate) fn allowed(setting_on: bool, focused: bool, animation_time: f32) -> bool {
    setting_on && focused && animation_time > 0.
}

pub(crate) fn dt(ui: &egui::Ui) -> f32 {
    ui.input(|i| i.stable_dt).clamp(0., 0.05)
}

pub(crate) fn decay(dt: f32, tau: f32) -> f32 {
    1. - (-dt / tau).exp()
}

const TAU_SELECT: f32 = 0.024;
const TAU_TAB: f32 = 0.028;

#[derive(Clone, Copy)]
struct Sample {
    frame: u64,
    context: Id,
    item: Id,
    origin: Pos2,
    viewport: Rect,
    rect: Rect,
    tab: bool,
}

#[derive(Clone)]
struct RectGlide {
    previous: Option<Sample>,
    current: Rect,
    elapsed: f32,
}

impl Default for RectGlide {
    fn default() -> Self {
        Self {
            previous: None,
            current: Rect::NOTHING,
            elapsed: 0.,
        }
    }
}

impl RectGlide {
    fn step(&mut self, s: Sample, animate: bool, dt: f32) -> (Rect, bool) {
        let goal = s.rect;
        let old = self.previous.replace(s);
        let Some(old) = old.filter(|old| {
            animate
                && old.context == s.context
                && old.viewport == s.viewport
                && s.frame <= old.frame + 1
        }) else {
            self.current = goal;
            return (goal, false);
        };
        let scroll = s.origin - old.origin;
        let from = old.rect.translate(scroll);
        self.current = self.current.translate(scroll);
        let delta = goal.min - from.min;
        let changed = old.item != s.item;
        if changed {
            self.elapsed = 0.;
        }
        self.elapsed += dt;
        let (tau, limit) = if s.tab {
            (TAU_TAB, 0.15)
        } else {
            (TAU_SELECT, 0.14)
        };
        if (!changed && from != goal)
            || delta.x.abs() >= s.viewport.width()
            || delta.y.abs() >= s.viewport.height()
            || self.elapsed >= limit - 1e-6
        {
            self.current = goal;
            return (goal, false);
        }
        let t = decay(dt, tau);
        let mut rect = Rect::from_min_max(
            self.current.min.lerp(goal.min, t),
            self.current.max.lerp(goal.max, t),
        );
        if s.tab {
            rect.min.y = goal.min.y;
            rect.max.y = goal.max.y;
        }
        let near = |a: Pos2, b: Pos2| (a - b).abs().max_elem() < SETTLE_EPSILON;
        let active = !(near(rect.min, goal.min) && near(rect.max, goal.max));
        self.current = if active { rect } else { goal };
        (self.current, active)
    }
}

#[derive(Clone, Copy)]
struct Ground {
    item: Id,
    rect: Rect,
    fill: Color32,
    radius: u8,
    accent: Option<Color32>,
}

/// Reserve one background before the rows. Nested row painters report the
/// selection through the layer, so they need no borrow of the list state.
pub(crate) struct Selection {
    painter: egui::Painter,
    slot: egui::layers::ShapeIdx,
    id: Id,
    context: Id,
    origin: Pos2,
    animate: bool,
    dt: f32,
    tab: bool,
    item: Option<Id>,
}

impl Selection {
    pub fn new(ui: &Ui, name: &str, context: Id, setting: bool) -> Self {
        let painter = ui.painter().clone();
        let slot = painter.add(Shape::Noop);
        let id = painter.layer_id().id.with(("selection", name));
        let channel = painter.layer_id().id.with("selected-row");
        ui.data_mut(|d| d.insert_temp(channel, Option::<Ground>::None));
        Self {
            painter,
            slot,
            id,
            context,
            origin: ui.max_rect().min,
            animate: enabled(ui, setting),
            dt: dt(ui),
            item: None,
            tab: false,
        }
    }

    pub fn with_item(mut self, item: Option<Id>) -> Self {
        self.item = item;
        self
    }

    pub fn offset(&mut self, y: f32) {
        self.origin.y -= y;
    }

    pub fn row(ui: &Ui, item: Id, rect: Rect, fill: Color32, radius: u8, accent: Option<Color32>) {
        let channel = ui.layer_id().id.with("selected-row");
        let visible = ui.is_rect_visible(rect);
        let recorded = ui.data_mut(|d| {
            if d.get_temp::<Option<Ground>>(channel).is_none() {
                return false;
            }
            if visible {
                d.insert_temp(
                    channel,
                    Some(Ground {
                        item,
                        rect,
                        fill,
                        radius,
                        accent,
                    }),
                );
            }
            true
        });
        if !recorded {
            ui.painter().rect_filled(rect, radius, fill);
        }
    }

    pub fn underline(&mut self, ui: &Ui, item: Id, rect: Rect, ink: Color32, moving: bool) {
        self.tab = true;
        self.animate &= !moving;
        Self::row(ui, item, rect, ink, 0, None);
    }
}

// An overlay that misses a frame loses its position without a close callback.
type Glides = egui::cache::FramePublisher<Id, RectGlide>;

impl Drop for Selection {
    fn drop(&mut self) {
        let p = &self.painter;
        let ctx = p.ctx();
        let channel = p.layer_id().id.with("selected-row");
        let ground = ctx
            .data_mut(|d| d.remove_temp::<Option<Ground>>(channel))
            .flatten();
        let viewport = p.clip_rect().intersect(ctx.content_rect());
        let Some(g) = ground.filter(|g| p.is_visible() && viewport.intersects(g.rect)) else {
            ctx.memory_mut(|m| {
                m.caches
                    .cache::<Glides>()
                    .set(self.id, RectGlide::default())
            });
            return;
        };
        let sample = Sample {
            frame: ctx.cumulative_frame_nr(),
            context: self.context,
            item: self.item.unwrap_or(g.item),
            origin: self.origin,
            viewport,
            rect: g.rect,
            tab: self.tab,
        };
        let (rect, active) = ctx.memory_mut(|m| {
            let cache = m.caches.cache::<Glides>();
            let mut glide = cache.get(&self.id).cloned().unwrap_or_default();
            let step = glide.step(sample, self.animate, self.dt);
            cache.set(self.id, glide);
            step
        });
        if active {
            ctx.request_repaint();
        }
        let shape = if self.tab {
            let y = rect.bottom() - 0.75;
            Shape::line_segment(
                [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
                (1.5, g.fill),
            )
        } else {
            let base = Shape::rect_filled(rect, g.radius, g.fill);
            if let Some(ink) = g.accent {
                Shape::Vec(vec![
                    base,
                    Shape::rect_filled(rect.with_max_x(rect.left() + 2.), 0, ink),
                ])
            } else {
                base
            }
        };
        p.set(self.slot, shape);
    }
}

pub(crate) const MAX_DURATION: Duration = Duration::from_millis(160);
#[derive(Default)]
pub(crate) struct Corners {
    pub current: [Pos2; 4],
    pub started: Option<Instant>,
    tau: [f32; 4],
}
impl Corners {
    pub fn start(&mut self, target: [Pos2; 4], now: Instant, fast: f32, slow: f32) {
        let dir = (center(&target) - center(&self.current)).normalized();
        let projections = target.map(|p| (p - target[0]).dot(dir));
        let min = projections.into_iter().fold(f32::INFINITY, f32::min);
        let max = projections.into_iter().fold(f32::NEG_INFINITY, f32::max);
        self.tau =
            projections.map(|p| egui::lerp(fast..=slow, (max - p) / (max - min).max(f32::EPSILON)));
        self.started = Some(now);
    }
    pub fn advance(&mut self, target: [Pos2; 4], now: Instant, dt: f32) -> bool {
        if self
            .started
            .is_some_and(|start| now.duration_since(start) < MAX_DURATION)
        {
            for ((p, to), tau) in self.current.iter_mut().zip(target).zip(self.tau) {
                *p += (to - *p) * decay(dt, tau);
            }
            if self.distance(target) > SETTLE_EPSILON {
                return true;
            }
        }
        self.current = target;
        self.started = None;
        false
    }

    pub fn distance(&self, target: [Pos2; 4]) -> f32 {
        self.current
            .iter()
            .zip(target)
            .map(|(a, b)| a.distance(b))
            .fold(0., f32::max)
    }
}
pub(crate) fn center(points: &[Pos2]) -> Pos2 {
    (points
        .iter()
        .map(|p| p.to_vec2())
        .fold(egui::Vec2::ZERO, |a, b| a + b)
        / points.len() as f32)
        .to_pos2()
}

pub(crate) fn turn(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    let u = b - a;
    let v = c - a;
    u.x * v.y - u.y * v.x
}

pub(crate) fn hull(a: [Pos2; 4], b: [Pos2; 4]) -> ([Pos2; 8], usize) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    fn sample() -> Sample {
        Sample {
            frame: 1,
            context: Id::unique("list"),
            item: Id::unique("a"),
            origin: Pos2::ZERO,
            viewport: Rect::from_min_size(Pos2::ZERO, vec2(600., 400.)),
            rect: Rect::from_min_size(pos2(10., 10.), vec2(80., 30.)),
            tab: false,
        }
    }

    #[test]
    fn selection_and_tab_morph_then_stop_by_the_deadline() {
        for (tab, steps) in [(false, 14), (true, 15)] {
            let mut glide = RectGlide::default();
            let mut s = Sample { tab, ..sample() };
            assert_eq!(glide.step(s, true, 0.01), (s.rect, false));
            s.item = Id::unique("b");
            s.rect = Rect::from_min_size(
                pos2(400., if tab { 10. } else { 250. }),
                vec2(160., if tab { 30. } else { 58. }),
            );
            for i in 1..=steps {
                s.frame += 1;
                let (rect, active) = glide.step(s, true, 0.01);
                if i == 1 {
                    assert!(active && rect.left() > 10. && rect.left() < 400.);
                    assert!(rect.width() > 80. && rect.width() < 160.);
                    if !tab {
                        assert!(rect.height() > 30. && rect.height() < 58.);
                    }
                }
            }
            assert_eq!(glide.current, s.rect);
            assert_eq!(glide.step(s, true, 0.01), (s.rect, false));
        }
    }

    #[test]
    fn closed_overlays_leave_no_position_for_the_next_open() {
        let mut cache = Glides::default();
        let id = Id::unique("overlay");
        cache.set(id, RectGlide::default());
        cache.evict_cache();
        assert!(cache.get(&id).is_some());
        cache.evict_cache();
        assert!(cache.get(&id).is_none());
    }

    #[test]
    fn scrolling_translates_an_in_flight_selection_before_decay() {
        let mut glide = RectGlide::default();
        let mut s = sample();
        glide.step(s, true, 0.01);
        s.item = Id::unique("next");
        s.rect = s.rect.translate(vec2(0., 80.));
        let (moving, active) = glide.step(s, true, 0.01);
        assert!(active);
        let shift = vec2(0., -17.);
        s.origin += shift;
        s.rect = s.rect.translate(shift);
        assert_eq!(glide.step(s, true, 0.), (moving.translate(shift), true));
    }

    #[test]
    fn scrolling_and_relayout_keep_the_same_item_aligned() {
        let mut g = RectGlide::default();
        let mut s = sample();
        g.step(s, true, 0.01);
        for offset in [20., 0.] {
            s.origin.y += offset;
            s.rect = s.rect.translate(vec2(0., 20.));
            assert_eq!(g.step(s, true, 0.01), (s.rect, false));
        }
    }

    #[test]
    fn new_context_reopening_resize_jump_and_disabled_or_dragging_snap() {
        let first = sample();
        let next = Sample {
            item: Id::unique("b"),
            rect: first.rect.translate(vec2(0., 50.)),
            ..first
        };
        for (s, enabled) in [
            (
                Sample {
                    context: Id::unique("new query"),
                    ..next
                },
                true,
            ),
            (Sample { frame: 3, ..next }, true),
            (
                Sample {
                    viewport: first.viewport.shrink(1.),
                    ..next
                },
                true,
            ),
            (
                Sample {
                    rect: first.rect.translate(vec2(0., 401.)),
                    ..next
                },
                true,
            ),
            (next, false),
            (Sample { tab: true, ..next }, false),
        ] {
            let mut g = RectGlide::default();
            g.step(
                Sample {
                    tab: s.tab,
                    ..first
                },
                true,
                0.01,
            );
            assert_eq!(g.step(s, enabled, 0.01), (s.rect, false));
        }
    }
}
