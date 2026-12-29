use dioxus::prelude::*;

use super::{Choice, Select};

/// The reasoning effort of a session, one of `choices`, telling `onchange`
/// the effort, or empty for Default. Nothing is drawn when the model takes
/// none, even if a previous choice is still saved.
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
    if choices.is_empty() {
        return rsx! {};
    }
    rsx! {
        Select { label, class, id, disabled, value, choices, onchange }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{effort_choices, kept_effort};
    use super::*;
    use tsumugi_model::ProviderModel;
    use tsumugi_model::profile::ProfileId;
    use tsumugi_model::{Agent, ProfileModels};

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
    fn a_saved_effort_does_not_show_a_picker_when_the_model_takes_none() {
        use dioxus::core::Mutation;

        let mut dom = VirtualDom::new(|| {
            rsx! {
                EffortSelect { value: "xhigh", choices: vec![], onchange: |_| {} }
            }
        });
        let edits = dom.rebuild_to_vec();
        assert!(
            !edits
                .edits
                .iter()
                .any(|edit| matches!(edit, Mutation::NewEventListener { .. }))
        );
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
