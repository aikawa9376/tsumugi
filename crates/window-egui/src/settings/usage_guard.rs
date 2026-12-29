//! The usage guard: what is kept of each account's limits, and what becomes
//! of a start that would run on one with less left.
use super::widgets::Cx;
use crate::forms::parts::section;
use eframe::egui::Ui;
use tsumugi_core::settings::{GuardAction, Settings};
use tsumugi_model::{Agent, profile::ProfileId};
use tsumugi_window_shared::settings_edit::{
    Reserve, action_choices, edit_profiles, edit_reserve, found_by_name, name_of, reorder,
};

pub fn show(ui: &mut Ui, cx: &mut Cx<'_, '_>, now: &Settings) {
    let theme = cx.theme();
    let guard = &now.governor.usage_guard;
    section(ui, theme, "Usage guard");
    cx.toggle(
        ui,
        "Hold starts when usage is low",
        "Hold what the queue starts, and what a session opens, while the account it would run on has less left than below. Sessions you start yourself are never held, nor is an account whose usage cannot be read.",
        guard.enabled,
        |s, on| s.governor.usage_guard.enabled = on,
    );
    if !guard.enabled {
        return;
    }
    cx.number(
        ui,
        "Keep of the Session limit (%)",
        "A start is held while less is left; 0 leaves this limit out.",
        guard.session_min_left_pct,
        |s, n| s.governor.usage_guard.session_min_left_pct = n,
    );
    cx.number(
        ui,
        "Keep of the Week limit (%)",
        "A start is held while less is left; 0 leaves this limit out.",
        guard.week_min_left_pct,
        |s, n| s.governor.usage_guard.week_min_left_pct = n,
    );
    let state = cx.draw.state;
    let agents = state.view.hosts.work(cx.env).map(|w| &w.agents);
    for agent in Agent::ALL {
        let entry = guard.agent_override(agent);
        let limited = agents.and_then(|a| a.of(agent));
        if entry.is_none() && !limited.is_some_and(|facts| facts.usage_limits) {
            continue;
        }
        let session = entry.and_then(|e| e.session_min_left_pct);
        let week = entry.and_then(|e| e.week_min_left_pct);
        let reserves = [
            (
                Reserve::Session,
                "Session",
                session,
                guard.session_min_left_pct,
            ),
            (Reserve::Week, "Week", week, guard.week_min_left_pct),
        ];
        for (limit, name, value, shared) in reserves {
            let label = format!("{} · Keep of the {name} limit (%)", agent.label());
            cx.text(
                ui,
                &label,
                "Leave blank to use the shared value. Enter 0 to ignore this limit.",
                &value.map(|n| n.to_string()).unwrap_or_default(),
                1,
                &shared.to_string(),
                move |s, v| edit_reserve(&mut s.governor.usage_guard, agent, limit, v),
            );
        }
    }
    cx.choice(
        ui,
        "When less is left",
        "Asking holds the start until you choose. Fallback asks when all alternatives are short.",
        guard.action.word().to_string(),
        action_choices(),
        |s, value| {
            if let Some(action) = GuardAction::parse(&value) {
                s.governor.usage_guard.action = action;
            }
        },
    );
    let ids: Vec<ProfileId> = guard.candidates().cloned().collect();
    let profiles = found_by_name(&tsumugi_core::profiles::startable(now));
    for (index, id) in ids.iter().enumerate() {
        let name = name_of(&profiles, id);
        let says = format!(
            "Fallback {} · Uses this profile's model and effort.",
            index + 1
        );
        let to = ui.push_id(index, |ui| cx.order(ui, &name, &says, index, ids.len()));
        if let Some(to) = to.inner {
            cx.changes.push(Box::new(move |s| {
                edit_profiles(s, |ids| reorder(ids, index, to));
            }));
        }
    }
    cx.model(
        ui,
        "Add fallback",
        "Profiles are tried in order on other accounts.",
        "Choose profile",
        "",
        &profiles,
        |s, value| {
            if let Ok(id) = value.parse::<ProfileId>() {
                edit_profiles(s, |ids| {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                });
            }
        },
    );
}
