//! What a new session can be given: the models and efforts of a profile.
use tsumugi_model::profile::ProfileId;
use tsumugi_model::{Agent, ProfileModels, ProviderModel, TryAs, agent_efforts, efforts_for};

/// The models the provider of `profile` lists, when `agent` is the agent the
/// profile is now; none until it has answered.
pub fn models_of<'a>(
    catalog: &'a [ProfileModels],
    profile: &ProfileId,
    agent: Option<Agent>,
) -> &'a [ProviderModel] {
    catalog
        .iter()
        .find(|entry| &entry.profile == profile && agent.is_none_or(|agent| entry.agent == agent))
        .and_then(|entry| entry.models.as_deref())
        .unwrap_or_default()
}

/// The efforts a session of `profile`, which starts `agent`, takes for
/// `model`: what its provider lists for it, and where the provider has not
/// answered for the profile, what the agent accepts.
fn efforts_of(
    catalog: &[ProfileModels],
    profile: &ProfileId,
    agent: Agent,
    model: &str,
) -> Vec<String> {
    if catalog.iter().any(|entry| &entry.profile == profile) {
        efforts_for(catalog, profile, model)
    } else if tsumugi_model::model_fixes_effort(agent, model) {
        Vec::new()
    } else {
        agent_efforts(agent).iter().map(|e| e.to_string()).collect()
    }
}

/// The efforts a session of `profile` can be given for `model` as a list's
/// choices, Default first; none when the model takes no effort, so there is
/// nothing to choose.
pub fn effort_choices(
    catalog: &[ProfileModels],
    profile: &ProfileId,
    agent: Agent,
    model: &str,
) -> Vec<(String, String)> {
    let efforts = efforts_of(catalog, profile, agent, model);
    if efforts.is_empty() {
        return Vec::new();
    }
    std::iter::once((String::new(), "Default".to_owned()))
        .chain(efforts.into_iter().map(|effort| (effort.clone(), effort)))
        .collect()
}

/// The effort to go on with after the profile or model changed to `model`
/// of `profile`: the one chosen when it still fits, else none.
pub fn kept_effort(
    catalog: &[ProfileModels],
    profile: &ProfileId,
    agent: Agent,
    model: &str,
    effort: &str,
) -> String {
    let effort = effort.trim();
    if efforts_of(catalog, profile, agent, model)
        .iter()
        .any(|e| e == effort)
    {
        effort.to_owned()
    } else {
        String::new()
    }
}

/// `pick` as it is started: a model chosen while the profile was left at its
/// default stays with `default`, the profile that offered it.
pub fn with_profile(mut pick: TryAs, default: &ProfileId) -> TryAs {
    if pick.profile.is_none() && pick.model.is_some() {
        pick.profile = Some(default.to_string());
    }
    pick
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_keeps_the_default_profile_that_offered_it() {
        let default: ProfileId = "claude".parse().unwrap();
        let pick = TryAs {
            model: Some("opus".into()),
            ..TryAs::default()
        };
        assert_eq!(
            with_profile(pick, &default).profile.as_deref(),
            Some("claude")
        );
        assert_eq!(with_profile(TryAs::default(), &default), TryAs::default());
    }
}

#[cfg(test)]
mod effort_tests {
    use super::*;
    fn claude(models: Option<Vec<ProviderModel>>) -> Vec<ProfileModels> {
        vec![ProfileModels {
            profile: "claude".parse().unwrap(),
            agent: Agent::Claude,
            home: None,
            default: true,
            models,
        }]
    }

    fn listed(id: &str, efforts: &[&str]) -> ProviderModel {
        ProviderModel {
            id: id.into(),
            name: id.into(),
            efforts: efforts.iter().map(|e| e.to_string()).collect(),
            ..Default::default()
        }
    }

    fn names(choices: &[(String, String)]) -> Vec<&str> {
        choices.iter().map(|(value, _)| value.as_str()).collect()
    }

    #[test]
    fn an_effort_is_offered_only_from_what_the_profiles_model_takes() {
        let profile: ProfileId = "claude".parse().unwrap();
        let catalog = claude(Some(vec![
            listed("opus", &["low", "high"]),
            listed("haiku", &[]),
        ]));
        assert_eq!(
            names(&effort_choices(&catalog, &profile, Agent::Claude, "opus")),
            ["", "low", "high"]
        );
        assert!(effort_choices(&catalog, &profile, Agent::Claude, "haiku").is_empty());
        // A model the provider has not described takes what its agent does.
        assert_eq!(
            names(&effort_choices(
                &claude(None),
                &profile,
                Agent::Claude,
                "anything"
            ))
            .first(),
            Some(&"")
        );
        let cursor = vec![ProfileModels {
            profile: "cursor".parse().unwrap(),
            agent: Agent::Cursor,
            home: None,
            default: false,
            models: None,
        }];
        assert!(effort_choices(&cursor, &"cursor".parse().unwrap(), Agent::Cursor, "").is_empty());
    }

    #[test]
    fn a_typed_antigravity_model_can_fix_the_effort_before_the_catalog_arrives() {
        let profile = "agy".parse().unwrap();
        assert!(effort_choices(&[], &profile, Agent::Antigravity, "neon-high").is_empty());
        assert_eq!(
            kept_effort(&[], &profile, Agent::Antigravity, "neon-high", "xhigh"),
            ""
        );
    }

    #[test]
    fn changing_the_model_clears_an_effort_it_does_not_take() {
        let profile: ProfileId = "claude".parse().unwrap();
        let catalog = claude(Some(vec![
            listed("opus", &["low", "high"]),
            listed("sonnet", &["low"]),
        ]));
        assert_eq!(
            kept_effort(&catalog, &profile, Agent::Claude, "opus", "high"),
            "high"
        );
        assert_eq!(
            kept_effort(&catalog, &profile, Agent::Claude, "sonnet", "high"),
            ""
        );
        assert_eq!(
            kept_effort(&catalog, &profile, Agent::Claude, "sonnet", ""),
            ""
        );
        // With no list from the provider, the agent's own efforts decide.
        assert_eq!(
            kept_effort(&[], &profile, Agent::Claude, "any", "max"),
            "max"
        );
        assert_eq!(kept_effort(&[], &profile, Agent::Cursor, "any", "max"), "");
    }
}
