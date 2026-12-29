//! The Agents pages: one for each profile sessions start from, with the
//! login it keeps, and one to make a profile.
use super::{agent_options, widgets::Cx};
use crate::forms::parts::{self, Pending, Weight, button, failed, note, section};
use eframe::egui::{self, RichText, Ui};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
};
use tsumugi_core::{
    agent_pages::{self, AgentPage},
    profiles::{self, Login, LoginFolder},
    settings::Settings,
};
use tsumugi_model::{
    Agent,
    config::{format_command, format_env, parse_command, parse_env},
    paths::{home, tilde},
    profile::{AgentProfile, LoginStanding, ProfileId},
};
use tsumugi_protocol::{Answer, Ask, Request};
use tsumugi_window_shared::{environments::work_data_dir, logins};

/// A login is asked by the profile and the folder it keeps its login in, so
/// that one whose login changes is asked anew.
type Key = (ProfileId, Option<PathBuf>);

#[derive(Clone, PartialEq)]
enum Probed {
    Asking,
    /// Its login terminal is open; it is asked again once that ends.
    LoggingIn(u128),
    Is(LoginStanding),
    Failed(String),
}

impl Probed {
    fn waiting(&self) -> Option<u128> {
        match self {
            Probed::LoggingIn(terminal) => Some(*terminal),
            _ => None,
        }
    }
}

enum Answered {
    Standing(Key, Option<u128>, Answer),
    Terminal(Key, Answer),
}

/// The profile being deleted, and whether its folder is to go too.
struct Deleting {
    id: ProfileId,
    with_folder: bool,
    pending: Pending,
}

pub struct Agents {
    pub chosen: Option<AgentPage>,
    probes: HashMap<Key, Probed>,
    answers: (mpsc::Sender<Answered>, mpsc::Receiver<Answered>),
    /// The folder of its own each profile had before it was given its
    /// terminal's login, to take again when its own is chosen back.
    left: HashMap<ProfileId, PathBuf>,
    deleting: Option<Deleting>,
    /// Why the last change to the profiles was refused.
    refused: Option<String>,
    /// What a change of agent reset.
    reset: Option<(ProfileId, String)>,
    /// What became of a profile deleted, told on the page shown after.
    told: Option<(AgentPage, String)>,
    name: String,
    agent: Option<Agent>,
    /// Where the work keeps its data, read once.
    data: Option<Result<PathBuf, String>>,
}

impl Default for Agents {
    fn default() -> Self {
        Self {
            chosen: None,
            probes: HashMap::new(),
            answers: mpsc::channel(),
            left: HashMap::new(),
            deleting: None,
            refused: None,
            reset: None,
            told: None,
            name: String::new(),
            agent: None,
            data: None,
        }
    }
}

/// The folders that exist, written as the system writes them through links.
fn canonical(path: &Path) -> Option<PathBuf> {
    tsumugi_sys::fs::canonicalize(path).ok()
}

/// Makes `op` of the settings as `now` has them: the change when it is not
/// refused, else why it is.
fn attempt<T>(
    cx: &mut Cx<'_, '_>,
    now: &Settings,
    refused: &mut Option<String>,
    op: impl FnOnce(&mut Settings) -> Result<T, String>,
) -> Option<T> {
    let mut trial = now.clone();
    match op(&mut trial) {
        Ok(made) => {
            *refused = None;
            cx.changes.push(Box::new(move |s| *s = trial));
            Some(made)
        }
        Err(why) => {
            *refused = Some(why);
            None
        }
    }
}

/// Makes `edit` to the profile `id` the change; a profile gone is left gone.
pub fn edit(s: &mut Settings, id: &ProfileId, edit: impl FnOnce(&mut AgentProfile)) {
    if let Ok(profile) = profiles::profile_mut(s, id) {
        edit(profile);
    }
}

fn agent_names() -> impl Iterator<Item = (Agent, String)> {
    Agent::ALL.into_iter().map(|a| (a, a.label().to_string()))
}

impl Agents {
    pub fn page(&self, now: &Settings) -> AgentPage {
        agent_pages::shown(now, self.chosen.as_ref())
    }

