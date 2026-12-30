//! A measurement ends on the first update after the frame that drew its result.
use tsumugi_window_shared::metrics::Handled;

#[test]
fn a_dispatch_during_drawing_waits_for_the_next_paint() {
    use tsumugi_core::{msg::Msg, state::ViewState};
    use tsumugi_window_shared::metrics::Start;
    let state = ViewState::default();
    let sample = || {
        Start::new(&Msg::PickerQuery(String::new()), &state)
            .unwrap()
            .measure(&state, &[])
            .unwrap()
            .handled()
    };
    let mut frames = Frames::default();
    frames.pending.push(sample());
    let drawn = frames.pending.len();
    frames.pending.push(sample());
    frames.submitted(drawn);
    assert_eq!(frames.painted.len(), 1);
    assert_eq!(frames.pending.len(), 1);
    frames.hidden();
    assert!(frames.pending.is_empty() && frames.painted.is_empty());
}

#[derive(Default)]
pub struct Frames {
    pub pending: Vec<Handled>,
    painted: Vec<Handled>,
}

impl Frames {
    fn hidden(&mut self) {
        self.pending.clear();
        self.painted.clear();
    }

    pub fn update(&mut self, ctx: &eframe::egui::Context) {
        if self.pending.is_empty() && self.painted.is_empty() {
            return;
        }
        if ctx
            .input(|i| i.viewport().minimized == Some(true) || i.viewport().occluded == Some(true))
        {
            self.hidden();
        } else if let Some(desktop) = crate::DESKTOP.get() {
            for measurement in self.painted.drain(..) {
                measurement.painted(desktop.build.clone());
            }
        }
    }

    pub fn submitted(&mut self, drawn: usize) {
        self.painted.extend(self.pending.drain(..drawn));
    }
}
