use dioxus::prelude::*;
use tsumugi_model::profile::ProfileId;
use tsumugi_model::{Agent, ProfileModels, agent_efforts, efforts_for};

use super::{Choice, Select};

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
) -> Vec<Choice> {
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

/// The reasoning effort of a session, one of `choices`, telling `onchange`
/// the effort, or empty for Default. Nothing is drawn when the model takes
/// none and none is held; an effort held that the choices lack is still shown.
#[component]
pub fn EffortSelect(
    #[props(default)] label: Option<String>,
    #[props(default)] class: Option<String>,
    #[props(default)] id: Option<String>,
    #[props(default)] disabled: bool,
    value: String,
    choices: Vec<Choice>,
    onchange: EventHandler<String>,
) -> Element {
    if choices.is_empty() && value.is_empty() {
        return rsx! {};
    }
    rsx! {
        Select { label, class, id, disabled, value, choices, onchange }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::ProviderModel;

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

    fn names(choices: &[Choice]) -> Vec<&str> {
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
