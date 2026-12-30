//! Making a bot of a project and changing one: its picture, name,
//! description and launch, what its sessions are given, when it works on its
//! own, a new Home Chat, and deleting it.
mod connectors;
mod mcp;
mod memory;
mod picture;
mod schedules;
mod slack;

use super::{
    parts::{self, Pending, Weight},
    read::Read,
};
use crate::sidebar::Draw;
use eframe::egui::{self, RichText, Ui};
use tsumugi_core::{
    actions::Action,
    host::Link,
    msg::Msg,
    overlay::{BotSheet, confirm::Ask as Confirm},
    profiles, tree,
};
use tsumugi_model::{Agent, EnvironmentId, SessionId, TryAs, bot::Bot};
use tsumugi_protocol::{
    Answer, Ask, BOT_CROSS_PROJECT_READ, BOT_HOME_CHAT, BOT_MCP_SERVERS, BOT_SCHEDULE, BOT_SLACK,
    EVENT_TRIGGERS, OBSIDIAN_VAULT, ObsidianVault, Version,
};
use tsumugi_window_shared::{
    bot_sheet::{Fields, Launch, bot_ask, prefilled, vault_status},
    link::failure,
};

fn at_least(link: &Link, version: Version) -> bool {
    matches!(link, Link::Ready { version: spoken } if *spoken >= version)
}

/// What follows once the host did a change.
#[derive(Default)]
enum After {
    #[default]
    Nothing,
    /// The saved launch changed: a new Home Chat is offered if it has one.
    Saved,
    Memory,
}

/// What a section of an existing bot's sheet is drawn with.
struct Cx<'a> {
    env: &'a EnvironmentId,
    project: &'a str,
    bot: &'a Bot,
    /// The saved profile's, which is what its sessions run.
    agent: Agent,
    running_chat: bool,
    busy: bool,
    editing: &'a mut bool,
    change: Option<(Ask, After)>,
}

impl Cx<'_> {
    fn send(&mut self, ask: Ask) {
        self.send_then(ask, After::Nothing);
    }

    fn send_then(&mut self, ask: Ask, after: After) {
        self.change = Some((ask, after));
    }
}

#[derive(Clone, Copy)]
enum Foot {
    Save,
    Soul,
    Memory,
    NewChat,
    Delete,
    Close,
}

pub struct Form {
    pub opened: BotSheet,
    /// The name takes the keys once, as the sheet opens.
    fresh: bool,
    id: String,
    filled: bool,
    name: String,
    description: String,
    role: Option<String>,
    pick: TryAs,
    change: Pending,
    after: After,
    /// Whether the saved launch is offered a new Home Chat to take effect.
    offer: bool,
    chat: Pending,
    vault: Read<ObsidianVault>,
    picture: picture::Picture,
    connectors: connectors::Connectors,
    servers: mcp::Servers,
    slack: slack::Slack,
    memory: memory::Memory,
    schedules: schedules::Schedules,
}

/// Drops what egui kept of the sheet's secret fields.
pub fn forget(ctx: &egui::Context) {
    slack::forget(ctx);
    connectors::forget(ctx);
}

