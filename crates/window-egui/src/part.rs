//! What a stage adds to the window from its own folder: the effects it carries out, the overlays and the side panel it
//! draws. The window asks every part in turn, so a stage needs no line in
//! the shared files. Tabs are drawn by a [`crate::pane_router::Pane`].
use crate::{client::State, sidebar::Draw};
use eframe::egui;
use tsumugi_core::{effect::Effect, msg::Msg, overlay::Holder, state::ViewState};

/// Called with [`State::parts`] borrowed: a part never asks for it.
pub trait Part {
    /// Carries out `effect`, or hands it back for the others. What it leads
    /// to goes to `out`; an ask of the host through [`State::ask`]. Each
    /// carries out effects of the window's own environment only.
    fn effect(&mut self, _state: &State, effect: Effect, _out: &mut Vec<Msg>) -> Option<Effect> {
        Some(effect)
    }

    /// Whether it draws the overlay `holder` as `view` has it. One that
    /// nobody draws is closed, and the user is told.
    fn draws(&self, _view: &ViewState, _holder: Holder) -> bool {
        false
    }

    /// An event while an overlay it draws is on top: true where the overlay
    /// takes it, false to leave it to egui, for its text fields. Unless a
    /// part says otherwise every key is the core's.
    fn input(&mut self, _state: &State, event: &egui::Event, out: &mut Vec<Msg>) -> bool {
        held(event, out)
    }

    /// What goes on while the window is not drawn too, before each frame. It
    /// draws nothing.
    fn work(&mut self, _ctx: &egui::Context, _draw: &mut Draw<'_>) {}

    /// The details panel, drawn before the content takes what is left.
    fn side(&mut self, _ui: &mut egui::Ui, _draw: &mut Draw<'_>) {}

    /// Whether [`Part::side`] draws the details panel.
    fn details(&self) -> bool {
        false
    }

    /// Overlays, each frame, open or not.
    fn show(&mut self, _ctx: &egui::Context, _draw: &mut Draw<'_>) {}
}

/// Hands a pressed key to what the core has open.
pub fn held(event: &egui::Event, out: &mut Vec<Msg>) -> bool {
    if let egui::Event::Key {
        key,
        modifiers,
        pressed: true,
        ..
    } = event
    {
        out.push(Msg::HeldKey(crate::input::key(*key, *modifiers)));
    }
    matches!(event, egui::Event::Key { .. } | egui::Event::Text(_))
}

pub fn all() -> Vec<Box<dyn Part>> {
    vec![
        crate::everyday::part(),
        crate::conversation::part(),
        crate::capture::part(),
        crate::work::part(),
        crate::socket::part(),
        #[cfg(target_os = "linux")]
        crate::input_context::part(),
        crate::details::part(),
        crate::review::part(),
        crate::viewers::part(),
        crate::board::part(),
        crate::browser::part(),
        crate::issues::part(),
        crate::forms::part(),
        crate::settings::part(),
    ]
}
