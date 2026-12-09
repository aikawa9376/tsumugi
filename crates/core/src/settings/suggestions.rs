//! Prompt suggestions: whether the work host reads and makes the prompts the
//! Android app offers, and which agent, if any, it asks for more.

use serde::{Deserialize, Serialize};
use tsumugi_model::profile::ProfileId;

/// The model asked once after a turn ends for a few follow-up prompts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Suggester {
    /// The profile whose agent is run once, by id; the profile new sessions
    /// start from when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<ProfileId>,
    /// The model it runs, one its profile lists; the agent's own default when
    /// empty. Choose a small one: it is run after every turn the phone shows.
    pub model: String,
}

/// What the work host makes of the prompts suggested to the Android app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SuggestionsSettings {
    /// Whether prompts are suggested at all. Off, none is read from a session
    /// and no agent is run for one.
    pub enabled: bool,
    /// The agent run once for more suggestions than the agent's own. Left
    /// out, none is run and only the agent's own suggestion is offered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generator: Option<Suggester>,
}

impl Default for SuggestionsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            generator: None,
        }
    }
}

impl SuggestionsSettings {
    pub(crate) fn normalise(&mut self) {
        if let Some(generator) = &mut self.generator {
            generator.model = generator.model.trim().to_string();
        }
    }
}
