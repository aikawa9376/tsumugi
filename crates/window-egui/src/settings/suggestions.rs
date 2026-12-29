//! Prompt suggestions for the Android app, the model that corrects what is
//! dictated there, and the search for lessons.
use super::widgets::Cx;
use crate::forms::parts::section;
use eframe::egui::Ui;
use tsumugi_core::settings::Settings;
use tsumugi_window_shared::settings_edit::{catalog_models, cheap, profile_choices, quick};

pub fn show(ui: &mut Ui, cx: &mut Cx<'_, '_>, now: &Settings) {
    let theme = cx.theme();
    let state = cx.draw.state;
    let work = state.view.hosts.work(cx.env);
    let catalog = work.map_or(&[][..], |w| w.profile_models.as_slice());
    let profiles = tsumugi_core::profiles::startable(now);
    let default = now.profile_of(now.default_agent()).id.clone();

    section(ui, theme, "Prompt suggestions");
    cx.toggle(
        ui,
        "Suggest prompts",
        "Offer prompts to tap above the Android app's input field: the one the agent itself suggests, and those a model makes. Off, none is read and no model is run.",
        now.suggestions.enabled,
        |s, on| s.suggestions.enabled = on,
    );
    let generator = now.suggestions.generator.as_ref();
    let starts_from = cheap(&profiles);
    cx.toggle(
        ui,
        "Ask a model for more",
        "After a turn ends in a session the app shows or one that waits on you, run a model once for a few short follow-ups. Off, only the agent's own suggestion is offered, at no cost.",
        generator.is_some(),
        move |s, on| s.suggestions.generator = on.then_some(starts_from),
    );
    if let Some(held) = generator {
        let chosen = held.profile.as_ref().map(ToString::to_string);
        cx.choice(
            ui,
            "Suggestion profile",
            "The profile whose agent is run, in its own login; empty for the profile new sessions start from.",
            chosen.unwrap_or_default(),
            profile_choices(&profiles),
            |s, value| {
                if let Some(g) = &mut s.suggestions.generator {
                    g.profile = value.parse().ok();
                    g.model.clear();
                }
            },
        );
        let effective = held.profile.as_ref().unwrap_or(&default);
        cx.model(
            ui,
            "Suggestion model",
            "A small, cheap model: it is run once for each turn that ends.",
            "Default",
            &held.model,
            catalog_models(catalog, &profiles, effective),
            |s, model| {
                if let Some(g) = &mut s.suggestions.generator {
                    g.model = model;
                }
            },
        );
    }

    section(ui, theme, "Voice input");
    let refiner = now.voice_input.refiner.as_ref();
    let starts_from = quick(&profiles);
    cx.toggle(
        ui,
        "Choose the model",
        "The model that corrects what you dictate in the Android app, once each time you finish. Off, it is the one chosen for suggestions, else the default profile's, on Haiku for Claude.",
        refiner.is_some(),
        move |s, on| s.voice_input.refiner = on.then_some(starts_from),
    );
    if let Some(held) = refiner {
        let chosen = held.profile.as_ref().map(ToString::to_string);
        cx.choice(
            ui,
            "Voice input profile",
            "The profile whose agent is run, in its own login; empty for the profile new sessions start from.",
            chosen.unwrap_or_default(),
            profile_choices(&profiles),
            |s, value| {
                if let Some(r) = &mut s.voice_input.refiner {
                    r.profile = value.parse().ok();
                    r.model.clear();
                }
            },
        );
        let effective = held.profile.as_ref().unwrap_or(&default);
        cx.model(
            ui,
            "Voice input model",
            "A small, quick model: you wait for it after dictating.",
            "Default",
            &held.model,
            catalog_models(catalog, &profiles, effective),
            |s, model| {
                if let Some(r) = &mut s.voice_input.refiner {
                    r.model = model;
                }
            },
        );
    }

    section(ui, theme, "Lessons");
    cx.toggle(
        ui,
        "Look for lessons",
        "When a task's worker or leader reports its end, or a commit passes the gate after a failure, run the voice input model once to look for a lesson for the next worker. One found waits in Catch Up and is written only where you approve it. Off, no model is run.",
        now.lessons.enabled,
        |s, on| s.lessons.enabled = on,
    );
}
