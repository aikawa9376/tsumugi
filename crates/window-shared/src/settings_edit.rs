//! What the settings pages make of an edit, apart from drawing it.
use crate::launch::models_of;
use tsumugi_core::settings::{GuardAction, Refiner, Settings, Suggester, UsageGuardSettings};
use tsumugi_model::profile::{AgentProfile, ProfileId};
use tsumugi_model::{Agent, ProfileModels, ProviderModel};

pub fn profile_choices(profiles: &[AgentProfile]) -> Vec<(String, String)> {
    std::iter::once((String::new(), "Default".into()))
        .chain(profiles.iter().map(|profile| {
            (
                profile.id.to_string(),
                tsumugi_core::profiles::offered_as(profile),
            )
        }))
        .collect()
}

pub fn catalog_models<'a>(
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

/// What switching the model on starts from: the cheapest Claude model of the
/// first Claude profile, else the agent's own default for the profile new
/// sessions start from, which the user then chooses.
pub fn cheap(profiles: &[AgentProfile]) -> Suggester {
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
pub fn quick(profiles: &[AgentProfile]) -> Refiner {
    let Suggester { profile, model } = cheap(profiles);
    Refiner { profile, model }
}

pub fn action_choices() -> Vec<(String, String)> {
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
pub fn found_by_name(profiles: &[AgentProfile]) -> Vec<ProviderModel> {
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
pub fn name_of(offered: &[ProviderModel], id: &ProfileId) -> String {
    offered
        .iter()
        .find(|p| p.id == id.as_str())
        .map_or_else(|| id.to_string(), |p| p.name.clone())
}

pub fn reorder<T>(items: &mut Vec<T>, index: usize, to: Option<usize>) {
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

pub fn edit_profiles(s: &mut Settings, edit: impl FnOnce(&mut Vec<ProfileId>)) {
    let guard = &mut s.governor.usage_guard;
    let mut ids = guard.candidates().cloned().collect();
    edit(&mut ids);
    guard.set_candidates(ids);
}

#[derive(Clone, Copy)]
pub enum Reserve {
    Session,
    Week,
}

pub fn edit_reserve(guard: &mut UsageGuardSettings, agent: Agent, limit: Reserve, value: &str) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_pick::rows;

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

    #[test]
    fn switching_the_model_on_starts_from_haiku_of_a_claude_profile_when_there_is_one() {
        let claude = AgentProfile::builtin(Agent::Claude);
        let codex = AgentProfile::builtin(Agent::Codex);
        let chosen = cheap(&[codex.clone(), claude.clone()]);
        assert_eq!(chosen.profile, Some(claude.id));
        assert_eq!(chosen.model, "haiku");
        assert_eq!(cheap(&[codex]), Suggester::default());
    }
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