    pub fn choose(&mut self, page: AgentPage) {
        if self.told.as_ref().is_some_and(|(on, _)| *on != page) {
            self.told = None;
        }
        (self.refused, self.deleting) = (None, None);
        self.chosen = Some(page);
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_, '_>, now: &Settings) {
        self.receive(cx);
        let theme = cx.theme();
        let page = self.page(now);
        if let Some((on, said)) = &self.told
            && *on == page
        {
            ui.label(RichText::new(said).size(13.).color(theme.var("--text-2")));
        }
        match page {
            AgentPage::Profile(id) => {
                if let Some(profile) = now.profiles.iter().find(|p| p.id == id) {
                    ui.push_id(&id, |ui| self.profile(ui, cx, now, profile));
                }
            }
            AgentPage::NewProfile => self.new_profile(ui, cx, now),
        }
    }

    fn profile(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx<'_, '_>,
        now: &Settings,
        profile: &AgentProfile,
    ) {
        let theme = cx.theme();
        let state = cx.draw.state;
        let env = cx.env;
        let id = &profile.id;
        let agent = profile.agent();
        let default = now.profile == *id;
        let work = state.view.hosts.work(env);
        let facts = work.and_then(|w| w.agents.of(agent));
        let reports_usage = facts.is_some_and(|f| f.usage_limits);
        let program = facts.map(|f| f.program.clone()).unwrap_or_default();
        let data = self.data.get_or_insert_with(work_data_dir).clone();

        ui.horizontal(|ui| {
            ui.label(RichText::new(profile.label()).font(crate::theme::bold(16.)));
            if default {
                note(ui, theme, "Used for new sessions");
            }
        });
        let starts = format!(
            "Starts {}. Changes reach new sessions; running ones keep theirs.",
            agent.label()
        );
        note(ui, theme, &starts);
        ui.horizontal(|ui| {
            if !default && button(ui, theme, Weight::Primary, "Use for new sessions", true) {
                attempt(cx, now, &mut self.refused, |s| {
                    profiles::make_default(s, id)
                });
            }
            if button(ui, theme, Weight::Plain, "Duplicate", true) {
                let copy = attempt(cx, now, &mut self.refused, |s| {
                    profiles::duplicate_profile(s, id, &data.clone()?, canonical)
                });
                if let Some(copy) = copy {
                    self.choose(AgentPage::Profile(copy));
                }
            }
            if !default
                && button(
                    ui,
                    theme,
                    Weight::Danger,
                    "Delete…",
                    self.deleting.is_none(),
                )
            {
                self.deleting = Some(Deleting {
                    id: id.clone(),
                    with_folder: false,
                    pending: Pending::default(),
                });
            }
        });
        if let Some(why) = &self.refused {
            failed(ui, theme, why);
        }
        let folder = match &data {
            Ok(data) => profiles::login_folder(profile, data, canonical),
            Err(_) => profile
                .home
                .clone()
                .map_or(LoginFolder::Terminal, LoginFolder::Kept),
        };
        self.delete(ui, cx, now, profile, folder);

        ui.add_space(8.);
        let rename = id.clone();
        cx.text(ui, "Name", "", &profile.name, 1, "", move |s, name| {
            // A name refused, as an empty one, leaves the one there is.
            let _ = profiles::rename_profile(s, &rename, name);
        });
        let mut to = agent;
        parts::row(
            ui,
            theme,
            "Agent",
            "Changing it resets the model, options, login and command.",
            |ui| parts::select(ui, theme, &mut false, "agent", &mut to, agent_names()),
        );
        if to != agent {
            let said = attempt(cx, now, &mut self.refused, |s| {
                profiles::change_agent(s, id, to)
            });
            self.reset = said.flatten().map(|said| (id.clone(), said));
        }
        if let Some((of, said)) = &self.reset
            && of == id
        {
            ui.label(RichText::new(said).size(12.).color(theme.var("--wait")));
        }
        self.login(ui, cx, now, profile, &data);
        let poll = id.clone();
        cx.toggle(
            ui,
            "Poll usage",
            "Ask the agent for this login's usage limits now and then; off, nothing is asked and the usage list says so.",
            profile.poll_usage,
            move |s, on| edit(s, &poll, |p| p.poll_usage = on),
        );
        if reports_usage && profile.poll_usage {
            let shown = profile.usage_limits;
            let mut next = shown;
            parts::row(
                ui,
                theme,
                "Usage limits shown",
                "Which account limits the details panel shows for this profile.",
                |ui| {
                    parts::check(ui, &mut next.models, "Per-model & other");
                    parts::check(ui, &mut next.week, "Weekly");
                    parts::check(ui, &mut next.session, "Session");
                },
            );
            if next != shown {
                let id = id.clone();
                cx.changes
                    .push(Box::new(move |s| edit(s, &id, |p| p.usage_limits = next)));
            }
        }
        section(ui, theme, "New sessions");
        let work = state.view.hosts.work(env);
        let catalog = work.map_or(&[][..], |w| w.profile_models.as_slice());
        agent_options::show(ui, cx, catalog, profile);

        ui.add_space(8.);
        let title = format!("Advanced: how {} is started", agent.label());
        egui::CollapsingHeader::new(title)
            .id_salt("advanced")
            .show(ui, |ui| launch(ui, cx, profile, &program));
    }

