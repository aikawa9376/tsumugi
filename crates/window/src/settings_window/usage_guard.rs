//! The usage guard: what is kept of each account's limits, and what becomes
//! of a start that would run on one with less left.

use dioxus::prelude::*;
use tsumugi_core::settings::GuardAction;
use tsumugi_model::Agent;
use tsumugi_model::profile::ProfileId;
use tsumugi_protocol::AgentsWork;

use super::{Change, set_number};
use crate::components::{ModelPicker, NumberField, Select, SettingGroup, SettingRow, Toggle};
use crate::icons::{Icon, IconView};
use crate::settings::Settings;
use tsumugi_window_shared::settings_edit::{
    Reserve, action_choices, edit_profiles, edit_reserve, found_by_name, name_of, reorder,
};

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
}
