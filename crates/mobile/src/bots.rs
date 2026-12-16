//! The bot editor's fields and the work asks that read or change them.

use tsumugi_model::{ProfileModels, bot};
use tsumugi_protocol::{Answer, Ask};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BotAddress {
    pub project: String,
    pub bot: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BotFields {
    pub name: String,
    pub description: String,
    pub role: Option<String>,
    pub profile: Option<String>,
    pub model: Option<String>,
}

impl From<&bot::Bot> for BotFields {
    fn from(bot: &bot::Bot) -> Self {
        Self {
            name: bot.name.clone(),
            description: bot.description.clone(),
            role: bot.role.clone(),
            profile: bot.profile.clone(),
            model: bot.model.clone(),
        }
    }
}

impl From<BotFields> for tsumugi_protocol::BotBasics {
    fn from(fields: BotFields) -> Self {
        Self {
            name: fields.name,
            description: fields.description,
            role: fields.role,
            profile: fields.profile,
            model: fields.model,
            effort: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EditorChoice {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EditorProfile {
    pub id: String,
    pub label: String,
    pub models: Vec<EditorChoice>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BotChoices {
    pub editable: bool,
    /// Whether the work host takes a sign-in to a connector from the phone.
    pub connector_login: bool,
    pub default_profile: String,
    pub profiles: Vec<EditorProfile>,
    pub roles: Vec<EditorChoice>,
}

impl BotChoices {
    pub(crate) fn of(
        config: &tsumugi_protocol::ConfigWork,
        models: &[ProfileModels],
        editable: bool,
        connector_login: bool,
    ) -> Self {
        let settings = tsumugi_core::config::Config::of_work(config).settings;
        let default = settings.profile_of(settings.default_agent());
        Self {
            editable,
            connector_login,
            default_profile: default.id.to_string(),
            profiles: tsumugi_core::profiles::startable(&settings)
                .iter()
                .map(|profile| EditorProfile {
                    id: profile.id.to_string(),
                    label: tsumugi_core::profiles::offered_as(profile),
                    models: models
                        .iter()
                        .find(|row| row.profile == profile.id && row.agent == profile.agent())
                        .and_then(|row| row.models.as_deref())
                        .unwrap_or_default()
                        .iter()
                        .map(|model| EditorChoice {
                            id: model.id.clone(),
                            label: model.name.clone(),
                        })
                        .collect(),
                })
                .collect(),
            roles: bot::roles()
                .iter()
                .map(|role| EditorChoice {
                    id: role.id.into(),
                    label: role.name.into(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum BotAction {
    Save {
        was: Box<BotFields>,
        fields: BotFields,
    },
    Connector {
        connector: String,
        on: bool,
    },
    Nightly {
        on: bool,
    },
    SwitchAfterTidy {
        on: bool,
    },
    NewChat {
        force: bool,
    },
}

impl BotAction {
    pub(crate) fn ask(self, id: String) -> Ask {
        match self {
            Self::Save { was, fields } => Ask::EditBot {
                id,
                name: fields.name,
                description: fields.description,
                role: fields.role,
                profile: fields.profile,
                model: fields.model,
                // The phone's editor does not carry an effort, and a save
                // that names none leaves the bot's own.
                effort: None,
                was: Some((*was).into()),
            },
            Self::Connector { connector, on } => Ask::SetBotConnector { id, connector, on },
            Self::Nightly { on } => Ask::SetBotTidy { id, on },
            Self::SwitchAfterTidy { on } => Ask::SetBotNewChat { id, on },
            Self::NewChat { force } => Ask::OpenBotChat {
                id,
                fresh: true,
                force,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum BotEditOutcome {
    Done,
    Reserved,
    Waits { what: String },
    Failed { why: String },
    Unknown { why: String },
}

impl From<crate::reply::Outcome> for BotEditOutcome {
    fn from(outcome: crate::reply::Outcome) -> Self {
        use crate::reply::Outcome;
        match outcome {
            Outcome::Sent => Self::Done,
            Outcome::NotSent { why } | Outcome::Refused { why } => Self::Failed { why },
            Outcome::Unknown { why } => Self::Unknown { why },
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct BotConnectorState {
    pub id: String,
    pub label: String,
    pub enabled: bool,
    /// Whether the OAuth client's id and secret are kept.
    pub client: bool,
    pub signed_in: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct BotTidyState {
    pub nightly: bool,
    pub new_chat: bool,
}

pub(crate) fn connectors(answer: Answer) -> Result<Vec<BotConnectorState>, String> {
    match answer {
        Answer::BotConnectors { connectors } => Ok(connectors
            .into_iter()
            .map(|row| BotConnectorState {
                id: row.id,
                label: row.label,
                enabled: row.enabled,
                client: row.client,
                signed_in: row.signed_in,
            })
            .collect()),
        answer => Err(read_failed(answer)),
    }
}

pub(crate) fn tidy(answer: Answer) -> Result<BotTidyState, String> {
    match answer {
        Answer::BotTidy { tidy } => Ok(BotTidyState {
            nightly: tidy.nightly,
            new_chat: tidy.new_chat,
        }),
        answer => Err(read_failed(answer)),
    }
}

pub(crate) fn chat(answer: Answer) -> Result<bool, String> {
    match answer {
        Answer::BotHomeChat { exists } => Ok(exists),
        answer => Err(read_failed(answer)),
    }
}

fn read_failed(answer: Answer) -> String {
    match answer {
        Answer::Failed { text } | Answer::Unconfirmed { text } => text,
        _ => "The work machine did not return the bot's settings".into(),
    }
}