    fn delete(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx<'_, '_>,
        now: &Settings,
        profile: &AgentProfile,
        folder: LoginFolder,
    ) {
        let theme = cx.theme();
        let Some(deleting) = self.deleting.as_mut().filter(|d| d.id == profile.id) else {
            return;
        };
        let name = profile.label().to_string();
        let shown = |p: &Path| tilde(p, &home());
        let deletable = matches!(folder, LoginFolder::Deletable(_));
        let (mut confirm, mut keep) = (false, false);
        egui::Frame::new()
            .stroke((1., theme.var("--fail")))
            .corner_radius(8.)
            .inner_margin(12.)
            .show(ui, |ui| {
                ui.label(RichText::new(format!("Delete {name}?")).font(crate::theme::bold(13.)));
                note(
                    ui,
                    theme,
                    "Sessions that ran from it keep running, and are resumed, as they started.",
                );
                match &folder {
                    LoginFolder::Terminal => {
                        note(ui, theme, "It uses your terminal's login, which is left as it is.");
                    }
                    LoginFolder::Deletable(at) => {
                        let label = format!("Also delete its login folder {}", shown(at));
                        parts::check(ui, &mut deleting.with_folder, label);
                        let ink = if deleting.with_folder {
                            "--fail"
                        } else {
                            "--wait"
                        };
                        let loses = "Deleting the folder loses the login, history and settings kept in it, and the sessions that ran in it can no longer be resumed. Left unchosen, the folder stays.";
                        ui.label(RichText::new(loses).size(12.).color(theme.var(ink)));
                    }
                    LoginFolder::Kept(at) => {
                        let kept = format!(
                            "Its login folder {} was not made by Tsumugi, so it is left as it is.",
                            shown(at)
                        );
                        note(ui, theme, &kept);
                    }
                }
                deleting.pending.status(ui, theme);
                let label = if deleting.with_folder && deletable {
                    "Delete agent setup and folder"
                } else {
                    "Delete agent setup"
                };
                ui.horizontal(|ui| {
                    let ready = !deleting.pending.busy();
                    confirm = button(ui, theme, Weight::Danger, label, ready);
                    keep = button(ui, theme, Weight::Plain, "Keep", ready);
                });
            });
        let gone = deleting.with_folder && deletable;
        if keep {
            self.deleting = None;
            return;
        }
        // The folder goes first, through the work host, which refuses it
        // while sessions run there.
        if confirm && gone {
            let ask = Ask::DeleteLogin {
                profile: profile.id.clone(),
            };
            deleting.pending.send(cx.draw.state, cx.env, ask);
            return;
        }
        if !(confirm || deleting.pending.busy() && deleting.pending.done()) {
            return;
        }
        let gone = !confirm;
        let id = profile.id.clone();
        if attempt(cx, now, &mut self.refused, |s| {
            profiles::delete_profile(s, &id)
        })
        .is_some()
        {
            let next = AgentPage::Profile(now.profile.clone());
            self.choose(next.clone());
            self.told = Some((next, profiles::deleted_notice(&name, &folder, gone, shown)));
        }
    }

