//! Leader mode: the language a leader speaks in, its own session and workers,
//! the tiers workers are started by and how far its discretion goes.

use dioxus::prelude::*;
use tsumugi_core::settings::{Act, Discretion, Tier, WorkerTier};
use tsumugi_model::profile::{AgentProfile, ProfileId};
use tsumugi_model::{ProfileModels, ProviderModel};

use super::{Change, set_number};
use crate::components::{NumberField, Select, SettingGroup, SettingRow, TextField, Toggle};
use crate::settings::Settings;

/// The tier as the settings hold it with `edit` made of it; a tier left with
/// neither a profile nor a model is not defined.
fn edited_tier(
    tier: Option<&WorkerTier>,
    edit: impl FnOnce(&mut WorkerTier),
) -> Option<WorkerTier> {
    let mut next = tier.cloned().unwrap_or_default();
    edit(&mut next);
    next.model = next.model.trim().to_string();
    (next.profile.is_some() || !next.model.is_empty()).then_some(next)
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

pub(super) fn model_choices(models: &[ProviderModel]) -> Vec<(String, String)> {
    std::iter::once((String::new(), "Default".into()))
        .chain(
            models
                .iter()
                .map(|model| (model.id.clone(), model.name.clone())),
        )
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
    catalog
        .iter()
        .find(|entry| &entry.profile == profile && agent.is_none_or(|agent| entry.agent == agent))
        .and_then(|entry| entry.models.as_deref())
        .unwrap_or_default()
}

fn edited_tier_profile(
    tier: Option<&WorkerTier>,
    profile: Option<ProfileId>,
) -> Option<WorkerTier> {
    edited_tier(tier, |tier| {
        tier.profile = profile;
        tier.model.clear();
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
                Select {
                    label: "Leader model",
                    value: "{now.leader.model}",
                    choices: model_choices(leader_models),
                    onchange: move |event| {
                        let model = event;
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
    let profile_value = current
        .profile
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default();
    let effective_profile = current.profile.as_ref().unwrap_or(&default).clone();
    let models = catalog_models(&catalog, &profiles, &effective_profile);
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
            Select {
                label: format!("{} model", tier.name()),
                value: current.model.clone(),
                choices: model_choices(models),
                onchange: move |value| {
                    change(Box::new(move |s: &mut Settings| {
                        let next = edited_tier(tier_mut(s, tier).as_ref(), |t| t.model = value);
                        *tier_mut(s, tier) = next;
                    }));
                }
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
    fn model_choices_start_with_default_and_use_catalog_names() {
        let model = ProviderModel {
            id: "sonnet".into(),
            name: "Claude Sonnet".into(),
            description: String::new(),
            resolved: None,
            ..Default::default()
        };
        assert_eq!(
            model_choices(&[model]),
            [
                (String::new(), "Default".into()),
                ("sonnet".into(), "Claude Sonnet".into())
            ]
        );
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
