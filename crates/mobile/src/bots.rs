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
    /// The reasoning effort the bot starts at; none is its profile's own.
    pub effort: Option<String>,
}

impl From<&bot::Bot> for BotFields {
    fn from(bot: &bot::Bot) -> Self {
        Self {
            name: bot.name.clone(),
            description: bot.description.clone(),
            role: bot.role.clone(),
            profile: bot.profile.clone(),
            model: bot.model.clone(),
            effort: bot.effort.clone(),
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
            effort: fields.effort,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EditorChoice {
    pub id: String,
    pub label: String,
    /// What the provider says of a model; empty for a role and for a model it
    /// does not describe.
    pub description: String,
    /// The efforts a model takes, as its provider lists them; empty for a
    /// role and for a model that takes none.
    pub efforts: Vec<String>,
}

impl EditorChoice {
    pub(crate) fn of_model(model: &tsumugi_model::ProviderModel) -> Self {
        Self {
            id: model.id.clone(),
            label: model.name.clone(),
            description: model.description.clone(),
            efforts: model.efforts.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EditorProfile {
    pub id: String,
    pub label: String,
    pub models: Vec<EditorChoice>,
    /// The efforts the profile's agent takes for a model the provider did not
    /// list or while it has not answered.
    pub agent_efforts: Vec<String>,
    /// Model ID endings that disable the separate effort picker.
    #[uniffi(default = [])]
    pub effort_suffixes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BotChoices {
    pub editable: bool,
    /// Whether the work host takes a sign-in to a connector from the phone.
    pub connector_login: bool,
    /// Whether the work host takes a model's effort from the phone; when it
    /// does not, the editors offer none.
    pub effort_editable: bool,
    pub default_profile: String,
    pub profiles: Vec<EditorProfile>,
    pub roles: Vec<EditorChoice>,
    /// Whether the work host lets a bot read how every project stands.
    #[uniffi(default = false)]
    pub cross_project_read: bool,
}

impl BotChoices {
    pub(crate) fn of(
        config: &tsumugi_protocol::ConfigWork,
        models: &[ProfileModels],
        editable: bool,
        connector_login: bool,
        effort_editable: bool,
        cross_project_read: bool,
    ) -> Self {
        let settings = tsumugi_core::config::Config::of_work(config).settings;
        let default = settings.profile_of(settings.default_agent());
        Self {
            editable,
            connector_login,
            effort_editable,
            cross_project_read,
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
                        .map(EditorChoice::of_model)
                        .collect(),
                    effort_suffixes: tsumugi_model::effort_suffixes(profile.agent()).to_vec(),
                    agent_efforts: tsumugi_model::agent_efforts(profile.agent())
                        .iter()
                        .map(|effort| effort.to_string())
                        .collect(),
                })
                .collect(),
            roles: bot::roles()
                .iter()
                .map(|role| EditorChoice {
                    id: role.id.into(),
                    label: role.name.into(),
                    description: String::new(),
                    efforts: Vec::new(),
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
    CrossProjectRead {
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
                effort: fields.effort,
                was: Some((*was).into()),
            },
            Self::Connector { connector, on } => Ask::SetBotConnector { id, connector, on },
            Self::Nightly { on } => Ask::SetBotTidy { id, on },
            Self::SwitchAfterTidy { on } => Ask::SetBotNewChat { id, on },
            Self::CrossProjectRead { on } => Ask::SetBotCrossProjectRead { id, on },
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

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::{Agent, ProviderModel};

    #[test]
    fn the_editor_choices_carry_what_a_model_takes_and_what_its_agent_takes() {
        let settings = tsumugi_core::config::Config::of_work(&Default::default()).settings;
        let claude = settings.profile_of(Agent::Claude).id.clone();
        let models = vec![ProfileModels {
            profile: claude.clone(),
            agent: Agent::Claude,
            home: None,
            default: true,
            models: Some(vec![ProviderModel {
                id: "opus".into(),
                name: "Opus".into(),
                description: "Strongest".into(),
                efforts: vec!["low".into(), "high".into()],
                ..Default::default()
            }]),
        }];
        let choices = BotChoices::of(&Default::default(), &models, true, false, true, true);
        assert!(choices.cross_project_read);
        assert!(choices.effort_editable);
        let profile = choices
            .profiles
            .iter()
            .find(|p| p.id == claude.as_str())
            .unwrap();
        assert_eq!(profile.models[0].description, "Strongest");
        assert_eq!(profile.models[0].efforts, ["low", "high"]);
        assert_eq!(
            profile.agent_efforts,
            tsumugi_model::agent_efforts(Agent::Claude)
        );
        assert!(choices.roles.iter().all(|role| role.efforts.is_empty()));
    }

    #[test]
    fn letting_a_bot_read_every_project_is_asked_on_its_own() {
        for on in [true, false] {
            assert_eq!(
                BotAction::CrossProjectRead { on }.ask("b".into()),
                Ask::SetBotCrossProjectRead { id: "b".into(), on }
            );
        }
    }

    #[test]
    fn saving_a_bot_sends_its_effort_in_the_fields_and_in_the_baseline() {
        let fields = |effort: Option<&str>| BotFields {
            name: "Ops".into(),
            description: String::new(),
            role: None,
            profile: None,
            model: Some("opus".into()),
            effort: effort.map(str::to_string),
        };
        let ask = BotAction::Save {
            was: Box::new(fields(Some("high"))),
            fields: fields(None),
        }
        .ask("bot-1".into());
        let Ask::EditBot { effort, was, .. } = ask else {
            panic!("expected EditBot");
        };
        assert_eq!(effort, None, "an effort cleared on the phone names none");
        assert_eq!(was.unwrap().effort.as_deref(), Some("high"));
    }
}