impl Form {
    pub fn new(opened: BotSheet) -> Self {
        Self {
            id: opened
                .bot
                .clone()
                .unwrap_or_else(|| SessionId::new().to_string()),
            opened,
            fresh: true,
            filled: false,
            name: String::new(),
            description: String::new(),
            role: None,
            pick: TryAs::default(),
            change: Pending::default(),
            after: After::Nothing,
            offer: false,
            chat: Pending::default(),
            vault: Read::default(),
            picture: Default::default(),
            connectors: Default::default(),
            servers: Default::default(),
            slack: Default::default(),
            memory: Default::default(),
            schedules: Default::default(),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>, editing: &mut bool) {
        let state = draw.state;
        let env = self.opened.environment.clone();
        let work = state.view.hosts.work(&env);
        let kept = tree::listed_bot(work, &self.opened.project, &self.id).cloned();
        let made = kept.is_some();
        // The tree may list the bot only after the sheet opened.
        if !self.filled && (self.opened.bot.is_none() || made) {
            self.filled = true;
            if let Some(bot) = &kept {
                self.name = bot.name.clone();
                self.description = bot.description.clone();
                self.role = bot.role.clone();
                self.pick = TryAs {
                    profile: bot.profile.clone(),
                    model: bot.model.clone(),
                    effort: bot.effort.clone(),
                };
            }
        }
        self.receive(state);
        let title = if made {
            format!("Bot · {}", crate::emoji::plain(&self.name))
        } else {
            let projects = tree::listed_projects(work);
            let project = projects.iter().find(|p| p.id == self.opened.project);
            let name = project.map(|p| crate::emoji::plain(&p.name));
            format!("New Bot · {}", name.unwrap_or_default())
        };
        let busy = self.change.busy();
        let ready = !busy && !self.name.trim().is_empty();
        let mut pressed = None;
        let closed = parts::Sheet::new("bot-sheet", &title).show(
            ctx,
            draw,
            |ui, draw| self.body(ui, draw, editing, kept.as_ref()),
            |ui, draw| {
                let theme = draw.theme;
                let mut button = |ui: &mut Ui, weight, label, enabled, what| {
                    if parts::button(ui, theme, weight, label, enabled) {
                        pressed = Some(what);
                    }
                };
                if made {
                    button(ui, Weight::Primary, "Save", ready, Foot::Save);
                    button(ui, Weight::Plain, "Open SOUL.md", !busy, Foot::Soul);
                    button(ui, Weight::Plain, "Open MEMORY.md", !busy, Foot::Memory);
                    button(ui, Weight::Plain, "New Home Chat", !busy, Foot::NewChat);
                    button(ui, Weight::Danger, "Delete bot…", !busy, Foot::Delete);
                } else {
                    button(ui, Weight::Primary, "Make bot", ready, Foot::Save);
                    button(ui, Weight::Plain, "Close", true, Foot::Close);
                }
                parts::closes(ui, draw);
            },
        );
        match pressed {
            Some(Foot::Save) => self.save(state, kept.as_ref()),
            Some(Foot::Soul | Foot::Memory) => {
                if let Some(bot) = &kept {
                    let path = if matches!(pressed, Some(Foot::Soul)) {
                        bot.soul()
                    } else {
                        bot.memory()
                    };
                    draw.out.push(Msg::BotSheetClose);
                    draw.out.push(Msg::OpenFile(env, path));
                }
            }
            Some(Foot::NewChat) => self.new_chat(draw),
            Some(Foot::Delete) => {
                draw.out.push(Msg::BotSheetClose);
                draw.out.push(Msg::Confirm(Box::new(Confirm::DeleteBot {
                    environment: env,
                    id: self.id.clone(),
                    name: self.name.clone(),
                })));
            }
            Some(Foot::Close) => draw.out.push(Msg::BotSheetClose),
            None if closed => draw.out.push(Msg::BotSheetClose),
            None => {}
        }
    }

    fn receive(&mut self, state: &crate::client::State) {
        let env = &self.opened.environment;
        if self.change.done() {
            match std::mem::take(&mut self.after) {
                After::Nothing => self.connectors.reload(),
                After::Memory => self.memory.reload(),
                After::Saved => {
                    let speaks = state
                        .view
                        .hosts
                        .get(env)
                        .is_some_and(|host| at_least(&host.link, BOT_HOME_CHAT));
                    if speaks {
                        let id = self.id.clone();
                        self.chat.send(state, env, Ask::ReadBotChat { id });
                    } else {
                        self.offer = self.has_chat(state);
                    }
                }
            }
        }
        if let Some(answer) = self.chat.receive() {
            self.offer = match answer {
                Answer::BotHomeChat { exists } => exists,
                _ => self.has_chat(state),
            };
        }
    }

    /// Whether a Home Chat of the bot runs, as the tree has it.
    fn has_chat(&self, state: &crate::client::State) -> bool {
        let work = state.view.hosts.work(&self.opened.environment);
        tree::listed_bot(work, &self.opened.project, &self.id)
            .is_some_and(|bot| !tree::nav::home_chats(tree::listed(work), bot).is_empty())
    }

    fn save(&mut self, state: &crate::client::State, kept: Option<&Bot>) {
        let fields = Fields {
            name: self.name.clone(),
            description: self.description.clone(),
            role: self.role.clone(),
            profile: self.pick.profile.clone(),
            model: self.pick.model.clone().unwrap_or_default(),
            effort: self.pick.effort.clone().unwrap_or_default(),
        };
        let before = Launch::of(
            kept.and_then(|b| b.profile.as_deref()),
            kept.and_then(|b| b.model.as_deref()),
            kept.and_then(|b| b.effort.as_deref()),
        );
        let after = Launch::of(
            fields.profile.as_deref(),
            Some(fields.model.as_str()),
            Some(fields.effort.as_str()),
        );
        self.offer = false;
        self.after = if kept.is_some() && before != after {
            After::Saved
        } else {
            After::Nothing
        };
        let ask = bot_ask(
            kept.is_some(),
            self.id.clone(),
            &self.opened.project,
            fields,
        );
        self.change.send(state, &self.opened.environment, ask);
    }

    /// The host is asked for a new Home Chat; the sheet closes at once.
    fn new_chat(&self, draw: &mut Draw<'_>) {
        let environment = self.opened.environment.clone();
        let (id, name) = (self.id.clone(), self.name.clone());
        draw.out.push(Msg::BotSheetClose);
        if !draw.state.connected_in(&environment) {
            let why = "This work host is not connected here.";
            draw.out.push(Msg::Notice(why.into()));
            return;
        }
        let ask = Ask::OpenBotChat {
            id: id.clone(),
            fresh: true,
            force: false,
        };
        let env = environment.clone();
        draw.state.ask_in(&env, ask, move |answer| {
            new_chat(environment, id, name, answer)
        });
    }

    fn body(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, editing: &mut bool, kept: Option<&Bot>) {
        let (state, theme) = (draw.state, draw.theme);
        let env = self.opened.environment.clone();
        let project = self.opened.project.clone();
        let link = state.view.hosts.get(&env).map(|host| &host.link);
        let speaks = |version| link.is_some_and(|link| at_least(link, version));
        let settings = state.view.hosts.settings(&env, &state.view.config.settings);
        let startable = profiles::startable(settings);
        let fallback = settings.profile_of(settings.default_agent());
        let work = state.view.hosts.work(&env);
        let busy = self.change.busy();
        parts::note(
            ui,
            theme,
            "A bot starts every session it leads, its Home Chat and the tasks led as it, from \
             its SOUL.md and its MEMORY.md.",
        );
        let saved = kept.and_then(|b| b.profile.as_deref());
        let agent = startable
            .iter()
            .find(|p| saved == Some(p.id.as_str()))
            .unwrap_or(&fallback)
            .agent();
        let mut cx = kept.map(|bot| Cx {
            env: &env,
            project: &project,
            bot,
            agent,
            running_chat: tree::running_home_chat(work, bot),
            busy,
            editing: &mut *editing,
            change: None,
        });
        if let Some(cx) = &mut cx {
            self.picture.show(ui, draw, cx);
        }
        let mut picture_change = cx.and_then(|cx| cx.change);
        ui.add_enabled_ui(!busy, |ui| {
            let typed = parts::field(ui, theme, editing, "Name", &mut self.name, 1);
            if std::mem::take(&mut self.fresh) {
                typed.request_focus();
            }
            if typed.changed() {
                ui.ctx().request_repaint();
            }
            let label = "Description";
            parts::field(ui, theme, editing, label, &mut self.description, 2);
            parts::note(ui, theme, "Role");
            let before = self.role.clone();
            let roles = tsumugi_model::bot::roles();
            let roles = roles
                .iter()
                .map(|r| (Some(r.id.to_string()), r.name.to_string()));
            let unknown = before
                .clone()
                .filter(|id| tsumugi_model::bot::role(id).is_none())
                .map(|id| (Some(id.clone()), id));
            let options = std::iter::once((None, "None".to_string()))
                .chain(roles)
                .chain(unknown);
            if parts::select(ui, theme, editing, "bot-role", &mut self.role, options)
                && kept.is_none()
            {
                self.description =
                    prefilled(&self.description, before.as_deref(), self.role.as_deref());
            }
            parts::note(ui, theme, "Agent · Model · Effort");
            parts::launch(ui, draw, editing, &env, "bot", &mut self.pick);
        });
        if self.offer {
            parts::note(
                ui,
                theme,
                "Settings saved. To use them, switch to a new Home Chat; the current \
                 conversation stays in the conversation history.",
            );
            ui.horizontal(|ui| {
                if parts::button(ui, theme, Weight::Primary, "Switch now", !busy) {
                    self.new_chat(draw);
                }
                if parts::button(ui, theme, Weight::Plain, "Later", true) {
                    self.offer = false;
                }
            });
        }
        if let Some(bot) = kept {
            let vault = speaks(OBSIDIAN_VAULT);
            if vault {
                self.vault(ui, draw, &env);
            }
            let mut cx = Cx {
                env: &env,
                project: &project,
                bot,
                agent,
                running_chat: tree::running_home_chat(work, bot),
                busy,
                editing: &mut *editing,
                change: picture_change.take(),
            };
            self.connectors.show(ui, draw, &mut cx);
            if speaks(BOT_MCP_SERVERS) {
                self.servers.show(ui, draw, &mut cx);
            }
            if speaks(BOT_SLACK) {
                self.slack.show(ui, draw, &mut cx);
            }
            if speaks(BOT_CROSS_PROJECT_READ) {
                parts::section(ui, theme, "Other projects");
                if let Some(on) = parts::toggle(
                    ui,
                    theme,
                    "Read all projects' progress",
                    "Each project's name, how many sessions run and wait, and the titles of its \
                     open and running tasks. It changes nothing there.",
                    bot.cross_project_read,
                    !busy,
                ) {
                    let id = bot.id.clone();
                    cx.send(Ask::SetBotCrossProjectRead { id, on });
                }
            }
            if speaks(EVENT_TRIGGERS) {
                triggers(ui, draw, &mut cx);
            }
            self.memory.show(ui, draw, &mut cx);
            if speaks(BOT_SCHEDULE) {
                self.schedules.show(ui, draw, &mut cx);
            }
            if let Some((ask, after)) = cx.change {
                self.after = after;
                self.change.send(state, &env, ask);
            }
        }
        self.change.status(ui, theme);
    }

    fn vault(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, env: &EnvironmentId) {
        let (state, theme) = (draw.state, draw.theme);
        self.vault.poll(
            ui.ctx(),
            state,
            env,
            || Ask::ReadObsidianVault,
            |answer| match answer {
                Answer::ObsidianVault { vault } => Some(vault),
                _ => None,
            },
        );
        parts::section(ui, theme, "Default Obsidian Vault");
        match &self.vault.value {
            Some(vault) => {
                if let Some(path) = &vault.path {
                    let path = RichText::new(path.display().to_string()).monospace();
                    ui.label(path);
                }
                parts::note(ui, theme, vault_status(vault.status));
            }
            None => parts::note(ui, theme, "Checking availability…"),
        }
        self.vault.pending.status(ui, theme);
        parts::note(
            ui,
            theme,
            "Change the default in the work machine's Settings → General.",
        );
        ui.horizontal(|ui| {
            if parts::button(ui, theme, Weight::Plain, "Open Settings", true) {
                draw.out.push(Msg::Perform {
                    action: Action::SettingsOpen,
                    key: None,
                    probe: Box::default(),
                });
            }
            if parts::button(ui, theme, Weight::Plain, "Refresh", true) {
                self.vault.reload();
            }
        });
    }
}

/// What each event starts the bot to do: whether at all, how far it goes and
/// how long the trigger rests afterwards.
fn triggers(ui: &mut Ui, draw: &mut Draw<'_>, cx: &mut Cx<'_>) {
    use tsumugi_model::{COOLDOWNS, TriggerMode, cooldown_label};
    let theme = draw.theme;
    let work = draw.state.view.hosts.work(cx.env);
    let projects = tree::listed_projects(work);
    let Some(project) = projects.iter().find(|p| p.id == cx.project) else {
        return;
    };
    let offered = tsumugi_model::offered(project, &cx.bot.id);
    if offered.is_empty() {
        return;
    }
    parts::section(ui, theme, "GitHub events");
    parts::note(
        ui,
        theme,
        "Starts the bot by itself on an event of a pull request checked out here. It reports to \
         Catch Up and never pushes, merges or posts.",
    );
    for trigger in offered {
        let holder = tsumugi_model::held_by_another(project, trigger.source, &trigger.bot);
        let label = trigger.source.label();
        let mut next = trigger.clone();
        ui.push_id(trigger.source.word(), |ui| {
            ui.add_enabled_ui(!cx.busy, |ui| {
                ui.horizontal_wrapped(|ui| {
                    parts::check(ui, &mut next.enabled, label);
                    let modes = TriggerMode::ALL.map(|mode| (mode, mode.label().to_string()));
                    parts::select(ui, theme, cx.editing, "mode", &mut next.mode, modes);
                    let mut rests: Vec<u32> = COOLDOWNS.to_vec();
                    if !rests.contains(&next.cooldown_minutes) {
                        rests.push(next.cooldown_minutes);
                    }
                    let rests = rests.into_iter().map(|m| (m, cooldown_label(m)));
                    let rest = &mut next.cooldown_minutes;
                    parts::select(ui, theme, cx.editing, "rest", rest, rests);
                });
            });
        });
        if let Some(holder) = holder {
            let answers =
                format!("{holder} answers this now. Turning it on here moves it to this bot.");
            parts::note(ui, theme, &answers);
        }
        if next != trigger {
            cx.send(Ask::SetTrigger { trigger: next });
        }
    }
}

fn new_chat(environment: EnvironmentId, id: String, name: String, answer: Answer) -> Vec<Msg> {
    match answer {
        Answer::Done => vec![],
        Answer::BotChatReserved => vec![Msg::Notice(format!(
            "{name}'s Home Chat is in a turn; it switches to a new Home Chat when this turn ends"
        ))],
        Answer::BotChatWaits { what } => vec![Msg::Confirm(Box::new(Confirm::NewBotChat {
            environment,
            id,
            name,
            what,
        }))],
        other => vec![Msg::Notice(format!(
            "Could not open a new Home Chat for {name}: {}. Try New Home Chat again.",
            failure(other).unwrap_or_else(|| "Unexpected host answer".into())
        ))],
    }
}
