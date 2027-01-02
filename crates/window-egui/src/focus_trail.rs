use crate::motion;
use eframe::egui::{self, Pos2, Rect, pos2, vec2};
use std::cell::Cell;
use std::time::Instant;
use tsumugi_core::{
    content::{Area, WindowId},
    overlay::{self, Holder},
    state::ViewState,
};

#[derive(Clone, Copy, PartialEq)]
struct FocusId {
    area: Area,
    window: Option<WindowId>,
    floating: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Cursor,
    Row,
    PaneEdge,
    PaneFallback,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Anchor {
    kind: Kind,
    rect: Rect,
}
impl Anchor {
    fn fallback(pane: Rect) -> Self {
        Self {
            kind: Kind::PaneFallback,
            rect: Rect::from_center_size(pos2(pane.center().x, pane.top() + 5.), vec2(28., 6.)),
        }
    }
    fn row(at: Pos2) -> Self {
        Self {
            kind: Kind::Row,
            rect: Rect::from_center_size(at, vec2(18., 18.)),
        }
    }
    fn cursor(rect: Rect) -> Self {
        Self {
            kind: Kind::Cursor,
            rect: Rect::from_center_size(
                rect.center(),
                rect.size().clamp(vec2(3., 14.), vec2(28., 20.)),
            ),
        }
    }
    fn corners(self) -> [Pos2; 4] {
        let r = self.rect;
        [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
        ]
    }
}

#[derive(Clone, Copy)]
struct Sample {
    id: FocusId,
    anchor: Anchor,
    pane: Rect,
}
impl Sample {
    fn jumps(self, next: Self, press: Option<Pos2>) -> bool {
        self.id != next.id
            && self
                .anchor
                .rect
                .center()
                .distance(next.anchor.rect.center())
                >= 12.
            && !press.is_some_and(|p| next.pane.contains(p))
    }
}

#[derive(Default)]
pub(crate) struct Tracker {
    layout: Option<Layout>,
    press: Option<(u64, Pos2)>,
    previous: Option<Sample>,
    solver: motion::Corners,
}

fn blocked(dragging: bool, holder: Option<Holder>) -> bool {
    dragging || holder.is_some_and(|h| h != Holder::PaneHints)
}

impl Tracker {
    // Key handlers can consume the event before shell sees it.
    pub fn input(&mut self, nr: u64, events: &[egui::Event]) {
        for event in events {
            match event {
                egui::Event::PointerButton {
                    pos, pressed: true, ..
                } => self.press = Some((nr, *pos)),
                egui::Event::Key { pressed: true, .. } => self.press = None,
                _ => {}
            }
        }
    }
    fn press_at(&self, nr: u64) -> Option<Pos2> {
        self.press
            .filter(|(n, _)| nr.saturating_sub(*n) <= 2)
            .map(|(_, p)| p)
    }
    fn step(&mut self, next: Option<Sample>, press: Option<Pos2>, now: Instant, dt: f32) -> bool {
        let old = std::mem::replace(&mut self.previous, next);
        let Some(next) = next else {
            self.solver.started = None;
            return false;
        };
        let target = next.anchor.corners();
        match old {
            Some(old) if old.jumps(next, press) => {
                self.solver.current = old.anchor.corners();
                self.solver.start(target, now, 0.020, 0.048);
            }
            Some(old)
                if old.id == next.id && old.anchor == next.anchor && old.pane == next.pane => {}
            _ => self.solver.started = None,
        }
        self.solver.advance(target, now, dt)
    }
}
#[derive(Default)]
pub(crate) struct Frame {
    pub panes: Cell<Vec<(WindowId, tsumugi_core::content::Rect)>>,
    split: Cell<Option<Rect>>,
    floating: Cell<Option<Rect>>,
    dragging: Cell<bool>,
    exact: Cell<Option<Anchor>>,
}
impl crate::client::State {
    pub(crate) fn focus_for(&self, area: Area, window: Option<WindowId>) -> Option<&Frame> {
        let content = &self.view.content;
        (!self.view.floating.focused
            && area == content.focus
            && window == content.windows.focused_window())
        .then_some(&self.focus_frame)
    }
    pub(crate) fn focus_row(&self, ui: &egui::Ui, area: Area, at: Pos2) {
        if !self.view.floating.focused && self.view.content.focus == area {
            self.focus_frame.row(ui, at);
        }
    }
}
impl Frame {
    pub fn row(&self, ui: &egui::Ui, at: Pos2) {
        if ui.clip_rect().contains(at) {
            self.exact.set(Some(Anchor::row(at)));
        }
    }
    pub fn conversation(&self, body: Rect) {
        let at = pos2(
            body.left() + 16.,
            (body.bottom() - 28.).max(body.top() + 12.),
        );
        self.exact.set(Some(Anchor {
            kind: Kind::PaneEdge,
            rect: Rect::from_min_size(at, vec2(18., 18.)),
        }));
    }
    pub fn dock(&self, view: &ViewState, id: Option<WindowId>, foot: Rect) {
        if !view.floating.focused && view.content.windows.focused_window() == id {
            match view.content.focus {
                Area::Prompt => self.split.set(Some(foot)),
                Area::Console => {
                    if let Some(pane) = self.split.get() {
                        self.split.set(Some(pane.with_max_y(foot.top())));
                    }
                }
                _ => {}
            }
        }
    }

