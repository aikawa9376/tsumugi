//! The bot editor's fields and the work asks that read or change them.

pub mod schedules;
pub mod slack;
use tsumugi_model::{ProfileModels, TriggerMode, TriggerSource, bot};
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
    /// What a bot started on an event may do, the usual first; none where the
    /// work host starts none on an event.
    #[uniffi(default = [])]
    pub trigger_modes: Vec<EditorChoice>,
    /// How long a trigger may rest after a run, the usual first.
    #[uniffi(default = [])]
    pub trigger_rests: Vec<EditorChoice>,
    /// Where a scheduled bot may do the work, the usual first; none where the
    /// work host does not take the bot's edits.
    #[uniffi(default = [])]
    pub schedule_modes: Vec<EditorChoice>,
    /// How often a schedule may run.
    #[uniffi(default = [])]
    pub schedule_triggers: Vec<EditorChoice>,
}

/// An event a bot can be started on, as its editor shows it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BotTrigger {
    pub source: String,
    pub label: String,
    pub enabled: bool,
    /// The one of `BotChoices::trigger_modes` it runs as, by id.
    pub mode: String,
    /// The one of `BotChoices::trigger_rests` it rests for, by id.
    pub rest: String,
    /// The other bot the event starts now, which turning it on here replaces.
    #[uniffi(default = None)]
    pub held_by: Option<String>,
}

/// The events `bot` of `project` can be started on.
pub(crate) fn triggers(project: &tsumugi_model::project::Project, bot: &str) -> Vec<BotTrigger> {
    tsumugi_model::offered(project, bot)
        .into_iter()
        .map(|kept| BotTrigger {
            source: kept.source.word().into(),
            label: kept.source.label().into(),
            enabled: kept.enabled,
            mode: kept.mode.word().into(),
            rest: kept.cooldown_minutes.to_string(),
            held_by: tsumugi_model::held_by_another(project, kept.source, bot).map(str::to_owned),
        })
        .collect()
}

fn trigger_modes() -> Vec<EditorChoice> {
    TriggerMode::ALL
        .into_iter()
        .map(|mode| choice(mode.word().into(), mode.label().into()))
        .collect()
}

fn trigger_rests() -> Vec<EditorChoice> {
    let usual = tsumugi_model::DEFAULT_COOLDOWN_MINUTES;
    std::iter::once(usual)
        .chain(
            tsumugi_model::COOLDOWNS
                .into_iter()
                .filter(|&rest| rest != usual),
        )
        .map(|rest| choice(rest.to_string(), tsumugi_model::cooldown_label(rest)))
        .collect()
}

pub(crate) fn choice(id: String, label: String) -> EditorChoice {
    EditorChoice {
        id,
        label,
        description: String::new(),
        efforts: Vec::new(),
    }
}

