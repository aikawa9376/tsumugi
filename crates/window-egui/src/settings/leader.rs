//! Leader mode: the language a leader speaks in, its own session and workers,
//! the tiers workers are started by and how far its discretion goes.
use super::widgets::Cx;
use crate::forms::parts::section;
use eframe::egui::Ui;
use tsumugi_core::settings::{Act, Discretion, Settings, Tier, WorkerTierFallback};
use tsumugi_model::{
    Agent, ProfileModels,
    profile::{AgentProfile, ProfileId},
};
use tsumugi_window_shared::{
    launch::effort_choices,
    settings_edit::{
        catalog_models, edit_fallbacks, edited_tier, edited_tier_model, edited_tier_profile, held,
        profile_choices, reorder, tier_mut,
    },
};

pub fn show(ui: &mut Ui, cx: &mut Cx<'_, '_>, now: &Settings) {
    let theme = cx.theme();
    let state = cx.draw.state;
    let work = state.view.hosts.work(cx.env);
    let catalog = work.map_or(&[][..], |w| w.profile_models.as_slice());
    let profiles = tsumugi_core::profiles::startable(now);
    let default = now.profile_of(now.default_agent()).id.clone();

    section(ui, theme, "Language");
    cx.text(
        ui,
        "Language",
        "What a leader says to you, such as ja or en; empty for the language of the environment's locale. What you do not read stays English.",
        &now.language,
        1,
        "environment's locale",
        |s, v| s.language = v.trim().to_string(),
    );
    section(ui, theme, "Leader");
    let chosen = now.leader.profile.as_ref().map(ToString::to_string);
    cx.choice(
        ui,
        "Leader profile",
        "The profile the leader's own session starts from, by id; empty for the profile new sessions start from.",
        chosen.unwrap_or_default(),
        profile_choices(&profiles),
        |s, value| {
            s.leader.profile = value.parse().ok();
            s.leader.model.clear();
        },
    );
    let effective = now.leader.profile.as_ref().unwrap_or(&default);
    cx.model(
        ui,
        "Leader model",
        "The model the leader's own session starts; empty for its agent's default.",
        "Default",
        &now.leader.model,
        catalog_models(catalog, &profiles, effective),
        |s, model| s.leader.model = model,
    );
    cx.number(
        ui,
        "Workers at once",
        "The most workers a leader keeps at work.",
        now.leader.max_workers,
        |s, n| s.leader.max_workers = n,
    );
    cx.toggle(
        ui,
        "Consult opener first",
        "Supervised workers and task leaders with a requester ask their opener before asking you.",
        now.delegation.ask_opener,
        |s, on| s.delegation.ask_opener = on,
    );
    section(ui, theme, "Worker tiers");
    for tier in Tier::ALL {
        ui.push_id(tier.name(), |ui| {
            tier_rows(ui, cx, now, tier, &profiles, &default, catalog);
        });
    }
    section(ui, theme, "Discretion: what the leader decides itself");
    for act in Act::ALL {
        let how = now.leader.discretion.of(act);
        let says = if how == Discretion::Ask {
            "It asks you first."
        } else {
            "It decides."
        };
        let decides = how == Discretion::Decide;
        cx.toggle(ui, act.label(), says, decides, move |s, on| {
            let how = if on {
                Discretion::Decide
            } else {
                Discretion::Ask
            };
            s.leader.discretion.set(act, how);
        });
    }
}

fn agent_of(profiles: &[AgentProfile], id: &ProfileId) -> Agent {
    let profile = profiles.iter().find(|p| &p.id == id);
    profile.map_or(Agent::Generic, AgentProfile::agent)
}

fn tier_rows(
    ui: &mut Ui,
    cx: &mut Cx<'_, '_>,
    now: &Settings,
    tier: Tier,
    profiles: &[AgentProfile],
    default: &ProfileId,
    catalog: &[ProfileModels],
) {
    let current = held(now, tier).cloned().unwrap_or_default();
    let effective = current.profile.clone().unwrap_or_else(|| default.clone());
    let agent = agent_of(profiles, &effective);
    let name = tier.name();
    let tasks = match tier {
        Tier::Light => "Small tasks.",
        Tier::Standard => "Tasks of ordinary size.",
        Tier::Heavy => "Large or hard tasks.",
    };
    cx.choice(
        ui,
        &format!("{name} profile"),
        tasks,
        current
            .profile
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default(),
        profile_choices(profiles),
        move |s, value| {
            let next = edited_tier_profile(tier_mut(s, tier).as_ref(), value.parse().ok());
            *tier_mut(s, tier) = next;
        },
    );
    let (listed, profile) = (catalog.to_vec(), effective.clone());
    cx.model(
        ui,
        &format!("{name} model"),
        "",
        "Default",
        &current.model,
        catalog_models(catalog, profiles, &effective),
        move |s, model| {
            let slot = tier_mut(s, tier);
            *slot = edited_tier_model(slot.as_ref(), &listed, (&profile, agent), model);
        },
    );
    let efforts = effort_choices(catalog, &effective, agent, &current.model);
    if !efforts.is_empty() {
        cx.choice(
            ui,
            &format!("{name} effort"),
            "",
            current.effort.clone(),
            efforts,
            move |s, effort| {
                let slot = tier_mut(s, tier);
                *slot = edited_tier(slot.as_ref(), |t| t.effort = effort);
            },
        );
    }
    let count = current.fallbacks.len();
    for (index, fallback) in current.fallbacks.iter().enumerate() {
        let id = &fallback.profile;
        let offered = profiles.iter().find(|p| p.id == *id);
        let named = offered.map_or_else(|| id.to_string(), tsumugi_core::profiles::offered_as);
        let says = format!("{name} fallback {}", index + 1);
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
        &format!("Add {name} fallback"),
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
