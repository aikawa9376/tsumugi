//! The usage guard: what is kept of each account's limits, and what becomes
//! of a start that would run on one with less left.

use dioxus::prelude::*;
use tsumugi_core::settings::GuardAction;
use tsumugi_model::ProviderModel;
use tsumugi_model::profile::AgentProfile;

use super::{Change, set_number};
use crate::components::{ModelPicker, NumberField, Select, SettingGroup, SettingRow, Toggle};
use crate::settings::Settings;

fn action_choices() -> Vec<(String, String)> {
    GuardAction::ALL
        .into_iter()
        .map(|action| {
            let name = match action {
                GuardAction::Ask => "Ask me",
                GuardAction::Fallback => "Use the fallback profile",
                GuardAction::Pause => "Wait for the reset",
            };
            (action.word().into(), name.into())
        })
        .collect()
}

/// `profiles` as the rows of the list that finds one by what is typed.
fn found_by_name(profiles: &[AgentProfile]) -> Vec<ProviderModel> {
    profiles
        .iter()
        .map(|profile| ProviderModel {
            id: profile.id.to_string(),
            resolved: None,
            name: tsumugi_core::profiles::offered_as(profile),
            description: profile.agent().label().into(),
            efforts: Vec::new(),
            default_effort: None,
        })
        .collect()
}

#[component]
pub(super) fn UsageGuard(now: Settings, change: Callback<Change>) -> Element {
    let guard = now.governor.usage_guard.clone();
    let profiles = found_by_name(&tsumugi_core::profiles::startable(&now));
    rsx! {
        SettingGroup { title: "Usage guard",
            SettingRow {
                label: "Hold starts when usage is low",
                hint: "Hold what the queue starts, and what a session opens, while the account it would run on has less left than below. Sessions you start yourself are never held, nor is an account whose usage cannot be read.",
                Toggle {
                    checked: guard.enabled,
                    onchange: move |on| change(Box::new(move |s: &mut Settings| s.governor.usage_guard.enabled = on)),
                }
            }
            if guard.enabled {
                SettingRow { label: "Keep of the Session limit (%)", hint: "A start is held while less is left; 0 leaves this limit out.",
                    NumberField {
                        min: "0", max: "100",
                        value: "{guard.session_min_left_pct}",
                        onchange: set_number::<u8>(change, |s, n| s.governor.usage_guard.session_min_left_pct = n),
                    }
                }
                SettingRow { label: "Keep of the Week limit (%)", hint: "A start is held while less is left; 0 leaves this limit out.",
                    NumberField {
                        min: "0", max: "100",
                        value: "{guard.week_min_left_pct}",
                        onchange: set_number::<u8>(change, |s, n| s.governor.usage_guard.week_min_left_pct = n),
                    }
                }
                SettingRow { label: "When less is left", hint: "Asking holds the start until you choose. The fallback profile asks too when it is short itself.",
                    Select {
                        label: "When less is left",
                        value: guard.action.word(),
                        choices: action_choices(),
                        onchange: move |value: String| {
                            if let Some(action) = GuardAction::parse(&value) {
                                change(Box::new(move |s: &mut Settings| s.governor.usage_guard.action = action));
                            }
                        },
                    }
                }
                SettingRow { label: "Fallback profile", hint: "Offered in place of a profile that runs low, with its own model. It has to be another account.",
                    ModelPicker {
                        class: "settings-command",
                        aria_label: "Fallback profile",
                        default_label: "None",
                        value: guard.fallback_profile.as_ref().map(ToString::to_string).unwrap_or_default(),
                        models: profiles,
                        onchange: move |value: String| {
                            let profile = value.parse().ok();
                            change(Box::new(move |s: &mut Settings| s.governor.usage_guard.fallback_profile = profile));
                        },
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::rows;
    use tsumugi_model::Agent;

    #[test]
    fn a_fallback_profile_is_found_by_its_name_or_its_agent() {
        let mut work = AgentProfile::builtin(Agent::Codex);
        work.id = "work".parse().unwrap();
        work.name = "Night shift".into();
        let listed = found_by_name(&[AgentProfile::builtin(Agent::Claude), work]);
        for query in ["night", "codex"] {
            let found = rows(&listed, query, "", false);
            assert_eq!(found.last().unwrap().value(), "work", "{query}");
            assert_eq!(found.len(), 2);
        }
    }

    #[test]
    fn every_action_is_offered_by_the_word_it_is_kept_as() {
        for (word, _) in action_choices() {
            assert!(GuardAction::parse(&word).is_some());
        }
        assert_eq!(action_choices().len(), GuardAction::ALL.len());
    }
}