impl BotChoices {
    pub(crate) fn of(
        config: &tsumugi_protocol::ConfigWork,
        models: &[ProfileModels],
        editable: bool,
        connector_login: bool,
        effort_editable: bool,
        cross_project_read: bool,
        event_triggers: bool,
    ) -> Self {
        let settings = tsumugi_core::config::Config::of_work(config).settings;
        let default = settings.profile_of(settings.default_agent());
        Self {
            editable,
            connector_login,
            effort_editable,
            cross_project_read,
            trigger_modes: event_triggers.then(trigger_modes).unwrap_or_default(),
            trigger_rests: event_triggers.then(trigger_rests).unwrap_or_default(),
            schedule_modes: editable.then(schedules::modes).unwrap_or_default(),
            schedule_triggers: editable.then(schedules::triggers).unwrap_or_default(),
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

#[derive(Debug, Clone, uniffi::Record)]
pub struct BotDrawing {
    pub profiles: Vec<EditorChoice>,
    pub run: Option<String>,
    pub png: Option<Vec<u8>>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum BotAction {
    DrawPicture {
        profile: String,
        hint: String,
        previous: Option<String>,
    },
    FinishDrawing {
        run: String,
        adopt: bool,
    },
    Picture {
        png: Option<Vec<u8>>,
    },
    Save {
        was: Box<BotFields>,
        fields: BotFields,
    },
    Connector {
        connector: String,
        on: bool,
    },
    TidyNow,
    TidyAndEnd,
    Nightly {
        on: bool,
    },
    SwitchAfterTidy {
        on: bool,
    },
    CrossProjectRead {
        on: bool,
    },
    McpServer {
        server: String,
        on: bool,
    },
    /// Keep what the event `source` starts, each by the id it is offered under.
    Trigger {
        source: String,
        enabled: bool,
        mode: String,
        rest: String,
    },
    /// Keep a new schedule for the bot, paused.
    CreateSchedule {
        draft: schedules::BotScheduleDraft,
    },
    EnableSchedule {
        id: String,
        on: bool,
    },
    RunSchedule {
        id: String,
    },
    DeleteSchedule {
        id: String,
    },
    NewChat {
        force: bool,
    },
}

impl BotAction {
    /// What the bot `target` is asked for, or why it cannot be.
    pub(crate) fn ask(self, target: &BotAddress) -> Result<Ask, String> {
        let id = target.bot.clone();
        Ok(match self {
            Self::DrawPicture {
                profile,
                hint,
                previous,
            } => Ask::DrawBotPicture {
                id,
                profile,
                hint,
                previous,
            },
            Self::FinishDrawing { run, adopt } => Ask::FinishBotDrawing { id, run, adopt },
            Self::Picture { png } => Ask::SetBotPicture {
                id,
                data: png.map(|bytes| {
                    use base64::Engine;
                    base64::engine::general_purpose::STANDARD.encode(bytes)
                }),
            },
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
            Self::TidyNow => Ask::TidyBot {
                id,
                end_chat: false,
            },
            Self::TidyAndEnd => Ask::TidyBot { id, end_chat: true },
            Self::Nightly { on } => Ask::SetBotTidy { id, on },
            Self::SwitchAfterTidy { on } => Ask::SetBotNewChat { id, on },
            Self::CrossProjectRead { on } => Ask::SetBotCrossProjectRead { id, on },
            Self::McpServer { server, on } => Ask::SetBotMcpServer { id, server, on },
            Self::Trigger {
                source,
                enabled,
                mode,
                rest,
            } => {
                let unknown = || "This app does not know that choice".to_owned();
                Ask::SetTrigger {
                    trigger: tsumugi_model::Trigger {
                        project: target.project.clone(),
                        source: TriggerSource::parse(&source).ok_or_else(unknown)?,
                        bot: id,
                        mode: TriggerMode::parse(&mode).ok_or_else(unknown)?,
                        cooldown_minutes: rest.parse().map_err(|_| unknown())?,
                        enabled,
                    },
                }
            }
            Self::CreateSchedule { draft } => Ask::SaveSchedule(draft.schedule(&id)?),
            Self::EnableSchedule { id, on } => Ask::SetScheduleEnabled { id, enabled: on },
            Self::RunSchedule { id } => Ask::RunSchedule { id },
            Self::DeleteSchedule { id } => Ask::DeleteSchedule { id },
            Self::NewChat { force } => Ask::OpenBotChat {
                id,
                fresh: true,
                force,
            },
        })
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

/// A server for selected bots, as the bot editor offers it. Whether the bot
/// has it on is in the bot's own entry.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BotMcpServer {
    pub id: String,
    pub name: String,
    /// Why it would not be given to a session of the bot now; none is none.
    pub holds: Vec<String>,
}

/// The servers for selected bots, with what keeps each from a bot that starts
/// with `profile`, the default's when none.
pub(crate) fn mcp_servers(
    answer: Answer,
    config: &tsumugi_protocol::ConfigWork,
    profile: Option<&str>,
) -> Result<Vec<BotMcpServer>, String> {
    let list = match answer {
        Answer::McpServers(list) => list,
        answer => return Err(read_failed(answer)),
    };
    let settings = tsumugi_core::config::Config::of_work(config).settings;
    let default = settings.profile_of(settings.default_agent());
    let agent = tsumugi_core::profiles::startable(&settings)
        .iter()
        .find(|p| Some(p.id.as_str()) == profile)
        .map_or_else(|| default.agent(), |p| p.agent());
    Ok(list
        .servers
        .into_iter()
        .filter(|view| view.server.scope() == tsumugi_model::mcp::McpScope::Bots)
        .map(|view| BotMcpServer {
            holds: view
                .holds(Some(agent))
                .into_iter()
                .map(|hold| hold.label().into())
                .collect(),
            id: view.server.id,
            name: view.server.name,
        })
        .collect())
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct BotTidyState {
    pub running: bool,
    pub nightly: bool,
    pub new_chat: bool,
    pub last_ended_ms: Option<u64>,
    pub last_summary: Option<String>,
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

/// How the last tidy ended, as the desktop says it; no diff follows here.
fn tidied(last: &tsumugi_protocol::BotTidyLast) -> String {
    let mut text = if last.changed {
        "The last tidy changed the memory.".to_owned()
    } else {
        "The last tidy changed nothing.".to_owned()
    };
    if last.soul_restored {
        text.push_str(" It changed SOUL.md, which was put back.");
    }
    if last.chat_ended {
        text.push_str(" The Home Chat ended.");
    } else if last.chat_switched_ms.is_some() {
        text.push_str(" The Home Chat was switched to a new one after it.");
    } else if last.chat_left {
        text.push_str(
            " The Home Chat was busy, waiting or received input, so it was left as it was.",
        );
    }
    text
}

pub(crate) fn tidy(answer: Answer) -> Result<BotTidyState, String> {
    match answer {
        Answer::BotTidy { tidy } => Ok(BotTidyState {
            running: tidy.running,
            nightly: tidy.nightly,
            new_chat: tidy.new_chat,
            last_ended_ms: tidy.last.as_ref().map(|last| last.ended_ms),
            last_summary: tidy.last.as_ref().map(tidied),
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

pub(crate) fn read_failed(answer: Answer) -> String {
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
        let choices = BotChoices::of(&Default::default(), &models, true, false, true, true, true);
        assert!(choices.cross_project_read);
        assert_eq!(choices.trigger_modes[0].id, "investigate");
        assert_eq!(choices.trigger_rests[0].label, "30 minutes");
        let older = BotChoices::of(&Default::default(), &models, true, false, true, true, false);
        assert!(older.trigger_modes.is_empty() && older.trigger_rests.is_empty());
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

    fn address(bot: &str) -> BotAddress {
        BotAddress {
            project: "p".into(),
            bot: bot.into(),
        }
    }

    #[test]
    fn a_trigger_is_shown_and_asked_for_by_the_ids_it_is_offered_under() {
        let mut home = tsumugi_model::testing::project("p", "Home")
            .bot("a", "Ops", "/a")
            .bot("b", "Desk", "/b")
            .build();
        let kept = tsumugi_model::Trigger {
            enabled: true,
            mode: TriggerMode::DraftFix,
            cooldown_minutes: 60,
            ..tsumugi_model::Trigger::new("p", TriggerSource::GithubCheckFailed, "a")
        };
        home.triggers = vec![kept.clone()];
        let shown = triggers(&home, "a");
        assert!(!shown[0].enabled && shown[1].enabled);
        assert!(trigger_modes().iter().any(|mode| mode.id == shown[1].mode));
        assert!(trigger_rests().iter().any(|rest| rest.id == shown[1].rest));
        assert_eq!(triggers(&home, "b")[1].held_by.as_deref(), Some("Ops"));
        let action = |shown: &BotTrigger, rest: &str| BotAction::Trigger {
            source: shown.source.clone(),
            enabled: shown.enabled,
            mode: shown.mode.clone(),
            rest: rest.into(),
        };
        assert_eq!(
            action(&shown[1], &shown[1].rest).ask(&address("a")),
            Ok(Ask::SetTrigger { trigger: kept })
        );
        assert!(action(&shown[1], "soon").ask(&address("a")).is_err());
    }

    #[test]
    fn bot_drawing_actions_and_reads_require_99() {
        use tsumugi_protocol::Version;
        for ask in [
            BotAction::DrawPicture {
                profile: "c".into(),
                hint: "blue".into(),
                previous: None,
            }
            .ask(&address("a"))
            .unwrap(),
            BotAction::FinishDrawing {
                run: "r".into(),
                adopt: true,
            }
            .ask(&address("a"))
            .unwrap(),
            Ask::ReadBotDrawing { id: "a".into() },
        ] {
            assert!(crate::link::check_direct(Version(98), &ask).is_err());
            assert!(crate::link::check_direct(Version(99), &ask).is_ok());
        }
    }

    #[test]
    fn bot_picture_reads_and_changes_require_version_97_and_reset_sends_no_image() {
        use tsumugi_protocol::{BOT_PICTURES, Version};
        for png in [None, Some(vec![1, 2, 3])] {
            let ask = BotAction::Picture { png: png.clone() }
                .ask(&address("a"))
                .unwrap();
            let Ask::SetBotPicture { id, data } = &ask else {
                panic!()
            };
            assert_eq!(id, "a");
            assert_eq!(data.as_deref(), png.map(|_| "AQID"));
            for request in [&ask, &Ask::ReadBotPicture { hash: "abc".into() }] {
                assert!(crate::link::check_direct(Version(96), request).is_err());
                assert!(crate::link::check_direct(BOT_PICTURES, request).is_ok());
            }
        }
    }

    #[test]
    fn tidy_now_leaves_the_chat_to_the_bots_switch_setting() {
        assert_eq!(
            BotAction::TidyNow.ask(&address("b")),
            Ok(Ask::TidyBot {
                id: "b".into(),
                end_chat: false
            })
        );
    }

    #[test]
    fn the_last_completed_tidy_reports_its_time_memory_and_chat_outcome() {
        let read = |last| {
            tidy(Answer::BotTidy {
                tidy: tsumugi_protocol::BotTidy {
                    nightly: false,
                    new_chat: true,
                    running: true,
                    last,
                    diff: String::new(),
                },
            })
            .unwrap()
        };
        let first = read(None);
        assert_eq!((first.last_ended_ms, first.last_summary), (None, None));
        let mut last = tsumugi_protocol::BotTidyLast {
            started_ms: 1,
            ended_ms: 2,
            changed: false,
            soul_restored: false,
            chat_switched_ms: None,
            chat_ended: false,
            chat_left: false,
        };
        let state = read(Some(last.clone()));
        assert!(state.running);
        assert_eq!(state.last_ended_ms, Some(2));
        assert_eq!(
            state.last_summary.as_deref(),
            Some("The last tidy changed nothing.")
        );
        last.changed = true;
        last.soul_restored = true;
        last.chat_left = true;
        assert_eq!(
            read(Some(last.clone())).last_summary.unwrap(),
            "The last tidy changed the memory. It changed SOUL.md, which was put back. The Home Chat was busy, waiting or received input, so it was left as it was."
        );
        last.chat_left = false;
        last.chat_switched_ms = Some(3);
        assert!(
            read(Some(last.clone()))
                .last_summary
                .unwrap()
                .ends_with("The Home Chat was switched to a new one after it.")
        );
        last.chat_switched_ms = None;
        last.chat_ended = true;
        assert!(
            read(Some(last))
                .last_summary
                .unwrap()
                .ends_with("The Home Chat ended.")
        );
    }

    #[test]
    fn tidy_and_end_explicitly_ends_the_target_bots_chat() {
        assert_eq!(
            BotAction::TidyAndEnd.ask(&address("b")),
            Ok(Ask::TidyBot {
                id: "b".into(),
                end_chat: true
            })
        );
    }

    #[test]
    fn letting_a_bot_read_every_project_is_asked_on_its_own() {
        for on in [true, false] {
            assert_eq!(
                BotAction::CrossProjectRead { on }.ask(&address("b")),
                Ok(Ask::SetBotCrossProjectRead { id: "b".into(), on })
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
        .ask(&address("bot-1"))
        .unwrap();
        let Ask::EditBot { effort, was, .. } = ask else {
            panic!("expected EditBot");
        };
        assert_eq!(effort, None, "an effort cleared on the phone names none");
        assert_eq!(was.unwrap().effort.as_deref(), Some("high"));
    }
}

#[cfg(test)]
mod mcp_tests {
    use super::*;
    use tsumugi_model::mcp::{McpOrigin, McpScope, McpServer, McpTransport};
    use tsumugi_protocol::{McpServerList, McpServerView};

    #[test]
    fn the_editor_offers_the_servers_for_selected_bots_with_what_holds_each() {
        let view = |id: &str, scope, enabled| McpServerView {
            server: McpServer {
                id: id.into(),
                name: id.into(),
                enabled,
                agents: vec![],
                scope,
                transport: McpTransport::Remote {
                    url: "https://example.com".into(),
                    headers: vec![],
                },
                origin: McpOrigin::Custom,
                reviewed: Some("f".into()),
            },
            fingerprint: "f".into(),
            secrets_set: vec![],
        };
        let answer = Answer::McpServers(Box::new(McpServerList {
            revision: "r".into(),
            servers: vec![
                view("all", None, true),
                view("on", Some(McpScope::Bots), true),
                view("off", Some(McpScope::Bots), false),
            ],
            reserved: vec![],
            agents: vec![],
        }));
        let config = tsumugi_protocol::testing::snapshot().build().config;
        let offered = mcp_servers(answer, &config, None).unwrap();
        assert_eq!(
            offered
                .iter()
                .map(|s| (s.id.as_str(), s.holds.join(", ")))
                .collect::<Vec<_>>(),
            [("on", String::new()), ("off", "disabled".to_owned())]
        );
        assert!(mcp_servers(Answer::Done, &config, None).is_err());
    }

    #[test]
    fn switching_a_server_asks_for_the_bot() {
        let target = BotAddress {
            project: "p".into(),
            bot: "b".into(),
        };
        let asked = BotAction::McpServer {
            server: "s".into(),
            on: true,
        }
        .ask(&target)
        .unwrap();
        assert_eq!(
            asked,
            Ask::SetBotMcpServer {
                id: "b".into(),
                server: "s".into(),
                on: true,
            }
        );
    }
}
