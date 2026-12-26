//! The usage guard: what is kept of each account's limits, and what becomes
//! of a start that would run on one with less left.

use dioxus::prelude::*;
use tsumugi_core::settings::{GuardAction, UsageGuardSettings};
use tsumugi_model::profile::{AgentProfile, ProfileId};
use tsumugi_model::{Agent, ProviderModel};
use tsumugi_protocol::AgentsWork;

use super::{Change, set_number};
use crate::components::{ModelPicker, NumberField, Select, SettingGroup, SettingRow, Toggle};
use crate::icons::{Icon, IconView};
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

/// What the user calls the profile `id`; the id when it is offered no more.
fn name_of(offered: &[ProviderModel], id: &ProfileId) -> String {
    offered
        .iter()
        .find(|p| p.id == id.as_str())
        .map_or_else(|| id.to_string(), |p| p.name.clone())
}

pub(super) fn reorder<T>(items: &mut Vec<T>, index: usize, to: Option<usize>) {
    if index >= items.len() {
        return;
    }
    match to {
        Some(i) if i < items.len() => items.swap(index, i),
        None => {
            items.remove(index);
        }
        _ => {}
    }
}

#[component]
pub(super) fn OrderButtons(
    name: String,
    index: usize,
    count: usize,
    edit: Callback<Option<usize>>,
) -> Element {
    rsx! {
        span { class: "dl-box-tools",
            button { class: "dl-tool", r#type: "button", disabled: index == 0,
                title: "Move {name} up", aria_label: "Move {name} up",
                onclick: move |_| edit(index.checked_sub(1)),
                IconView { icon: Icon::ChevronUp, size: 13 }
            }
            button { class: "dl-tool", r#type: "button", disabled: index + 1 >= count,
                title: "Move {name} down", aria_label: "Move {name} down",
                onclick: move |_| edit(Some(index + 1)),
                IconView { icon: Icon::ChevronDown, size: 13 }
            }
            button { class: "dl-tool danger", r#type: "button",
                title: "Remove {name}", aria_label: "Remove {name}",
                onclick: move |_| edit(None),
                IconView { icon: Icon::X, size: 13 }
            }
        }
    }
}

fn edit_profiles(s: &mut Settings, edit: impl FnOnce(&mut Vec<ProfileId>)) {
    let guard = &mut s.governor.usage_guard;
    let mut ids = guard.candidates().cloned().collect();
    edit(&mut ids);
    guard.set_candidates(ids);
}

#[derive(Clone, Copy)]
enum Reserve {
    Session,
    Week,
}

fn edit_reserve(guard: &mut UsageGuardSettings, agent: Agent, limit: Reserve, value: &str) {
    let value = if value.is_empty() {
        None
    } else if let Ok(n) = value.parse::<u8>() {
        Some(n)
    } else {
        return;
    };
    let entry = guard.agent_override(agent);
    let mut session = entry.and_then(|e| e.session_min_left_pct);
    let mut week = entry.and_then(|e| e.week_min_left_pct);
    match limit {
        Reserve::Session => session = value,
        Reserve::Week => week = value,
    }
    guard.set_agent_override(agent, session, week);
}

