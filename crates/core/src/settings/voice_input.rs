//! Voice input: the model that corrects what the Android app heard.

use serde::{Deserialize, Serialize};
use tsumugi_model::profile::ProfileId;

/// The model asked once to correct what was dictated.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Refiner {
    /// The profile whose agent is run once, by id; the profile new sessions
    /// start from when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<ProfileId>,
    /// The model it runs, one its profile lists; the agent's own default when
    /// empty. Choose a small, quick one: you wait for it after dictating.
    pub model: String,
}

/// How the work host corrects what was dictated on the phone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct VoiceInputSettings {
    /// The agent run once to correct dictated text. Left out, the one chosen
    /// for suggestions is run, else the profile new sessions start from, with
    /// `haiku` when that is a Claude profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refiner: Option<Refiner>,
}

impl VoiceInputSettings {
    pub(crate) fn normalise(&mut self) {
        if let Some(refiner) = &mut self.refiner {
            refiner.model = refiner.model.trim().to_string();
        }
    }
}
