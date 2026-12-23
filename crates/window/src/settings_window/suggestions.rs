//! Prompt suggestions: whether the Android app is offered prompts to tap, and
//! the model asked once after a turn ends for more than the agent's own; and
//! the model that corrects what is dictated there, which also looks for
//! lessons.

use dioxus::prelude::*;
use tsumugi_core::settings::{Refiner, Suggester};
use tsumugi_model::profile::AgentProfile;
use tsumugi_model::{Agent, ProfileModels};

use super::Change;
use super::leader::{catalog_models, profile_choices};
use crate::components::{ModelPicker, Select, SettingGroup, SettingRow, Toggle};
use crate::settings::Settings;

/// What switching the model on starts from: the cheapest Claude model of the
/// first Claude profile, else the agent's own default for the profile new
/// sessions start from, which the user then chooses.
fn cheap(profiles: &[AgentProfile]) -> Suggester {
    match profiles.iter().find(|p| p.agent() == Agent::Claude) {
        Some(claude) => Suggester {
            profile: Some(claude.id.clone()),
            model: "haiku".into(),
        },
        None => Suggester::default(),
    }
}

/// What choosing the model that corrects dictation starts from: the same
/// small model.
fn quick(profiles: &[AgentProfile]) -> Refiner {
    let Suggester { profile, model } = cheap(profiles);
    Refiner { profile, model }
}

#[component]
fn VoiceInputGroup(
    now: Settings,
    catalog: Vec<ProfileModels>,
    change: Callback<Change>,
) -> Element {
    let profiles = tsumugi_core::profiles::startable(&now);
    let refiner = now.voice_input.refiner.clone();
    let held = refiner.clone().unwrap_or_default();
    let profile_value = held
        .profile
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default();
    let default = now.profile_of(now.default_agent()).id.clone();
    let effective = held.profile.as_ref().unwrap_or(&default).clone();
    let models = catalog_models(&catalog, &profiles, &effective);
    let starts_from = quick(&profiles);
    rsx! {
        SettingGroup { title: "Voice input",
            SettingRow {
                label: "Choose the model",
                hint: "The model that corrects what you dictate in the Android app, once each time you finish. Off, it is the one chosen for suggestions, else the default profile's, on Haiku for Claude.",
                Toggle {
                    checked: refiner.is_some(),
                    onchange: move |on: bool| {
                        let starts_from = starts_from.clone();
                        change(Box::new(move |s: &mut Settings| {
                            s.voice_input.refiner = on.then_some(starts_from);
                        }));
                    },
                }
            }
            if refiner.is_some() {
                SettingRow { label: "Profile", hint: "The profile whose agent is run, in its own login; empty for the profile new sessions start from.",
                    Select {
                        label: "Voice input profile",
                        value: profile_value,
                        choices: profile_choices(&profiles),
                        onchange: move |value: String| {
                            let profile = value.parse().ok();
                            change(Box::new(move |s: &mut Settings| {
                                if let Some(r) = &mut s.voice_input.refiner {
                                    r.profile = profile;
                                    r.model.clear();
                                }
                            }));
                        }
                    }
                }
                SettingRow { label: "Model", hint: "A small, quick model: you wait for it after dictating.",
                    ModelPicker {
                        class: "settings-command",
                        aria_label: "Voice input model",
                        value: held.model.clone(),
                        models: models.to_vec(),
                        onchange: move |model: String| {
                            change(Box::new(move |s: &mut Settings| {
                                if let Some(r) = &mut s.voice_input.refiner {
                                    r.model = model;
                                }
                            }));
                        },
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn SuggestionsPane(
    now: Settings,
    catalog: Vec<ProfileModels>,
    change: Callback<Change>,
) -> Element {
    let profiles = tsumugi_core::profiles::startable(&now);
    let default = now.profile_of(now.default_agent()).id.clone();
    let generator = now.suggestions.generator.clone();
    let held = generator.clone().unwrap_or_default();
    let profile_value = held
        .profile
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default();
    let effective = held.profile.as_ref().unwrap_or(&default).clone();
    let models = catalog_models(&catalog, &profiles, &effective);
    let starts_from = cheap(&profiles);
    rsx! {
        SettingGroup { title: "Prompt suggestions",
            SettingRow {
                label: "Suggest prompts",
                hint: "Offer prompts to tap above the Android app's input field: the one the agent itself suggests, and those a model makes. Off, none is read and no model is run.",
                Toggle {
                    checked: now.suggestions.enabled,
                    onchange: move |on: bool| {
                        change(Box::new(move |s: &mut Settings| s.suggestions.enabled = on));
                    },
                }
            }
            SettingRow {
                label: "Ask a model for more",
                hint: "After a turn ends in a session the app shows or one that waits on you, run a model once for a few short follow-ups. Off, only the agent's own suggestion is offered, at no cost.",
                Toggle {
                    checked: generator.is_some(),
                    onchange: move |on: bool| {
                        let starts_from = starts_from.clone();
                        change(Box::new(move |s: &mut Settings| {
                            s.suggestions.generator = on.then_some(starts_from);
                        }));
                    },
                }
            }
            if generator.is_some() {
                SettingRow { label: "Profile", hint: "The profile whose agent is run, in its own login; empty for the profile new sessions start from.",
                    Select {
                        label: "Suggestion profile",
                        value: profile_value,
                        choices: profile_choices(&profiles),
                        onchange: move |value: String| {
                            let profile = value.parse().ok();
                            change(Box::new(move |s: &mut Settings| {
                                if let Some(g) = &mut s.suggestions.generator {
                                    g.profile = profile;
                                    g.model.clear();
                                }
                            }));
                        }
                    }
                }
                SettingRow { label: "Model", hint: "A small, cheap model: it is run once for each turn that ends.",
                    ModelPicker {
                        class: "settings-command",
                        aria_label: "Suggestion model",
                        value: held.model.clone(),
                        models: models.to_vec(),
                        onchange: move |model: String| {
                            change(Box::new(move |s: &mut Settings| {
                                if let Some(g) = &mut s.suggestions.generator {
                                    g.model = model;
                                }
                            }));
                        },
                    }
                }
            }
        }
        VoiceInputGroup { now: now.clone(), catalog: catalog.clone(), change }
        SettingGroup { title: "Lessons",
            SettingRow {
                label: "Look for lessons",
                hint: "When a task's worker or leader reports its end, or a commit passes the gate after a failure, run the voice input model once to look for a lesson for the next worker. One found waits in Catch Up and is written only where you approve it. Off, no model is run.",
                Toggle {
                    checked: now.lessons.enabled,
                    onchange: move |on: bool| {
                        change(Box::new(move |s: &mut Settings| s.lessons.enabled = on));
                    },
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_the_model_on_starts_from_haiku_of_a_claude_profile_when_there_is_one() {
        let claude = AgentProfile::builtin(Agent::Claude);
        let codex = AgentProfile::builtin(Agent::Codex);
        let chosen = cheap(&[codex.clone(), claude.clone()]);
        assert_eq!(chosen.profile, Some(claude.id));
        assert_eq!(chosen.model, "haiku");
        assert_eq!(cheap(&[codex]), Suggester::default());
    }
}
