//! Named session launches.
use super::widgets::Cx;
use crate::forms::parts::{Weight, button, next_card, row, section};
use eframe::egui::Ui;
use tsumugi_core::settings::{AgentPreset, Settings, WorkerTierFallback};
use tsumugi_model::{
    Agent, ProfileModels,
    profile::{AgentProfile, ProfileId},
};
use tsumugi_window_shared::{
    launch::effort_choices,
    settings_edit::{catalog_models, profile_choices, reorder},
};

pub fn show(ui: &mut Ui, cx: &mut Cx<'_, '_>, now: &Settings) {
    let theme = cx.theme();
    let state = cx.draw.state;
    let work = state.view.hosts.work(cx.env);
    let catalog = work.map_or(&[][..], |w| w.profile_models.as_slice());
    let profiles = tsumugi_core::profiles::startable(now);
    let default = now.profile_of(now.default_agent()).id.clone();

    section(ui, theme, "Agent presets");
    let says = "Named ways to start a session, chosen in a draft and by agents.";
    if row(ui, theme, "New preset", says, |ui| {
        button(ui, theme, Weight::Plain, "Add preset", true)
    }) {
        cx.changes.push(Box::new(add_preset));
    }
    for (i, p) in now.presets.iter().enumerate() {
        next_card(ui, theme);
        ui.push_id(i, |ui| {
            if let Some(to) = cx.order(ui, &p.name, &p.description, i, now.presets.len()) {
                cx.changes
                    .push(Box::new(move |s| reorder(&mut s.presets, i, to)));
            }
            preset_rows(ui, cx, now, i, &profiles, &default, catalog);
        });
    }
}
fn add_preset(s: &mut Settings) {
    let name = (1..)
        .map(|i| format!("preset-{i}"))
        .find(|n| !s.presets.iter().any(|p| &p.name == n))
        .unwrap();
    s.presets.push(AgentPreset {
        name,
        ..Default::default()
    });
}
fn edit_fallbacks(s: &mut Settings, i: usize, edit: impl FnOnce(&mut Vec<WorkerTierFallback>)) {
    if let Some(p) = s.presets.get_mut(i) {
        edit(&mut p.fallbacks);
    }
}

fn agent_of(profiles: &[AgentProfile], id: &ProfileId) -> Agent {
    let profile = profiles.iter().find(|p| &p.id == id);
    profile.map_or(Agent::Generic, AgentProfile::agent)
}