    pub fn begin(&self) {
        self.panes.take();
        self.split.set(None);
        self.floating.set(None);
        self.dragging.set(false);
        self.exact.set(None);
    }
    pub fn split(&self, rect: Rect) {
        self.split.set(Some(rect));
    }
    pub fn floating(&self, rect: Rect, dragging: bool) {
        self.floating.set(Some(rect));
        self.dragging.set(dragging);
    }
    pub fn cursor(&self, ui: &egui::Ui, rect: Rect) {
        if ui.clip_rect().contains(rect.center()) {
            self.exact.set(Some(Anchor::cursor(rect)));
        }
    }
    fn sample(&self, view: &ViewState, keys: Rect, screen: Rect) -> Option<Sample> {
        let area = view.content.focus;
        let floating = view.floating.focused;
        let window = view.content.windows.focused_window();
        let pane = if floating {
            self.floating.get()?
        } else if matches!(area, Area::Console | Area::Prompt) {
            self.split.get().unwrap_or(keys)
        } else {
            keys
        };
        let anchor = self
            .exact
            .get()
            .filter(|a| pane.contains(a.rect.center()))
            .unwrap_or_else(|| Anchor::fallback(pane));
        (pane.is_positive() && screen.contains(anchor.rect.center())).then_some(Sample {
            id: FocusId {
                area,
                window,
                floating,
            },
            pane,
            anchor,
        })
    }
}

#[derive(PartialEq)]
struct Layout {
    whole: Rect,
    center: Rect,
    floating: Option<Rect>,
    tab: Option<u64>,
    panes: Vec<(WindowId, tsumugi_core::content::Rect)>,
}

impl Layout {
    fn continuous(&self, next: &Self, old: Option<Sample>, sample: Option<Sample>) -> bool {
        self.whole == next.whole
            && self.center == next.center
            && (self.floating == next.floating
                || self.floating.is_none()
                || next.floating.is_none())
            && if self.tab == next.tab {
                self.panes == next.panes
            } else {
                old.zip(sample)
                    .is_some_and(|(a, b)| a.id.area != b.id.area || a.id.floating != b.id.floating)
            }
    }
}

impl Tracker {
    pub fn paint(
        &mut self,
        ui: &egui::Ui,
        draw: &crate::sidebar::Draw<'_>,
        whole: Rect,
        center: Rect,
        keys: Rect,
    ) {
        let view = &draw.state.view;
        let frame = &draw.state.focus_frame;
        let ctx = ui.ctx();
        let holder = overlay::holder(view);
        if !motion::enabled(ui, view.config.settings.focus_trail)
            || blocked(frame.dragging.get() || ctx.dragged_id().is_some(), holder)
            || egui::Popup::is_any_open(ctx)
        {
            *self = Self::default();
            return;
        }
        if holder == Some(Holder::PaneHints) {
            self.solver.started = None;
            self.press = None;
            return;
        }
        let press = self.press_at(ctx.cumulative_frame_nr());
        let tab = view.content.windows.current();
        let layout = Layout {
            whole,
            center,
            floating: frame.floating.get(),
            tab: tab.map(|t| t.key()),
            panes: frame.panes.take(),
        };
        let next = frame.sample(view, keys, ctx.content_rect());
        if self
            .layout
            .as_ref()
            .is_none_or(|old| !old.continuous(&layout, self.previous, next))
        {
            self.previous = None;
        }
        self.layout = Some(layout);
        if self
            .previous
            .zip(next)
            .is_some_and(|(old, new)| old.id != new.id)
        {
            self.press = None;
        }
        let now = Instant::now();
        if !self.step(next, press, now, motion::dt(ui)) {
            return;
        }
        let sample = next.unwrap();
        let target = sample.anchor.corners();
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("focus-trail"));
        ctx.move_to_top(layer);
        let painter = ctx.layer_painter(layer).with_clip_rect(ctx.content_rect());
        let accent = draw.theme.accent;
        let head = if ui.visuals().dark_mode { 0.26 } else { 0.20 }
            * (self.solver.distance(target) / 8.).clamp(0., 1.);
        let (points, n) = motion::hull(self.solver.current, target);
        let mut mesh = egui::Mesh::default();
        for &p in &points[..n] {
            mesh.colored_vertex(
                p,
                accent.gamma_multiply(head * if target.contains(&p) { 1. } else { 0.18 }),
            );
        }
        for i in 2..n as u32 {
            mesh.add_triangle(0, i - 1, i);
        }
        painter.add(egui::Shape::mesh(mesh));
        let elapsed = now
            .duration_since(self.solver.started.unwrap())
            .as_secs_f32();
        let remaining = (1. - elapsed / motion::MAX_DURATION.as_secs_f32())
            .clamp(0., 1.)
            .powi(2);
        match sample.anchor.kind {
            Kind::Cursor => {
                painter.rect_stroke(
                    sample.anchor.rect.expand(4.),
                    4.,
                    (1.5, accent.gamma_multiply(0.45 * remaining)),
                    egui::StrokeKind::Outside,
                );
            }
            Kind::PaneFallback => {
                // Compositing over the existing 70% line brings it to 70% + 30% * remaining.
                let r = if sample.id.floating {
                    sample.pane.shrink2(vec2(9., 1.))
                } else if matches!(sample.id.area, Area::Console | Area::Prompt)
                    && tab.is_some_and(|t| {
                        t.zoomed() || self.layout.as_ref().is_some_and(|l| l.panes.len() > 1)
                    })
                {
                    sample.pane
                } else {
                    keys
                };
                painter.hline(
                    r.x_range(),
                    r.top() + 0.75,
                    (1.5, accent.gamma_multiply(remaining)),
                );
            }
            _ => {}
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(area: Area, x: f32) -> Sample {
        let pane = Rect::from_min_size(pos2(x, 0.), vec2(100., 100.));
        Sample {
            id: FocusId {
                area,
                window: None,
                floating: false,
            },
            anchor: Anchor::fallback(pane),
            pane,
        }
    }
    #[test]
    fn jumps_require_a_different_target_and_exclude_direct_presses() {
        let a = sample(Area::Sidebar, 0.);
        let b = sample(Area::Console, 12.);
        assert!(a.jumps(b, None));
        assert!(a.jumps(b, Some(pos2(2., 5.))));
        assert!(!a.jumps(b, Some(b.pane.center())));
        assert!(!a.jumps(sample(Area::Console, 11.), None));
        assert!(!a.jumps(sample(Area::Sidebar, 200.), None));
        assert!(a.jumps(
            Sample {
                id: FocusId {
                    floating: true,
                    ..a.id
                },
                ..b
            },
            None
        ));
    }
    #[test]
    fn interruptions_clear_history_and_the_clock_stops_at_the_deadline() {
        let a = sample(Area::Sidebar, 0.);
        let b = sample(Area::Console, 500.);
        let now = Instant::now();
        let mut t = Tracker::default();
        assert!(!t.step(Some(a), None, now, 0.));
        assert!(t.step(Some(b), None, now, 0.01));
        assert!(!t.step(Some(b), None, now + motion::MAX_DURATION, 0.01));
        assert_eq!(t.solver.current, b.anchor.corners());
        assert!(!t.step(None, None, now, 0.));
        assert!(!t.step(Some(a), None, now, 0.));
    }
    #[test]
    fn layout_changes_snap_but_opening_a_floating_terminal_does_not() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(500., 400.));
        let layout = || Layout {
            whole: rect,
            center: rect,
            tab: None,
            panes: vec![],
            floating: None,
        };
        let mut changed = layout();
        changed.whole = rect.shrink(1.);
        assert!(!layout().continuous(&changed, None, None));
        let mut opened = layout();
        opened.floating = Some(rect);
        assert!(layout().continuous(&opened, None, None));
        assert!(!opened.continuous(
            &Layout {
                floating: Some(rect.shrink(1.)),
                ..layout()
            },
            None,
            None
        ));
    }
    #[test]
    fn conversation_anchors_stay_by_the_prompt() {
        let frame = Frame::default();
        frame.conversation(Rect::from_min_size(pos2(30., 50.), vec2(400., 300.)));
        assert_eq!(frame.exact.get().unwrap().rect.min, pos2(46., 322.));
    }
    #[test]
    fn deferred_focus_uses_the_last_press_until_a_key_or_the_third_frame() {
        let mut tracker = Tracker::default();
        let pos = pos2(10., 12.);
        tracker.input(
            1,
            &[egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(tracker.press_at(3), Some(pos));
        assert_eq!(tracker.press_at(4), None);
        tracker.input(
            3,
            &[egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(tracker.press_at(3), None);
    }
    #[test]
    fn disabled_background_drag_and_modal_frames_reset_motion() {
        assert!(motion::allowed(true, true, 0.2));
        assert!(!motion::allowed(false, true, 0.2));
        assert!(!motion::allowed(true, false, 0.2));
        assert!(!motion::allowed(true, true, 0.));
        assert!(blocked(true, None));
        for holder in [
            Holder::Menu,
            Holder::Switcher,
            Holder::Confirm,
            Holder::Picker,
            Holder::Ended,
            Holder::KeysHelp,
        ] {
            assert!(blocked(false, Some(holder)));
        }
        assert!(!blocked(false, Some(Holder::PaneHints)));
    }
    #[test]
    fn split_and_prompt_jumps_do_not_restart_on_a_late_cursor() {
        let now = Instant::now();
        let mut t = Tracker::default();
        let mut a = sample(Area::Console, 0.);
        a.id.window = Some(1);
        let mut b = sample(Area::Console, 400.);
        b.id.window = Some(2);
        assert!(!t.step(Some(a), None, now, 0.));
        assert!(t.step(Some(b), None, now, 0.));
        b.anchor = Anchor::cursor(Rect::from_center_size(b.pane.center(), vec2(2., 18.)));
        assert!(!t.step(Some(b), None, now, 0.));
        let mut prompt = sample(Area::Prompt, 440.);
        prompt.id.window = b.id.window;
        assert!(t.step(Some(prompt), None, now, 0.));
        assert!(!t.step(Some(a), Some(a.pane.center()), now, 0.));
    }
    #[test]
    fn compact_targets() {
        let pane = Rect::from_min_size(Pos2::ZERO, vec2(200., 60.));
        let beacon = Anchor::fallback(pane).rect;
        assert_eq!(beacon.center(), pos2(100., 5.));
        assert_eq!(beacon.size(), vec2(28., 6.));
        assert_eq!(
            Anchor::row(pos2(17., 15.)).rect,
            Rect::from_min_size(pos2(8., 6.), vec2(18., 18.))
        );
        assert_eq!(
            Anchor::cursor(Rect::from_min_size(Pos2::ZERO, vec2(2., 2.)))
                .rect
                .size(),
            vec2(3., 14.)
        );
        assert_eq!(Anchor::cursor(pane).rect.size(), vec2(28., 20.));
    }
}
