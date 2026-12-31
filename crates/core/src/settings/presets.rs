//! Session presets and output language.

use serde::{Deserialize, Serialize};
use tsumugi_model::profile::ProfileId;

/// A reusable launch configuration without a persistent identity.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AgentPreset {
    /// Unique name used to start a session.
    pub name: String,
    /// Short note shown in pickers.
    pub description: String,
    /// Skill to recommend on launch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    /// Role instructions before the first message.
    pub prompt: String,

    /// The profile it starts from, by id; the profile new sessions start from
    /// when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<ProfileId>,
    /// The model it starts, one its profile lists; the agent's own default when
    /// empty.
    pub model: String,
    /// The reasoning effort it starts at, one that model takes; its profile's
    /// own when empty.
    pub effort: String,
    /// Alternatives tried in order before the usage guard's profiles.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fallbacks: Vec<WorkerTierFallback>,
}

impl AgentPreset {
    pub fn instructions(&self, message: &str) -> String {
        let skill = self
            .skill
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| format!("Use the {s} skill."))
            .unwrap_or_default();
        [self.prompt.as_str(), skill.as_str(), message]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerTierFallback {
    /// The profile started instead, by id. It has to be another account.
    pub profile: ProfileId,
    /// The model it starts with; the profile's own when empty.
    #[serde(default)]
    pub model: String,
    /// The reasoning effort it starts at, one that model takes; the
    /// profile's own when empty.
    #[serde(default)]
    pub effort: String,
}

/// The language a session speaks to the user in: `chosen` when set, else the
/// one the environment's locale names (`LC_ALL`, `LC_MESSAGES`, then `LANG`),
/// else English. A language tag such as `ja`, as the locale writes it.
pub fn language(chosen: &str, environment: impl Fn(&str) -> Option<String>) -> String {
    let chosen = chosen.trim();
    if !chosen.is_empty() {
        return chosen.to_string();
    }
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(environment)
        .map(|locale| locale.trim().to_string())
        .find(|locale| !locale.is_empty())
        .and_then(|locale| {
            let tag = locale.split(['_', '.', '@', '-']).next().unwrap_or("");
            let tag = tag.to_lowercase();
            (!matches!(tag.as_str(), "" | "c" | "posix")).then_some(tag)
        })
        .unwrap_or_else(|| "en".to_string())
}

/// The English name of a language tag, as a prompt names it: the tag itself
/// when it is not one of the common ones.
pub fn language_name(language: &str) -> &str {
    match language {
        "ja" => "Japanese",
        "en" => "English",
        "zh" => "Chinese",
        "ko" => "Korean",
        "de" => "German",
        "fr" => "French",
        "es" => "Spanish",
        "pt" => "Portuguese",
        "it" => "Italian",
        "ru" => "Russian",
        other => other,
    }
}

/// What a session is told of the language: the user is spoken to in `language`,
/// and everything the user does not read stays English.
pub fn language_instructions(language: &str) -> String {
    let name = language_name(language);
    format!(
        "Speak to the user in {name}: every report, question and confirmation. \
         Write everything the user does not read in English whatever the language: prompts to sessions, messages to sessions, \
         commit messages, code, commands and paths."
    )
}

impl super::Settings {
    pub fn session_guidance(&self, mut text: String) -> String {
        if !self.language.is_empty() {
            text.push_str("\n\n");
            text.push_str(&language_instructions(&self.language));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn explicit_session_language_adds_guidance_without_changing_the_default() {
        let mut settings = Settings::default();
        assert_eq!(settings.session_guidance("Start".into()), "Start");
        settings.language = "ja".into();
        assert!(
            settings
                .session_guidance("Start".into())
                .contains("Japanese")
        );
    }
    #[test]
    fn a_name_that_is_no_tier_or_a_key_that_is_no_setting_is_refused() {
        assert!(Settings::parse("[worker_tiers.huge]\nmodel = 'x'\n").is_err());
        assert!(Settings::parse("[worker_tiers.light]\npower = 'high'\n").is_err());
    }

    fn environment(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        }
    }

    #[test]
    fn the_language_the_user_set_wins_over_the_locale() {
        let locale = environment(&[("LANG", "en_US.UTF-8")]);
        assert_eq!(language(" ja ", locale), "ja");
    }

    #[test]
    fn without_one_the_language_is_the_environment_s_locale_in_the_order_the_system_reads_it() {
        assert_eq!(language("", environment(&[("LANG", "ja_JP.UTF-8")])), "ja");
        assert_eq!(
            language(
                "",
                environment(&[("LANG", "en_US.UTF-8"), ("LC_ALL", "de_DE@euro")])
            ),
            "de"
        );
        assert_eq!(
            language("", environment(&[("LC_ALL", ""), ("LANG", "pt-BR")])),
            "pt"
        );
    }

    #[test]
    fn a_locale_that_names_no_language_is_english() {
        for locale in [
            &[][..],
            &[("LANG", "C")],
            &[("LANG", "POSIX")],
            &[("LANG", "")],
        ] {
            assert_eq!(language("", environment(locale)), "en", "{locale:?}");
        }
    }

    #[test]
    fn a_session_speaks_to_the_user_in_their_language_and_writes_the_rest_in_english() {
        let told = language_instructions("ja");
        assert!(told.contains("in Japanese"), "{told}");
        assert!(told.contains("report, question and confirmation"), "{told}");
        assert!(told.contains("prompts to sessions"), "{told}");
        assert!(told.contains("commit messages"), "{told}");
        assert!(
            language_instructions("nl").contains("in nl"),
            "an unknown tag is kept"
        );
    }
}
