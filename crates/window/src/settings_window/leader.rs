//! Leader mode: the language a leader speaks in, its own session and workers,
//! the tiers workers are started by and how far its discretion goes.

use dioxus::prelude::*;
use tsumugi_core::settings::{Act, Discretion, Tier, WorkerTier, WorkerTierFallback};
use tsumugi_model::profile::{AgentProfile, ProfileId};
use tsumugi_model::{Agent, ProfileModels, ProviderModel};

use super::usage_guard::{OrderButtons, reorder};
use super::{Change, set_number};
use crate::components::{
    EffortSelect, ModelPicker, NumberField, Select, SettingGroup, SettingRow, TextField, Toggle,
    effort_choices, kept_effort, models_of,
};
use crate::settings::Settings;

/// The tier as the settings hold it with `edit` made of it; a tier left with
/// no profile, model or effort is not defined.
fn edited_tier(
    tier: Option<&WorkerTier>,
    edit: impl FnOnce(&mut WorkerTier),
) -> Option<WorkerTier> {
    let mut next = tier.cloned().unwrap_or_default();
    edit(&mut next);
    next.model = next.model.trim().to_string();
    next.effort = next.effort.trim().to_string();
    (!next.fallbacks.is_empty()
        || next.profile.is_some()
        || !next.model.is_empty()
        || !next.effort.is_empty())
    .then_some(next)
}

fn tier_mut(settings: &mut Settings, tier: Tier) -> &mut Option<WorkerTier> {
    match tier {
        Tier::Light => &mut settings.worker_tiers.light,
        Tier::Standard => &mut settings.worker_tiers.standard,
        Tier::Heavy => &mut settings.worker_tiers.heavy,
    }
}

fn held(settings: &Settings, tier: Tier) -> Option<&WorkerTier> {
    settings.worker_tiers.resolve(tier).ok()
}

pub(super) fn profile_choices(profiles: &[AgentProfile]) -> Vec<(String, String)> {
    std::iter::once((String::new(), "Default".into()))
        .chain(profiles.iter().map(|profile| {
            (
                profile.id.to_string(),
                tsumugi_core::profiles::offered_as(profile),
            )
        }))
        .collect()
}

pub(super) fn catalog_models<'a>(
    catalog: &'a [ProfileModels],
    profiles: &[AgentProfile],
    profile: &ProfileId,
) -> &'a [ProviderModel] {
    let agent = profiles
        .iter()
        .find(|candidate| &candidate.id == profile)
        .map(AgentProfile::agent);
    models_of(catalog, profile, agent)
}

/// The tier with the model `model`, which clears the effort the model does
/// not take, the model being one of `profile`, the one it starts from.
fn edited_tier_model(
    tier: Option<&WorkerTier>,
    catalog: &[ProfileModels],
    (profile, agent): (&ProfileId, Agent),
    model: String,
) -> Option<WorkerTier> {
    edited_tier(tier, |tier| {
        tier.effort = kept_effort(catalog, profile, agent, &model, &tier.effort);
        tier.model = model;
    })
}

fn edited_tier_profile(
    tier: Option<&WorkerTier>,
    profile: Option<ProfileId>,
) -> Option<WorkerTier> {
    edited_tier(tier, |tier| {
        tier.profile = profile;
        tier.model.clear();
        tier.effort.clear();
    })
}