#[component]
pub(super) fn UsageGuard(now: Settings, agents: AgentsWork, change: Callback<Change>) -> Element {
    let guard = now.governor.usage_guard.clone();
    let mut reserves = Vec::new();
    for agent in Agent::ALL {
        let entry = guard.agent_override(agent);
        if entry.is_none() && !agents.of(agent).is_some_and(|facts| facts.usage_limits) {
            continue;
        }
        reserves.push((
            agent,
            Reserve::Session,
            "Session",
            entry.and_then(|e| e.session_min_left_pct),
            guard.session_min_left_pct,
        ));
        reserves.push((
            agent,
            Reserve::Week,
            "Week",
            entry.and_then(|e| e.week_min_left_pct),
            guard.week_min_left_pct,
        ));
    }
    let ids = guard.candidates().cloned().collect::<Vec<_>>();
    let profiles = found_by_name(&tsumugi_core::profiles::startable(&now));
    let names = ids
        .iter()
        .map(|id| name_of(&profiles, id))
        .collect::<Vec<_>>();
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
                for (agent, limit, name, value, shared) in reserves {
                    SettingRow {
                        key: "{agent.key()}-{name}",
                        label: format!("{} · Keep of the {name} limit (%)", agent.label()),
                        hint: "Leave blank to use the shared value. Enter 0 to ignore this limit.",
                        NumberField {
                            min: "0", max: "100",
                            placeholder: shared.to_string(),
                            value: value.map(|n| n.to_string()).unwrap_or_default(),
                            onchange: move |value: String| change(Box::new(move |s: &mut Settings| {
                                edit_reserve(&mut s.governor.usage_guard, agent, limit, &value);
                            })),
                        }
                    }
                }
                SettingRow { label: "When less is left", hint: "Asking holds the start until you choose. Fallback asks when all alternatives are short.",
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
                for (index, name) in names.into_iter().enumerate() {
                    SettingRow { label: name.clone(), hint: format!("Fallback {} · Uses this profile's model and effort.", index + 1),
                        OrderButtons {
                            name, index, count: ids.len(),
                            edit: move |to| change(Box::new(move |s: &mut Settings| {
                                edit_profiles(s, |ids| reorder(ids, index, to));
                            })),
                        }
                    }
                }
                SettingRow { label: "Add fallback", hint: "Profiles are tried in order on other accounts.",
                    ModelPicker {
                        class: "settings-command",
                        aria_label: "Add fallback profile",
                        default_label: "Choose profile",
                        value: String::new(),
                        models: profiles,
                        onchange: move |value: String| {
                            if let Ok(id) = value.parse::<ProfileId>() {
                                change(Box::new(move |s: &mut Settings| edit_profiles(s, |ids| {
                                    if !ids.contains(&id) {
                                        ids.push(id);
                                    }
                                })));
                            }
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

    #[test]
    fn clearing_both_limits_removes_only_the_edited_override() {
        let mut s = Settings::default();
        let guard = &mut s.governor.usage_guard;
        guard.set_agent_override(Agent::Generic, Some(7), None);
        edit_reserve(guard, Agent::Codex, Reserve::Session, "0");
        edit_reserve(guard, Agent::Codex, Reserve::Week, "25");
        assert_eq!(guard.session_min_left_pct_for(Agent::Codex), 0);
        edit_reserve(guard, Agent::Codex, Reserve::Session, "");
        assert_eq!(guard.session_min_left_pct_for(Agent::Codex), 20);
        assert_eq!(guard.week_min_left_pct_for(Agent::Codex), 25);
        edit_reserve(guard, Agent::Codex, Reserve::Week, "");
        assert_eq!(guard.agents.len(), 1);
        assert_eq!(guard.agents[0].agent, Agent::Generic);
    }

    #[test]
    fn fallback_buttons_name_the_profile_and_disable_moves_at_the_ends() {
        use dioxus::core::{AttributeValue, Mutation, Mutations};
        let mut dom = VirtualDom::new(|| {
            rsx! {
                OrderButtons { name: "Work", index: 0, count: 2, edit: move |_| {} }
                OrderButtons { name: "Home", index: 1, count: 2, edit: move |_| {} }
            }
        });
        let mut edits = Mutations::default();
        dom.rebuild(&mut edits);
        let attributes = |key| {
            edits
                .edits
                .iter()
                .filter_map(|edit| match edit {
                    Mutation::SetAttribute { name, value, .. } if *name == key => Some(value),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let labels = [
            "Move Work up",
            "Move Work down",
            "Remove Work",
            "Move Home up",
            "Move Home down",
            "Remove Home",
        ];
        for key in ["title", "aria-label"] {
            let values = attributes(key);
            assert_eq!(values.len(), labels.len());
            for (value, label) in values.into_iter().zip(labels) {
                assert!(matches!(value, AttributeValue::Text(text) if text == label));
            }
        }
        assert!(matches!(
            attributes("disabled").as_slice(),
            [
                AttributeValue::Bool(true),
                AttributeValue::Bool(false),
                AttributeValue::Bool(false),
                AttributeValue::Bool(true),
            ]
        ));
    }

    #[test]
    fn moving_and_removing_a_profile_keeps_the_legacy_first_choice() {
        let mut s = Settings::parse(
            "[governor.usage_guard]\nfallback_profile='one'\nfallback_profiles=['two','three']",
        )
        .unwrap();
        edit_profiles(&mut s, |v| reorder(v, 1, Some(0)));
        edit_profiles(&mut s, |v| reorder(v, 1, None));
        let guard = s.governor.usage_guard;
        assert_eq!(guard.fallback_profile.unwrap().as_str(), "two");
        assert_eq!(guard.fallback_profiles[0].as_str(), "three");
    }
    #[test]
    fn a_fallback_is_shown_by_its_name_and_by_its_id_once_it_is_gone() {
        let mut work = AgentProfile::builtin(Agent::Codex);
        work.id = "x1y2".parse().unwrap();
        work.name = "Work".into();
        let offered = found_by_name(&[work]);
        assert_eq!(name_of(&offered, &"x1y2".parse().unwrap()), offered[0].name);
        assert_eq!(name_of(&offered, &"gone".parse().unwrap()), "gone");
    }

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
