//! Screen capture and image annotation overlays (`Holder::Capture`,
//! `Holder::Annotation`).
mod annotate;
mod screen;

use crate::{client::State, part::Part, sidebar::Draw};
use eframe::egui;
use std::time::Instant;
use tsumugi_core::{
    effect::Effect,
    msg::Msg,
    overlay::{self, Holder},
    state::ViewState,
};

pub use annotate::request as open_annotation;

fn deadline_id() -> egui::Id {
    egui::Id::unique("capture-deadline")
}

fn set_deadline(ctx: &egui::Context, deadline: Instant) {
    ctx.data_mut(|data| data.insert_temp(deadline_id(), deadline));
}

/// When the countdown under way ends, as the capture that runs it told.
pub(crate) fn deadline(ctx: &egui::Context) -> Option<Instant> {
    ctx.data(|data| data.get_temp(deadline_id()))
}

#[derive(Default)]
struct Stage {
    screen: screen::Capture,
    annotate: annotate::Annotate,
}

pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}

impl Part for Stage {
    fn effect(&mut self, state: &State, effect: Effect, out: &mut Vec<Msg>) -> Option<Effect> {
        match effect {
            Effect::CaptureScreen { id, delay } => self.screen.take(state, id, delay),
            Effect::KeepCapture {
                keeping,
                tab,
                screen,
                part,
            } => self.screen.keep(state, keeping, tab, screen, part, out),
            Effect::RecordScreen { id } => self.screen.record(state, id, None),
            Effect::RecordRegion { id, screen, part } => {
                self.screen.record_part(state, id, screen, part, out)
            }
            Effect::StopRecording { id } => self.screen.stop(id),
            Effect::KeepClip { keeping, tab } => self.screen.keep_clip(state, keeping, tab, out),
            Effect::DropCapture => self.screen.drop_stills(),
            Effect::Annotation(action) => self.annotate.action(state, action, out),
            other => return Some(other),
        }
        None
    }

    fn draws(&self, view: &ViewState, holder: Holder) -> bool {
        match holder {
            Holder::Capture => view
                .overlays
                .capture
                .as_ref()
                .is_some_and(tsumugi_core::capture::Capture::choosing),
            Holder::Annotation => view.overlays.annotation,
            _ => false,
        }
    }

    fn input(&mut self, state: &State, event: &egui::Event, out: &mut Vec<Msg>) -> bool {
        match overlay::holder(&state.view) {
            Some(Holder::Annotation) => self.annotate.input(state, event, out),
            Some(Holder::Capture) => crate::part::held(event, out),
            _ => false,
        }
    }

    fn work(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        // A capture put off for some seconds is of what stands over the window.
        self.screen.receive(ctx, draw.out);
    }

    fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        self.screen.show(ctx, draw);
        self.annotate.show(ctx, draw);
    }
}