    fn login(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx<'_, '_>,
        now: &Settings,
        profile: &AgentProfile,
        data: &Result<PathBuf, String>,
    ) {
        let theme = cx.theme();
        let agent = profile.agent();
        let key: Key = (profile.id.clone(), profile.home.clone());
        if !self.probes.contains_key(&key) && cx.draw.state.connected_in(cx.env) {
            self.probe(cx, key.clone(), None);
        }
        let known = self.probes.get(&key).cloned();
        let (chip, ink) = match &known {
            None | Some(Probed::Asking) => ("Checking…", "--text-3"),
            Some(Probed::LoggingIn(_)) => ("Waiting for login…", "--text-3"),
            Some(Probed::Is(standing)) => (
                standing.label(),
                match standing {
                    LoginStanding::LoggedIn => "--done",
                    LoginStanding::LoggedOut => "--wait",
                    LoginStanding::Unknown => "--text-3",
                    LoginStanding::Missing => "--fail",
                },
            ),
            Some(Probed::Failed(_)) => ("Unknown", "--text-3"),
        };
        let said = match &known {
            Some(Probed::Is(LoginStanding::Missing)) => format!(
                "{} isn't installed. Install it, or set the agent setup's launch command.",
                agent.label()
            ),
            Some(Probed::Is(LoginStanding::Unknown)) => {
                format!("{} didn't say whether it is logged in.", agent.label())
            }
            Some(Probed::Failed(why)) => why.clone(),
            Some(Probed::Is(LoginStanding::LoggedOut)) => {
                logins::without_login(agent).unwrap_or_default().to_string()
            }
            _ => String::new(),
        };
        let whose = match &profile.home {
            None => format!(
                "{} as it runs in your terminal: logging in or out there changes it here too.",
                agent.label()
            ),
            Some(folder) => format!(
                "Kept apart from your terminal's in {}. {} logs in itself; Tsumugi keeps no passwords.",
                tilde(folder, &home()),
                agent.label()
            ),
        };
        let hint = format!("{whose} {said}");
        let own = profile.home.is_some();
        let mut chosen = own;
        let (mut again, mut open, mut cancel) = (false, false, None);
        let choices: &[(bool, &str)] = if matches!(agent, Agent::Antigravity | Agent::Generic) {
            &[(false, profiles::TERMINAL)]
        } else {
            &[(false, profiles::TERMINAL), (true, profiles::OWN)]
        };
        parts::row(ui, theme, "Login", hint.trim(), |_| {});
        ui.horizontal(|ui| {
            ui.scope(|ui| {
                let choices = choices.iter().map(|(v, name)| (*v, name.to_string()));
                parts::select(ui, theme, &mut false, "login", &mut chosen, choices);
            });
            let busy = matches!(known, None | Some(Probed::Asking));
            if let Some(terminal) = known.as_ref().and_then(Probed::waiting) {
                if button(ui, theme, Weight::Plain, "Cancel", true) {
                    cancel = Some(terminal);
                }
            } else {
                let logged_out = known == Some(Probed::Is(LoginStanding::LoggedOut));
                let weight = if logged_out {
                    Weight::Primary
                } else {
                    Weight::Plain
                };
                open = button(ui, theme, weight, "Open login terminal", !busy);
            }
            again = button(ui, theme, Weight::Plain, "Check again", !busy);
            ui.label(RichText::new(chip).size(12.).color(theme.var(ink)));
        });
        ui.add_space(8.);
        if again {
            self.probe(cx, key.clone(), None);
        }
        if open {
            let send = self.answers.0.clone();
            let ask = Ask::OpenLogin {
                profile: profile.id.clone(),
                cols: 0,
                rows: 0,
            };
            let key = key.clone();
            cx.draw.state.ask_in(cx.env, ask, move |answer| {
                let _ = send.send(Answered::Terminal(key, answer));
                Vec::new()
            });
        }
        if let Some(terminal) = cancel
            && let Some(link) = cx.draw.state.link_in(cx.env)
        {
            link.send(Request::EndTerminal { id: terminal });
        }
        if chosen != own {
            self.set_login(cx, now, profile, chosen, data);
        }
    }

    fn set_login(
        &mut self,
        cx: &mut Cx<'_, '_>,
        now: &Settings,
        profile: &AgentProfile,
        own: bool,
        data: &Result<PathBuf, String>,
    ) {
        let id = &profile.id;
        let login = match (own, self.left.get(id)) {
            (false, _) => Login::Terminal,
            (true, Some(left)) if profile.home.is_none() => Login::Again(left.clone()),
            (true, _) => Login::Own,
        };
        let changed = attempt(cx, now, &mut self.refused, |s| {
            profiles::set_login(s, id, login, &data.clone()?, canonical)
        });
        if changed.is_none() {
            return;
        }
        match (&profile.home, own) {
            (Some(had), false) => {
                self.left.insert(id.clone(), had.clone());
            }
            (None, true) => {
                self.left.remove(id);
            }
            _ => {}
        }
    }