fn preset_rows(
    ui: &mut Ui,
    cx: &mut Cx<'_, '_>,
    now: &Settings,
    tier: usize,
    profiles: &[AgentProfile],
    default: &ProfileId,
    catalog: &[ProfileModels],
) {
    let current = &now.presets[tier];
    let effective = current.profile.clone().unwrap_or_else(|| default.clone());
    let agent = agent_of(profiles, &effective);
    let name = &current.name;
    cx.text(
        ui,
        "Name",
        "What a session is started by.",
        name,
        1,
        "review",
        move |s, v| {
            let v = v.trim();
            if !v.is_empty()
                && !s.presets.iter().any(|p| p.name == v)
                && let Some(p) = s.presets.get_mut(tier)
            {
                p.name = v.into();
            }
        },
    );
    cx.text(
        ui,
        "Description",
        "Shown where a preset is chosen.",
        &current.description,
        1,
        "",
        move |s, v| {
            if let Some(p) = s.presets.get_mut(tier) {
                p.description = v.into()
            }
        },
    );
    cx.text(
        ui,
        "Skill",
        "A skill the session is told to use.",
        current.skill.as_deref().unwrap_or_default(),
        1,
        "",
        move |s, v| {
            if let Some(p) = s.presets.get_mut(tier) {
                p.skill = (!v.trim().is_empty()).then(|| v.trim().into())
            }
        },
    );
    cx.text(
        ui,
        "Role prompt",
        "Told to the session before the first message.",
        &current.prompt,
        3,
        "",
        move |s, v| {
            if let Some(p) = s.presets.get_mut(tier) {
                p.prompt = v.into()
            }
        },
    );
    let tasks = "Leave empty for the default profile.";
    cx.choice(
        ui,
        "Profile",
        tasks,
        current
            .profile
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default(),
        profile_choices(profiles),
        move |s, value| {
            if let Some(p) = s.presets.get_mut(tier) {
                p.profile = value.parse().ok();
                p.model.clear();
                p.effort.clear();
            }
        },
    );
    let (listed, profile) = (catalog.to_vec(), effective.clone());
    cx.model(
        ui,
        "Model",
        "",
        "Default",
        &current.model,
        catalog_models(catalog, profiles, &effective),
        move |s, model| {
            if let Some(p) = s.presets.get_mut(tier) {
                p.effort = tsumugi_window_shared::launch::kept_effort(
                    &listed, &profile, agent, &model, &p.effort,
                );
                p.model = model;
            }
        },
    );
    let efforts = effort_choices(catalog, &effective, agent, &current.model);
    if !efforts.is_empty() {
        cx.choice(
            ui,
            "Effort",
            "",
            current.effort.clone(),
            efforts,
            move |s, effort| {
                if let Some(p) = s.presets.get_mut(tier) {
                    p.effort = effort;
                }
            },
        );
    }
    let count = current.fallbacks.len();
    for (index, fallback) in current.fallbacks.iter().enumerate() {
        let id = &fallback.profile;
        let offered = profiles.iter().find(|p| p.id == *id);
        let named = offered.map_or_else(|| id.to_string(), tsumugi_core::profiles::offered_as);
        let says = format!("Fallback {}", index + 1);
        ui.push_id(index, |ui| {
            if let Some(to) = cx.order(ui, &named, &says, index, count) {
                cx.changes.push(Box::new(move |s| {
                    edit_fallbacks(s, tier, |list| reorder(list, index, to));
                }));
            }
            cx.model(
                ui,
                &format!("{says} model"),
                "",
                "Default",
                &fallback.model,
                catalog_models(catalog, profiles, id),
                move |s, model| {
                    edit_fallbacks(s, tier, |list| {
                        if let Some(f) = list.get_mut(index) {
                            f.model = model;
                            f.effort.clear();
                        }
                    });
                },
            );
            let efforts = effort_choices(catalog, id, agent_of(profiles, id), &fallback.model);
            if !efforts.is_empty() {
                cx.choice(
                    ui,
                    &format!("{says} effort"),
                    "",
                    fallback.effort.clone(),
                    efforts,
                    move |s, effort| {
                        edit_fallbacks(s, tier, |list| {
                            if let Some(f) = list.get_mut(index) {
                                f.effort = effort;
                            }
                        });
                    },
                );
            }
        });
    }
    let mut add = profile_choices(profiles);
    add[0].1 = "Choose profile".into();
    add.retain(|(id, _)| !current.fallbacks.iter().any(|f| f.profile.as_str() == id));
    cx.choice(
        ui,
        "Add a fallback",
        "Tried before the usage guard's profiles.",
        String::new(),
        add,
        move |s, value| {
            if let Ok(profile) = value.parse::<ProfileId>() {
                edit_fallbacks(s, tier, |list| {
                    if !list.iter().any(|f| f.profile == profile) {
                        list.push(WorkerTierFallback {
                            profile,
                            model: String::new(),
                            effort: String::new(),
                        });
                    }
                });
            }
        },
    );
}

#[test]
fn adding_presets_after_removal_keeps_names_unique() {
    let mut s = Settings::default();
    add_preset(&mut s);
    add_preset(&mut s);
    reorder(&mut s.presets, 0, None);
    add_preset(&mut s);
    assert_ne!(s.presets[0].name, s.presets[1].name);
    s.language = "ja".into();
    s.delegation.ask_opener = false;
    s.presets[0].description = "Review".into();
    for id in ["claude", "codex"] {
        edit_fallbacks(&mut s, 0, |list| {
            list.push(WorkerTierFallback {
                profile: id.parse().unwrap(),
                model: String::new(),
                effort: String::new(),
            })
        });
    }
    edit_fallbacks(&mut s, 0, |list| reorder(list, 1, Some(0)));
    let saved = Settings::parse(&toml::to_string(&s).unwrap()).unwrap();
    assert_eq!(saved.presets[0].fallbacks[0].profile.as_str(), "codex");
    assert_eq!(saved, s);
}