#[component]
pub(super) fn LeaderPane(
    now: Settings,
    catalog: Vec<ProfileModels>,
    change: Callback<Change>,
) -> Element {
    let profiles = tsumugi_core::profiles::startable(&now);
    let default = now.profile_of(now.default_agent()).id.clone();
    let leader_profile = now.leader.profile.clone();
    let leader_profile_value = leader_profile
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default();
    let effective_leader_profile = leader_profile.as_ref().unwrap_or(&default).clone();
    let leader_models = catalog_models(&catalog, &profiles, &effective_leader_profile);
    rsx! {
        SettingGroup { title: "Language",
            SettingRow { label: "Language", hint: "What a leader says to you, such as ja or en; empty for the language of the environment's locale. What you do not read stays English.",
                TextField {
                    value: "{now.language}",
                    placeholder: "environment's locale",
                    onchange: move |value: String| {
                        let language = value.trim().to_string();
                        change(Box::new(move |s: &mut Settings| s.language = language));
                    },
                }
            }
        }
        SettingGroup { title: "Leader",
            SettingRow { label: "Profile", hint: "The profile the leader's own session starts from, by id; empty for the profile new sessions start from.",
                Select {
                    label: "Leader profile",
                    value: "{leader_profile_value}",
                    choices: profile_choices(&profiles),
                    onchange: move |value: String| {
                        let profile = value.parse().ok();
                        change(Box::new(move |s: &mut Settings| {
                            s.leader.profile = profile;
                            s.leader.model.clear();
                        }));
                    }
                }
            }
            SettingRow { label: "Model", hint: "The model the leader's own session starts; empty for its agent's default.",
                ModelPicker {
                    class: "settings-command",
                    aria_label: "Leader model",
                    value: "{now.leader.model}",
                    models: leader_models.to_vec(),
                    onchange: move |model: String| {
                        change(Box::new(move |s: &mut Settings| s.leader.model = model));
                    },
                }
            }
            SettingRow { label: "Workers at once", hint: "The most workers a leader keeps at work.",
                NumberField {
                    min: "1", max: "32",
                    value: "{now.leader.max_workers}",
                    onchange: set_number::<u32>(change, |s, n| s.leader.max_workers = n),
                }
            }
            SettingRow {
                label: "Consult opener first",
                hint: "Supervised workers and task leaders with a requester ask their opener before asking you.",
                Toggle {
                    checked: now.delegation.ask_opener,
                    onchange: move |on: bool| {
                        change(Box::new(move |s: &mut Settings| s.delegation.ask_opener = on));
                    },
                }
            }
        }
        SettingGroup { title: "Worker tiers",
            for tier in Tier::ALL {
                WorkerTierRow {
                    key: "{tier.name()}", tier, now: now.clone(), profiles: profiles.clone(),
                    default: default.clone(), catalog: catalog.clone(), change,
                }
            }
        }
        SettingGroup { title: "Discretion: what the leader decides itself",
            for act in Act::ALL {
                SettingRow {
                    key: "{act.label()}",
                    label: act.label().to_string(),
                    hint: if now.leader.discretion.of(act) == Discretion::Ask {
                        "It asks you first.".to_string()
                    } else {
                        "It decides.".to_string()
                    },
                    Toggle {
                        checked: now.leader.discretion.of(act) == Discretion::Decide,
                        onchange: move |on: bool| {
                            let how = if on { Discretion::Decide } else { Discretion::Ask };
                            change(Box::new(move |s: &mut Settings| s.leader.discretion.set(act, how)));
                        },
                    }
                }
            }
        }
    }
}

fn edit_fallbacks(s: &mut Settings, tier: Tier, edit: impl FnOnce(&mut Vec<WorkerTierFallback>)) {
    let slot = tier_mut(s, tier);
    *slot = edited_tier(slot.as_ref(), |t| edit(&mut t.fallbacks));
}