    /// Asks whether the profile of `key` is logged in, once the terminal
    /// `after` has ended when one is named.
    fn probe(&mut self, cx: &Cx<'_, '_>, key: Key, after: Option<u128>) {
        let waiting = self.probes.get(&key).and_then(Probed::waiting);
        let now = logins::waited(waiting, after).map_or(Probed::Asking, Probed::LoggingIn);
        self.probes.insert(key.clone(), now);
        let ask = Ask::LoginStanding {
            profile: key.0.clone(),
            after,
        };
        let send = self.answers.0.clone();
        cx.draw.state.ask_in(cx.env, ask, move |answer| {
            let _ = send.send(Answered::Standing(key, after, answer));
            Vec::new()
        });
    }

    fn receive(&mut self, cx: &Cx<'_, '_>) {
        while let Ok(answered) = self.answers.1.try_recv() {
            match answered {
                Answered::Standing(key, after, answer) => {
                    let (got, standing) = match answer {
                        Answer::LoginStanding { standing } => {
                            (Probed::Is(standing), Some(standing))
                        }
                        answer => (
                            Probed::Failed(tsumugi_window_shared::link::refusal(answer)),
                            None,
                        ),
                    };
                    let waiting = self.probes.get(&key).and_then(Probed::waiting);
                    if logins::still_waited(waiting, after, standing).is_none() {
                        self.probes.insert(key, got);
                    }
                }
                Answered::Terminal(key, Answer::Terminal { terminal }) => {
                    self.probe(cx, key, Some(terminal.id));
                }
                Answered::Terminal(key, answer) => {
                    let why = tsumugi_window_shared::link::refusal(answer);
                    self.probes.insert(key, Probed::Failed(why));
                }
            }
        }
    }

    fn new_profile(&mut self, ui: &mut Ui, cx: &mut Cx<'_, '_>, now: &Settings) {
        let theme = cx.theme();
        ui.label(RichText::new("New agent setup").font(crate::theme::bold(16.)));
        note(
            ui,
            theme,
            "An agent setup selects a program installed in this working environment, its login and how new sessions start.",
        );
        if let Some(why) = &self.refused {
            failed(ui, theme, why);
        }
        ui.add_space(8.);
        let mut enter = false;
        parts::row(ui, theme, "Name", "It can be renamed later.", |ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text("Work")
                    .desired_width(240.)
                    .margin(egui::Margin::ZERO)
                    .frame(parts::boxed(theme)),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, "New agent setup's name")
            });
            enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        let mut agent = self.agent.unwrap_or_else(|| now.default_agent());
        parts::row(ui, theme, "Agent", "", |ui| {
            parts::select(
                ui,
                theme,
                &mut false,
                "new agent",
                &mut agent,
                agent_names(),
            )
        });
        self.agent = Some(agent);
        if button(ui, theme, Weight::Primary, "Create agent setup", true) || enter {
            let name = self.name.clone();
            let made = attempt(cx, now, &mut self.refused, |s| {
                profiles::add_profile(s, &name, agent)
            });
            if let Some(id) = made {
                (self.name, self.agent) = (String::new(), None);
                self.choose(AgentPage::Profile(id));
            }
        }
    }
}

/// How the profile's program is started.
fn launch(ui: &mut Ui, cx: &mut Cx<'_, '_>, profile: &AgentProfile, program: &str) {
    let launch = &profile.launch;
    let says = format!("The program and its arguments; empty for {program}.");
    let id = profile.id.clone();
    cx.text(
        ui,
        "Command",
        &says,
        &format_command(&launch.command),
        1,
        program,
        move |s, v| {
            if let Some(command) = parse_command(v) {
                edit(s, &id, |p| p.launch.command = command);
            }
        },
    );
    let id = profile.id.clone();
    cx.toggle(
        ui,
        "Start through the shell",
        "Run by your shell as an interactive login shell, so what its startup files set reaches it.",
        launch.via_shell,
        move |s, on| edit(s, &id, |p| p.launch.via_shell = on),
    );
    let id = profile.id.clone();
    cx.text(
        ui,
        "Environment",
        "Variables set for it, one a line as NAME=value.",
        &format_env(&launch.env),
        3,
        "",
        move |s, v| edit(s, &id, |p| p.launch.env = parse_env(v)),
    );
}
