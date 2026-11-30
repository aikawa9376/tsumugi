//! Leader mode: the language a leader speaks in, its own session and workers,
//! the tiers workers are started by and how far its discretion goes.

use dioxus::prelude::*;
use tsumugi_core::settings::{Act, Discretion, Tier, WorkerTier};
use tsumugi_model::profile::{AgentProfile, ProfileId};
use tsumugi_model::{ProfileModels, ProviderModel};

use super::{Change, set_number};
use crate::components::{NumberField, SettingGroup, SettingRow, TextField, Toggle};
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

fn profile_choices(
    profiles: &[AgentProfile],
    selected: Option<&ProfileId>,
) -> Vec<(String, String)> {
    let mut choices = vec![(String::new(), "Default".into())];
    choices.extend(profiles.iter().map(|profile| {
        (
            profile.id.to_string(),
            tsumugi_core::profiles::offered_as(profile),
        )
    }));
    if let Some(selected) = selected
        && !profiles.iter().any(|profile| &profile.id == selected)
    {
        choices.push((selected.to_string(), selected.to_string()));
    }
    choices
}

fn model_choices(models: &[ProviderModel], selected: &str) -> Vec<ProviderModel> {
    let mut choices = models.to_vec();
    if !selected.is_empty() && !models.iter().any(|model| model.id == selected) {
        choices.push(ProviderModel {
            id: selected.into(),
            name: selected.into(),
            description: String::new(),
            resolved: None,
        });
    }
    choices
}

fn catalog_models<'a>(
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
    let leader_models = model_choices(
        catalog_models(&catalog, &profiles, &effective_leader_profile),
        &now.leader.model,
    );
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
                select {
                    aria_label: "Leader profile",
                    value: "{leader_profile_value}",
                    onchange: move |event| {
                        let profile = event.value().parse().ok();
                        change(Box::new(move |s: &mut Settings| {
                            s.leader.profile = profile;
                            s.leader.model.clear();
                        }));
                    },
                    for (id, label) in profile_choices(&profiles, leader_profile.as_ref()) {
                        option { key: "{id}", value: "{id}", selected: id == leader_profile_value, "{label}" }
                    }
                }
            }
            SettingRow { label: "Model", hint: "The model the leader's own session starts; empty for its agent's default.",
                select {
                    aria_label: "Leader model",
                    value: "{now.leader.model}",
                    onchange: move |event| {
                        let model = event.value();
                        change(Box::new(move |s: &mut Settings| s.leader.model = model));
                    },
                    option { value: "", selected: now.leader.model.is_empty(), "Default" }
                    for model in leader_models {
                        option { key: "{model.id}", value: "{model.id}", selected: model.id == now.leader.model, "{model.name}" }
                    }
                }
            }
            SettingRow { label: "Workers at once", hint: "The most workers a leader keeps at work.",
                NumberField {
                    min: "1", max: "32",
                    value: "{now.leader.max_workers}",
                    onchange: set_number::<u32>(change, |s, n| s.leader.max_workers = n),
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
    let models = model_choices(
        catalog_models(&catalog, &profiles, &effective_profile),
        &current.model,
    );
    rsx! {
        SettingRow {
            label: tier.name().to_string(),
            hint: match tier {
                Tier::Light => "Small tasks.",
                Tier::Standard => "Tasks of ordinary size.",
                Tier::Heavy => "Large or hard tasks.",
            }.to_string(),
            select {
                value: "{profile_value}",
                aria_label: format!("{} profile", tier.name()),
                onchange: move |event| {
                    let profile = event.value().parse().ok();
                    change(Box::new(move |s: &mut Settings| {
                        let next = edited_tier_profile(tier_mut(s, tier).as_ref(), profile);
                        *tier_mut(s, tier) = next;
                    }));
                },
                for (id, label) in profile_choices(&profiles, current.profile.as_ref()) {
                    option { key: "{id}", value: "{id}", selected: id == profile_value, "{label}" }
                }
            }
            select {
                value: "{current.model}",
                aria_label: format!("{} model", tier.name()),
                onchange: move |event| {
                    let value = event.value();
                    change(Box::new(move |s: &mut Settings| {
                        let next = edited_tier(tier_mut(s, tier).as_ref(), |t| t.model = value);
                        *tier_mut(s, tier) = next;
                    }));
                },
                option { value: "", selected: current.model.is_empty(), "Default" }
                for model in models {
                    option { key: "{model.id}", value: "{model.id}", selected: model.id == current.model, "{model.name}" }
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
    fn profile_choices_keep_a_saved_profile_missing_from_the_candidates() {
        let profile: tsumugi_model::profile::ProfileId = "removed-profile".parse().unwrap();
        let choices = profile_choices(&[], Some(&profile));
        assert_eq!(
            choices,
            [
                (String::new(), "Default".into()),
                ("removed-profile".into(), "removed-profile".into())
            ]
        );
    }

    #[test]
    fn model_choices_keep_a_saved_model_missing_from_the_catalog() {
        let choices = model_choices(&[], "custom-model");
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].id, "custom-model");
        assert_eq!(choices[0].name, "custom-model");
    }

    #[test]
    fn changing_a_tier_profile_clears_its_old_model() {
        let old: tsumugi_model::profile::ProfileId = "old".parse().unwrap();
        let new: tsumugi_model::profile::ProfileId = "new".parse().unwrap();
        let tier = WorkerTier {
            profile: Some(old),
            model: "custom-model".into(),
        };
        assert_eq!(
            edited_tier_profile(Some(&tier), Some(new)),
            Some(WorkerTier {
                profile: Some("new".parse().unwrap()),
                model: String::new()
            })
        );
    }
}