#[component]
fn WorkerTierRow(
    tier: Tier,
    now: Settings,
    profiles: Vec<AgentProfile>,
    default: ProfileId,
    catalog: Vec<ProfileModels>,
    change: Callback<Change>,
) -> Element {
    let current = held(&now, tier).cloned().unwrap_or_default();
    let mut add_choices = profile_choices(&profiles);
    add_choices[0].1 = "Choose profile".into();
    add_choices.retain(|(id, _)| !current.fallbacks.iter().any(|f| f.profile.as_str() == id));
    let profile_value = current
        .profile
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default();
    let effective_profile = current.profile.as_ref().unwrap_or(&default).clone();
    let models = catalog_models(&catalog, &profiles, &effective_profile);
    let agent = profiles
        .iter()
        .find(|p| p.id == effective_profile)
        .map_or(Agent::Generic, AgentProfile::agent);
    let fallbacks = current.fallbacks.iter().map(|f| {
        let name = profiles
            .iter()
            .find(|p| p.id == f.profile)
            .map_or_else(|| f.profile.to_string(), tsumugi_core::profiles::offered_as);
        (f, name)
    });
    rsx! {
        SettingRow {
            label: tier.name().to_string(),
            hint: match tier {
                Tier::Light => "Small tasks.",
                Tier::Standard => "Tasks of ordinary size.",
                Tier::Heavy => "Large or hard tasks.",
            }.to_string(),
            Select {
                label: format!("{} profile", tier.name()),
                value: profile_value,
                choices: profile_choices(&profiles),
                onchange: move |value: String| {
                    let profile = value.parse().ok();
                    change(Box::new(move |s: &mut Settings| {
                        let next = edited_tier_profile(tier_mut(s, tier).as_ref(), profile);
                        *tier_mut(s, tier) = next;
                    }));
                }
            }
            ModelPicker {
                class: "settings-command",
                aria_label: format!("{} model", tier.name()),
                value: current.model.clone(),
                models: models.to_vec(),
                onchange: {
                    let (catalog, profile) = (catalog.clone(), effective_profile.clone());
                    move |value: String| {
                        let (catalog, profile) = (catalog.clone(), profile.clone());
                        change(Box::new(move |s: &mut Settings| {
                            let next = edited_tier_model(tier_mut(s, tier).as_ref(), &catalog, (&profile, agent), value);
                            *tier_mut(s, tier) = next;
                        }));
                    }
                },
            }
            EffortSelect {
                label: format!("{} effort", tier.name()),
                value: current.effort.clone(),
                choices: effort_choices(&catalog, &effective_profile, agent, &current.model),
                onchange: move |value: String| {
                    change(Box::new(move |s: &mut Settings| {
                        let next = edited_tier(tier_mut(s, tier).as_ref(), |t| t.effort = value);
                        *tier_mut(s, tier) = next;
                    }));
                }
            }
        }
        for (index, (f, name)) in fallbacks.enumerate() {
            SettingRow { label: name.clone(), hint: format!("{} fallback {}", tier.name(), index + 1),
                ModelPicker {
                    class: "settings-command",
                    aria_label: format!("{} fallback {} model", tier.name(), index + 1),
                    value: f.model.clone(),
                    models: catalog_models(&catalog, &profiles, &f.profile).to_vec(),
                    onchange: move |value: String| change(Box::new(move |s: &mut Settings| {
                        edit_fallbacks(s, tier, |list| {
                            if let Some(f) = list.get_mut(index) {
                                f.model = value;
                                f.effort.clear();
                            }
                        });
                    })),
                }
                EffortSelect {
                    label: format!("{} fallback {} effort", tier.name(), index + 1),
                    value: f.effort.clone(),
                    choices: effort_choices(&catalog, &f.profile,
                        profiles.iter().find(|p| p.id == f.profile).map_or(Agent::Generic, AgentProfile::agent), &f.model),
                    onchange: move |value: String| change(Box::new(move |s: &mut Settings| {
                        edit_fallbacks(s, tier, |list| {
                            if let Some(f) = list.get_mut(index) {
                                f.effort = value;
                            }
                        });
                    })),
                }
                OrderButtons {
                    name, index, count: current.fallbacks.len(),
                    edit: move |to| change(Box::new(move |s: &mut Settings| {
                        edit_fallbacks(s, tier, |list| reorder(list, index, to));
                    })),
                }
            }
        }
        SettingRow { label: format!("Add {} fallback", tier.name()), hint: "Tried before the usage guard's profiles.",
            Select {
                label: format!("Add {} fallback", tier.name()),
                value: String::new(),
                choices: add_choices,
                onchange: move |value: String| {
                    if let Ok(profile) = value.parse::<ProfileId>() {
                        change(Box::new(move |s: &mut Settings| edit_fallbacks(s, tier, |list| {
                            if !list.iter().any(|f| f.profile == profile) {
                                list.push(WorkerTierFallback { profile, model: String::new(), effort: String::new() });
                            }
                        })));
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tier_with_neither_a_profile_nor_a_model_is_not_defined() {
        assert_eq!(edited_tier(None, |t| t.model = "  ".into()), None);
        let kept = edited_tier(None, |t| t.model = " haiku ".into()).unwrap();
        assert_eq!(kept.model, "haiku");
        let emptied = edited_tier(Some(&kept), |t| t.model.clear());
        assert_eq!(emptied, None);
    }

    #[test]
    fn a_tier_is_written_into_its_own_place() {
        let mut settings = Settings::default();
        *tier_mut(&mut settings, Tier::Heavy) = edited_tier(None, |t| t.model = "opus".into());
        assert_eq!(settings.worker_tiers.heavy.as_ref().unwrap().model, "opus");
        assert!(settings.worker_tiers.light.is_none());
        assert_eq!(held(&settings, Tier::Heavy).unwrap().model, "opus");
        assert!(held(&settings, Tier::Light).is_none());
    }

    #[test]
    fn changing_a_tier_profile_clears_its_old_model() {
        let old: tsumugi_model::profile::ProfileId = "old".parse().unwrap();
        let new: tsumugi_model::profile::ProfileId = "new".parse().unwrap();
        let tier = WorkerTier {
            profile: Some(old),
            model: "custom-model".into(),
            ..Default::default()
        };
        assert_eq!(
            edited_tier_profile(Some(&tier), Some(new)),
            Some(WorkerTier {
                profile: Some("new".parse().unwrap()),
                ..Default::default()
            })
        );
    }

    #[test]
    fn changing_a_tier_model_clears_an_effort_the_model_does_not_take() {
        let profile: ProfileId = "claude".parse().unwrap();
        let listed = |id: &str, efforts: &[&str]| ProviderModel {
            id: id.into(),
            name: id.into(),
            efforts: efforts.iter().map(|e| e.to_string()).collect(),
            ..Default::default()
        };
        let catalog = [ProfileModels {
            profile: profile.clone(),
            agent: tsumugi_model::Agent::Claude,
            home: None,
            default: true,
            models: Some(vec![listed("opus", &["high"]), listed("haiku", &[])]),
        }];
        let tier = WorkerTier {
            fallbacks: Vec::new(),
            profile: Some(profile.clone()),
            model: "opus".into(),
            effort: "high".into(),
        };
        let kept = edited_tier_model(
            Some(&tier),
            &catalog,
            (&profile, tsumugi_model::Agent::Claude),
            "opus".into(),
        )
        .unwrap();
        assert_eq!(kept.effort, "high");
        let cleared = edited_tier_model(
            Some(&tier),
            &catalog,
            (&profile, tsumugi_model::Agent::Claude),
            "haiku".into(),
        )
        .unwrap();
        assert_eq!(
            (cleared.model.as_str(), cleared.effort.as_str()),
            ("haiku", "")
        );
        // An effort alone is a tier: the profile's default model at that effort.
        assert!(edited_tier(None, |t| t.effort = "low".into()).is_some());
    }

    #[test]
    fn catalog_models_match_both_profile_and_agent() {
        let profile = AgentProfile::builtin(tsumugi_model::Agent::Codex);
        let stale = ProfileModels {
            profile: profile.id.clone(),
            agent: tsumugi_model::Agent::Claude,
            home: None,
            default: false,
            models: Some(vec![ProviderModel {
                id: "stale".into(),
                name: "Stale".into(),
                description: String::new(),
                resolved: None,
                ..Default::default()
            }]),
        };
        let current = ProfileModels {
            profile: profile.id.clone(),
            agent: tsumugi_model::Agent::Codex,
            home: None,
            default: false,
            models: Some(vec![ProviderModel {
                id: "current".into(),
                name: "Current".into(),
                description: String::new(),
                resolved: None,
                ..Default::default()
            }]),
        };
        let catalog = [stale, current];
        let models = catalog_models(&catalog, std::slice::from_ref(&profile), &profile.id);
        assert_eq!(models[0].id, "current");
    }
}
