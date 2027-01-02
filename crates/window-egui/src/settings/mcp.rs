//! The MCP servers page: the servers the work host keeps for every new
//! session, the official registry to find more, and what the user's other
//! tools already have. Every change is a save of the whole list, made at
//! once.
use super::{
    mcp_oauth::{self, Login},
    values,
    widgets::Cx,
};
use crate::{
    forms::parts::{self, Weight, button, failed, note, section, switch},
    theme::Theme,
};
use eframe::egui::{self, Align, RichText, Ui};
use std::{
    collections::BTreeMap,
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_model::mcp::{McpOrigin, McpScope, McpTransport};
use tsumugi_protocol::{
    Answer, Ask, DiscoveredMcpServer, McpCandidate, McpDiscoveryProblem, McpField, McpOAuthStatus,
    McpOption, McpOptionSource, McpProbeStatus, McpReview, McpReviewed, McpServerList,
    McpServerView, McpTarget,
};
use tsumugi_window_shared::{
    link::refusal,
    mcp::{
        form::{Form, How, Kind, Line, SecretState},
        found,
        ops::{self, Gate, Op, Saved, Standing, Tone},
        search::{Phase, Search},
    },
};

/// How long typing stops before the registry is asked.
const PAUSE: Duration = Duration::from_millis(400);

/// What comes back from what was asked.
pub(super) enum Told {
    Listed(Answer),
    Saved(Op, Answer),
    Probed(String, Answer),
    Searched(u64, Answer),
    Scanned(Answer),
    OAuth(mcp_oauth::Told),
}

enum Probe {
    Checking,
    Done(Result<McpProbeStatus, String>),
}

/// What the work host found wrong, by entry and for the list.
#[derive(Default)]
struct Problems {
    by_entry: BTreeMap<String, Vec<String>>,
    of_list: Vec<String>,
}

/// The servers other tools have, once asked for.
#[derive(Default)]
enum Scan {
    #[default]
    Idle,
    Scanning,
    Done {
        found: Vec<DiscoveredMcpServer>,
        problems: Vec<McpDiscoveryProblem>,
        truncated: bool,
    },
    Failed(String),
}

/// A form to open, asked for by the part of the page that offers it.
type Open = Option<Form>;

pub struct Mcp {
    pub(super) answers: (mpsc::Sender<Told>, mpsc::Receiver<Told>),
    asked: bool,
    oauth: bool,
    scopes: bool,
    list: Option<McpServerList>,
    load_error: Option<String>,
    form: Option<Form>,
    /// A save of the form was tried, so its hints are no longer hints.
    attempted: bool,
    /// Sign in once the form is saved.
    setup: bool,
    /// A save that waits for the user to have seen what it asks them to
    /// confirm.
    pending: Option<(Op, Vec<McpReview>)>,
    notice: Option<String>,
    pub(super) error: Option<String>,
    problems: Problems,
    probes: BTreeMap<String, Probe>,
    pub(super) auth: BTreeMap<String, McpOAuthStatus>,
    pub(super) login: Option<Login>,
    deleting: Option<String>,
    busy: bool,
    search: Search,
    /// The query to ask once typing has stopped, and when.
    due: Option<(u64, Instant)>,
    scan: Scan,
    /// Scroll to the top, where what was just opened is.
    top: bool,
    /// The fields that held a secret, to be taken out of egui's memory.
    secrets: Vec<egui::Id>,
}

impl Default for Mcp {
    fn default() -> Self {
        Self {
            answers: mpsc::channel(),
            asked: false,
            oauth: false,
            scopes: false,
            list: None,
            load_error: None,
            form: None,
            attempted: false,
            setup: false,
            pending: None,
            notice: None,
            error: None,
            problems: Problems::default(),
            probes: BTreeMap::new(),
            auth: BTreeMap::new(),
            login: None,
            deleting: None,
            busy: false,
            search: Search::new(),
            due: None,
            scan: Scan::default(),
            top: false,
            secrets: Vec::new(),
        }
    }
}

/// Asks the work host, and has the answer told as `told` makes it.
pub(super) fn ask(
    cx: &Cx<'_, '_>,
    send: &mpsc::Sender<Told>,
    ask: Ask,
    told: impl FnOnce(Answer) -> Told + Send + 'static,
) {
    cx.ask(send, ask, told);
}

/// Takes the text typed in the fields of `ids` out of egui's memory, with
/// what it kept to undo it.
pub(super) fn forget(ctx: &egui::Context, ids: &mut Vec<egui::Id>) {
    ctx.data_mut(|data| {
        for id in ids.drain(..) {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
    });
}

/// A one-line field with an accessible name.
#[allow(clippy::too_many_arguments)]
pub(super) fn field(
    ui: &mut Ui,
    theme: &Theme,
    id: egui::Id,
    name: &str,
    hint: &str,
    width: f32,
    text: &mut String,
    secret: bool,
) -> egui::Response {
    let response = ui.add(
        egui::TextEdit::singleline(text)
            .id(id)
            .password(secret)
            .hint_text(hint)
            .desired_width(width)
            .margin(egui::Margin::ZERO)
            .frame(parts::boxed(theme)),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
    response
}

fn target_text(target: &McpTarget) -> &str {
    match target {
        McpTarget::Remote { url } => url,
        McpTarget::Stdio { command_line } => command_line,
    }
}

/// What an option of the registry is, and where it comes from.
fn option_label(option: &McpOption) -> String {
    match &option.source {
        McpOptionSource::Remote { transport } => format!("Remote server ({transport})"),
        McpOptionSource::Package { registry_type } => format!("Package ({registry_type})"),
    }
}

/// The headers or variables an option takes, as a line.
fn fields_text(fields: &[McpField]) -> Option<String> {
    if fields.is_empty() {
        return None;
    }
    let each: Vec<String> = fields
        .iter()
        .map(|field| {
            let notes: Vec<&str> = [(field.required, "required"), (field.secret, "secret")]
                .into_iter()
                .filter_map(|(on, note)| on.then_some(note))
                .collect();
            if notes.is_empty() {
                field.name.clone()
            } else {
                format!("{} ({})", field.name, notes.join(", "))
            }
        })
        .collect();
    Some(format!("Takes {}", each.join(", ")))
}

/// A boxed part of the page, edged in the colour `edge`.
fn boxed_part(ui: &mut Ui, theme: &Theme, edge: &str, add: impl FnOnce(&mut Ui)) {
    parts::card_item(ui, theme, |ui| {
        egui::Frame::new()
            .stroke((1., theme.var(edge)))
            .corner_radius(8.)
            .inner_margin(12.)
            .show(ui, add);
    });
}

impl Mcp {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_, '_>) {
        let theme = cx.theme();
        let view = &cx.draw.state.view;
        let link = view.hosts.get(cx.env).map(|host| &host.link);
        self.oauth = ops::oauth(link);
        self.scopes = ops::scopes_supported(link);
        match ops::gate(link, values::writable(cx.draw.state, cx.env)) {
            Gate::Ready => {}
            Gate::Offline => {
                // Read again once it is back.
                self.asked = false;
                parts::unboxed(ui, theme, |ui| {
                    note(
                        ui,
                        theme,
                        "The work machine cannot be reached. Its MCP servers are kept on it: they show here, and can be changed, once it is connected again.",
                    );
                });
                return;
            }
            Gate::Waiting => {
                return parts::unboxed(ui, theme, |ui| {
                    note(ui, theme, "Waiting for the work host…")
                });
            }
            Gate::TooOld => {
                return parts::unboxed(ui, theme, |ui| {
                    note(
                        ui,
                        theme,
                        "This work host is too old to keep MCP servers. Update Tsumugi on the work machine and connect again; it needs protocol version 64.",
                    )
                });
            }
        }
        if !self.asked {
            self.asked = true;
            self.reload(cx);
        }
        self.receive(ui, cx);
        self.run_due(ui, cx);
        if std::mem::take(&mut self.top) {
            ui.scroll_to_cursor(Some(Align::TOP));
        }
        parts::unboxed(ui, theme, |ui| {
            match &self.list {
                Some(list) => note(
                    ui,
                    theme,
                    &format!(
                        "{} Running sessions keep what they started with.",
                        ops::agents_note(&list.agents)
                    ),
                ),
                None => note(
                    ui,
                    theme,
                    "Servers kept here are given to new sessions of the agents that take MCP servers.",
                ),
            }
            note(
                ui,
                theme,
                "Everything on this page is saved at once on the work machine, not with the other settings. The Google and Slack connectors of a bot are separate: set them up in the bot's sheet.",
            );
            if let Some(text) = &self.notice {
                note(ui, theme, text);
            }
            if let Some(text) = &self.error {
                failed(ui, theme, &format!("Could not save: {text}"));
            }
            for text in &self.problems.of_list {
                failed(ui, theme, text);
            }
        });
        self.review(ui, cx);
        mcp_oauth::show(self, ui, cx);
        self.form(ui, cx);
        self.servers(ui, cx);
        self.registry(ui, cx);
        self.others(ui, cx);
    }

    fn reload(&mut self, cx: &Cx<'_, '_>) {
        ask(cx, &self.answers.0, Ask::ReadMcpServers, Told::Listed);
    }

    /// Takes `list` as the list now, and the form as it stands against it.
    fn take(&mut self, cx: &Cx<'_, '_>, list: McpServerList) {
        for view in &list.servers {
            if matches!(view.server.transport, McpTransport::Remote { .. }) && self.oauth {
                mcp_oauth::ask_status(cx, &self.answers.0, &view.server.id);
            }
        }
        self.form = self.form.take().map(|form| form.rebased(&list));
        self.list = Some(list);
    }

    fn receive(&mut self, ui: &Ui, cx: &Cx<'_, '_>) {
        while let Ok(told) = self.answers.1.try_recv() {
            match told {
                Told::Listed(Answer::McpServers(list)) => {
                    self.load_error = None;
                    self.take(cx, *list);
                }
                Told::Listed(other) => self.load_error = Some(refusal(other)),
                Told::Saved(op, answer) => self.settled(ui, cx, op, ops::saved(answer)),
                Told::Probed(id, answer) => {
                    self.probes.insert(id, Probe::Done(ops::probed(answer)));
                }
                Told::Searched(generation, answer) => {
                    self.search.arrived(generation, answer);
                }
                Told::Scanned(Answer::McpDiscovered {
                    found,
                    problems,
                    truncated,
                }) => {
                    self.scan = Scan::Done {
                        found,
                        problems,
                        truncated,
                    }
                }
                Told::Scanned(other) => self.scan = Scan::Failed(refusal(other)),
                Told::OAuth(told) => mcp_oauth::receive(self, ui, cx, told),
            }
        }
    }

    /// Forgets the answers signing in to `id` made stale.
    pub(super) fn signed(&mut self, id: &str) {
        self.probes.remove(id);
    }

    pub(super) fn needs_auth(&self, id: &str) -> bool {
        matches!(
            self.probes.get(id),
            Some(Probe::Done(Ok(McpProbeStatus::NeedsAuth { .. })))
        )
    }

    pub(super) fn can_oauth(&self) -> bool {
        self.oauth
    }

    fn save(&mut self, cx: &Cx<'_, '_>, op: Op, reviewed: Vec<McpReviewed>) {
        let Some(list) = &self.list else {
            return;
        };
        if self.busy {
            return;
        }
        (self.busy, self.error) = (true, None);
        let save = ops::save_ask(list, &op, reviewed);
        ask(cx, &self.answers.0, save, |answer| Told::Saved(op, answer));
    }

    /// What an answer to a save of `op` does to the page.
    fn settled(&mut self, ui: &Ui, cx: &Cx<'_, '_>, op: Op, outcome: Saved) {
        (self.busy, self.pending) = (false, None);
        match outcome {
            Saved::Done(list) => {
                self.notice = None;
                self.problems = Problems::default();
                self.deleting = None;
                // What they found is of the servers as they were.
                self.probes.clear();
                if let Op::Upsert(edit) = op {
                    let remote = matches!(edit.server.transport, McpTransport::Remote { .. });
                    if self.oauth && self.setup && edit.server.enabled && remote {
                        self.auth.remove(&edit.server.id);
                        self.login = Some(Login::new(edit.server.id));
                        self.top = true;
                    }
                    self.close_form(ui);
                }
                self.take(cx, list);
            }
            Saved::Review { reviews, current } => {
                self.take(cx, current);
                self.pending = Some((op, reviews));
                self.top = true;
            }
            Saved::Stale(current) => {
                let was_kept = self.form.as_ref().is_some_and(|form| !form.is_new);
                self.take(cx, current);
                let gone = was_kept && self.form.as_ref().is_some_and(|form| form.is_new);
                let said = if gone {
                    "The list was changed elsewhere, so it was read again and nothing was saved. The server you are editing is gone from it: saving the form adds it again."
                } else {
                    "The list was changed elsewhere, so it was read again and nothing was saved. Look at it and make the change again."
                };
                self.notice = Some(said.into());
            }
            Saved::Invalid {
                problems,
                about_list,
                current,
            } => {
                self.take(cx, current);
                self.problems = Problems {
                    by_entry: problems,
                    of_list: about_list,
                };
                self.notice = None;
            }
            Saved::Failed(text) => self.error = Some(text),
        }
    }

    fn open_form(&mut self, ui: &Ui, form: Form) {
        self.close_form(ui);
        self.setup = false;
        self.login = None;
        self.form = Some(form);
        self.pending = None;
        self.deleting = None;
        self.notice = None;
        self.error = None;
        self.problems = Problems::default();
        self.top = true;
    }

    fn close_form(&mut self, ui: &Ui) {
        self.form = None;
        self.attempted = false;
        forget(ui.ctx(), &mut self.secrets);
    }

    /// What the work host asks the user to confirm before it lets a server
    /// run.
    fn review(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>) {
        let theme = cx.theme();
        let Some((op, reviews)) = &self.pending else {
            return;
        };
        let (mut confirm, mut keep) = (false, false);
        let busy = self.busy;
        boxed_part(ui, theme, "--wait", |ui| {
            let asks = if reviews.len() > 1 {
                "Confirm what these servers run?"
            } else {
                "Confirm what this server runs?"
            };
            ui.label(RichText::new(asks).font(crate::theme::bold(13.)));
            note(
                ui,
                theme,
                "An agent starts it with your permissions on the work machine. Nothing is saved until you confirm; a change to any of this asks again.",
            );
            for review in reviews {
                let text = ops::review_text(review);
                ui.add_space(6.);
                let new = if text.is_new { " · new" } else { "" };
                ui.label(
                    RichText::new(format!("{}{new}", text.name)).font(crate::theme::bold(13.)),
                );
                note(ui, theme, &format!("From {}", text.provider));
                note(ui, theme, text.target_label);
                ui.label(RichText::new(&text.target).monospace().size(12.));
                for entry in &text.entries {
                    ui.label(RichText::new(format!("• {entry}")).monospace().size(12.));
                }
                if let Some(kept) = &text.kept {
                    failed(ui, theme, kept);
                }
            }
            ui.horizontal(|ui| {
                confirm = button(ui, theme, Weight::Primary, "Confirm and save", !busy);
                keep = button(ui, theme, Weight::Plain, "Cancel", !busy);
            });
        });
        if confirm {
            let (op, reviewed) = (op.clone(), ops::reviewed_by(reviews));
            self.save(cx, op, reviewed);
        }
        if keep {
            self.pending = None;
        }
    }

    fn form(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>) {
        let theme = cx.theme();
        let (Some(form), Some(list)) = (&mut self.form, &self.list) else {
            return;
        };
        let title = if form.is_new {
            "Add a server".to_owned()
        } else {
            format!("Edit {}", form.name.trim())
        };
        section(ui, theme, &title);
        if form.origin != McpOrigin::Custom {
            let origin = ops::origin_text(&form.origin);
            parts::card_note(
                ui,
                theme,
                &format!("{origin}. What the registry says of itself is not verified by Tsumugi."),
            );
        }
        let id = |name: &str| egui::Id::unique(("mcp form", name));
        parts::row(
            ui,
            theme,
            "Name",
            "What the agent calls it; its tools are mcp__name__…. Lower-case letters, digits, _ and -.",
            |ui| {
                field(
                    ui,
                    theme,
                    id("name"),
                    "Server name",
                    "",
                    220.,
                    &mut form.name,
                    false,
                );
            },
        );
        parts::row(
            ui,
            theme,
            "On",
            "A server that is on is started with new sessions, once you have confirmed what it runs.",
            |ui| {
                switch(ui, theme, "On", &mut form.enabled);
            },
        );
        parts::row(ui, theme, "Kind", "", |ui| {
            let kinds = [
                (Kind::Remote, "Remote server (address)".to_owned()),
                (Kind::Stdio, "Command".to_owned()),
            ];
            parts::select(ui, theme, &mut false, "Kind", &mut form.kind, kinds);
        });
        let remote = form.kind == Kind::Remote;
        if remote {
            parts::row(
                ui,
                theme,
                "Address",
                "https, or http to this machine. No credentials in it: put them in a header.",
                |ui| {
                    let hint = "https://example.com/mcp";
                    field(
                        ui,
                        theme,
                        id("url"),
                        "Server address",
                        hint,
                        320.,
                        &mut form.url,
                        false,
                    );
                },
            );
            let signed = mcp_oauth::label(self.oauth, self.auth.get(&form.id), || {
                matches!(
                    self.probes.get(&form.id),
                    Some(Probe::Done(Ok(McpProbeStatus::NeedsAuth { .. })))
                )
            });
            let oauth = self.oauth;
            let setup = &mut self.setup;
            parts::row(
                ui,
                theme,
                &format!("OAuth · {signed}"),
                "Set up sign-in after saving and confirming this address. Turn the server on first.",
                |ui| {
                    if oauth {
                        ui.add_enabled_ui(form.enabled, |ui| {
                            parts::check(ui, setup, "Sign in after saving");
                        });
                    }
                },
            );
        } else {
            parts::row(
                ui,
                theme,
                "Command",
                "The program an agent starts and talks to.",
                |ui| {
                    field(
                        ui,
                        theme,
                        id("command"),
                        "Command",
                        "npx",
                        320.,
                        &mut form.command,
                        false,
                    );
                },
            );
            let runs = if form.command.trim().is_empty() {
                String::new()
            } else {
                format!(" Runs: {}", form.command_line())
            };
            parts::row(
                ui,
                theme,
                "Arguments",
                &format!("One to a line.{runs}"),
                |ui| {
                    let response = ui.add(
                        egui::TextEdit::multiline(&mut form.args)
                            .id(id("args"))
                            .desired_rows(3)
                            .desired_width(320.)
                            .hint_text("-y\n@scope/server@1.2.3")
                            .margin(egui::Margin::ZERO)
                            .frame(parts::boxed(theme)),
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Arguments")
                    });
                },
            );
        }
        let what = if remote {
            "Headers"
        } else {
            "Environment variables"
        };
        section(ui, theme, what);
        parts::card_note(
            ui,
            theme,
            "A secret is typed once and kept only by the work host; it is never shown again. Leave a secret empty to keep the one held.",
        );
        let states: Vec<SecretState> = form.lines().iter().map(|l| form.secret_state(l)).collect();
        let mut remove = None;
        let secrets = &mut self.secrets;
        for (at, line) in form.lines_mut().iter_mut().enumerate() {
            let secret = states[at];
            parts::card_item_compact(ui, theme, |ui| {
                ui.horizontal_wrapped(|ui| {
                    field(
                        ui,
                        theme,
                        id("name").with(at),
                        "Name",
                        "Name",
                        140.,
                        &mut line.name,
                        false,
                    );
                    let mut how = line.how;
                    let mut ways = vec![
                        (How::Plain, "Plain value".to_owned()),
                        (How::Secret, "Secret".to_owned()),
                    ];
                    if !remote {
                        ways.push((How::Inherit, "From the work host's environment".to_owned()));
                    }
                    if parts::select(ui, theme, &mut false, ("mcp how", at), &mut how, ways) {
                        line.how = how;
                        // A value typed for one way is not carried to another.
                        line.value.clear();
                    }
                    let is_secret = line.how == How::Secret;
                    if line.how != How::Inherit {
                        let hint = match (is_secret, secret) {
                            (true, SecretState::Kept) => "set — leave empty to keep",
                            (true, SecretState::Missing) => "not set",
                            (true, SecretState::Given) => "",
                            _ => "value",
                        };
                        let value = id("value").with(at);
                        let name = if is_secret { "Secret value" } else { "Value" };
                        field(
                            ui,
                            theme,
                            value,
                            name,
                            hint,
                            200.,
                            &mut line.value,
                            is_secret,
                        );
                        if is_secret && !secrets.contains(&value) {
                            secrets.push(value);
                        }
                    }
                    match (is_secret, secret) {
                        (true, SecretState::Kept) => note(ui, theme, "set"),
                        (true, SecretState::Missing) => failed(ui, theme, "not set"),
                        (true, SecretState::Given) => note(ui, theme, "new value"),
                        _ => {}
                    }
                    if button(ui, theme, Weight::Plain, "Remove", true) {
                        remove = Some(at);
                    }
                });
            });
        }
        if let Some(at) = remove {
            form.lines_mut().remove(at);
            // The fields after it take each other's places.
            forget(ui.ctx(), secrets);
        }
        let add = if remote { "Add header" } else { "Add variable" };
        parts::card_item_compact(ui, theme, |ui| {
            if button(ui, theme, Weight::Plain, add, true) {
                form.lines_mut().push(Line::new("", How::Plain, ""));
            }
        });
        if self.scopes {
            parts::row(
                ui,
                theme,
                "Scope",
                "Selected bots only keeps it from every other session; turn it on in a bot's sheet.",
                |ui| {
                    let scopes = [
                        (McpScope::All, "All sessions".to_owned()),
                        (McpScope::Bots, "Selected bots only".to_owned()),
                    ];
                    parts::select(ui, theme, &mut false, "Scope", &mut form.scope, scopes);
                },
            );
        }
        let agents = list.agents.clone();
        parts::row(
            ui,
            theme,
            "Given to",
            "All of the agents that take servers unless you limit it. At least one stays.",
            |ui| {
                ui.vertical(|ui| {
                    for agent in &agents {
                        let mut on = form.gives_to(*agent);
                        if parts::check(ui, &mut on, agent.label()).changed() {
                            form.set_agent(*agent, on, &agents);
                        }
                    }
                });
            },
        );
        let problems = form.problems(list);
        for text in self.problems.by_entry.get(&form.id).into_iter().flatten() {
            parts::card_failed(ui, theme, text);
        }
        for text in &problems {
            if self.attempted {
                parts::card_failed(ui, theme, text);
            } else {
                parts::card_note(ui, theme, text);
            }
        }
        for text in form.warnings() {
            parts::card_note(ui, theme, &text);
        }
        parts::card_note(
            ui,
            theme,
            "Saving writes the list on the work host at once. If the server is on, you are asked to confirm what it runs first.",
        );
        let (mut save, mut cancel) = (false, false);
        let busy = self.busy;
        parts::card_item_compact(ui, theme, |ui| {
            ui.horizontal(|ui| {
                save = button(ui, theme, Weight::Primary, "Save", !busy);
                cancel = button(ui, theme, Weight::Plain, "Cancel", !busy);
            });
        });
        if save {
            self.attempted = true;
            if problems.is_empty() {
                let op = Op::Upsert(Box::new(form.edit()));
                self.save(cx, op, Vec::new());
            }
        }
        if cancel {
            self.close_form(ui);
        }
    }

    fn servers(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>) {
        let theme = cx.theme();
        section(ui, theme, "Servers");
        let (mut reload, mut add) = (false, false);
        let ready = self.list.is_some();
        parts::row(
            ui,
            theme,
            "Registered servers",
            "Added by hand, from the registry or from another tool's.",
            |ui| {
                add = button(ui, theme, Weight::Primary, "Add server", ready);
                reload = button(ui, theme, Weight::Plain, "Reload", true);
            },
        );
        if reload {
            self.reload(cx);
        }
        if add {
            self.open_form(ui, Form::blank());
        }
        if let Some(text) = &self.load_error {
            parts::card_failed(ui, theme, &format!("Could not read the servers: {text}"));
        }
        match &self.list {
            None if self.load_error.is_none() => {
                parts::card_note(ui, theme, "Reading the servers…")
            }
            None => {}
            Some(list) if list.servers.is_empty() => parts::card_note(
                ui,
                theme,
                "None yet. Add one, search the registry below, or look at what your other tools have.",
            ),
            Some(list) => {
                for view in list.servers.clone() {
                    ui.push_id(&view.server.id, |ui| self.server(ui, cx, &view));
                }
            }
        }
    }

    fn server(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>, view: &McpServerView) {
        let theme = cx.theme();
        let server = &view.server;
        let id = server.id.clone();
        let standing = ops::standing(view);
        let checking = matches!(self.probes.get(&id), Some(Probe::Checking));
        let limited = if server.agents.is_empty() {
            String::new()
        } else {
            let names: Vec<&str> = server.agents.iter().map(|a| a.label()).collect();
            format!(" · only {}", names.join(", "))
        };
        let selected = if server.scope() == McpScope::Bots {
            " · Selected bots only"
        } else {
            ""
        };
        let says = format!(
            "{}\n{}\n{}{limited}{selected}",
            standing.text(),
            ops::summary(&server.transport),
            ops::origin_text(&server.origin),
        );
        let busy = self.busy;
        let (mut delete, mut edit, mut check, mut confirm) = (false, false, false, false);
        let mut on = standing != Standing::Off;
        let mut switched = false;
        parts::row(ui, theme, &server.name, &says, |ui| {
            delete = button(ui, theme, Weight::Danger, "Delete", !busy);
            edit = button(ui, theme, Weight::Plain, "Edit", !busy);
            let label = if checking { "Checking…" } else { "Check" };
            let checkable = standing == Standing::On && !checking;
            check = button(ui, theme, Weight::Plain, label, checkable);
            if standing == Standing::Waiting {
                confirm = button(ui, theme, Weight::Primary, "Confirm", !busy);
            }
            ui.add_enabled_ui(!busy, |ui| {
                let name = format!("Turn {} on or off", server.name);
                switched = switch(ui, theme, &name, &mut on);
            });
        });
        if switched {
            let op = Op::Switch {
                id: id.clone(),
                enabled: on,
            };
            self.save(cx, op, Vec::new());
        }
        if confirm {
            self.save(cx, Op::Confirm, Vec::new());
        }
        if check {
            self.probes.insert(id.clone(), Probe::Checking);
            let probe = Ask::ProbeMcpServer { id: id.clone() };
            let of = id.clone();
            ask(cx, &self.answers.0, probe, |answer| {
                Told::Probed(of, answer)
            });
        }
        if edit {
            self.open_form(ui, Form::of(view));
        }
        if delete {
            self.deleting = Some(id.clone());
        }
        match self.probes.get(&id) {
            Some(Probe::Done(Ok(status))) => {
                let (tone, text) = ops::probe_text(status);
                let ink = match tone {
                    Tone::Good => "--done",
                    Tone::Warn => "--wait",
                    Tone::Bad => "--fail",
                };
                parts::card_item_compact(ui, theme, |ui| {
                    ui.label(RichText::new(text).size(12.).color(theme.var(ink)));
                });
            }
            Some(Probe::Done(Err(text))) => {
                parts::card_failed(ui, theme, &format!("Could not check: {text}"));
            }
            _ => {}
        }
        if matches!(server.transport, McpTransport::Remote { .. }) {
            mcp_oauth::controls(self, ui, cx, &id, standing == Standing::On);
        }
        for problem in self.problems.by_entry.get(&id).into_iter().flatten() {
            parts::card_failed(ui, theme, problem);
        }
        if self.deleting.as_ref() != Some(&id) {
            return;
        }
        let (mut confirm, mut keep) = (false, false);
        boxed_part(ui, theme, "--fail", |ui| {
            let asks = format!("Delete {}?", server.name);
            ui.label(RichText::new(asks).font(crate::theme::bold(13.)));
            note(
                ui,
                theme,
                "New sessions stop being given it, and the secrets held for it are removed. Sessions that already run keep it until they end.",
            );
            ui.horizontal(|ui| {
                confirm = button(ui, theme, Weight::Danger, "Delete server", !busy);
                keep = button(ui, theme, Weight::Plain, "Keep", !busy);
            });
        });
        if keep {
            self.deleting = None;
        }
        if confirm {
            self.save(cx, Op::Delete { id }, Vec::new());
        }
    }

    /// Asks the registry once typing has stopped.
    fn run_due(&mut self, ui: &Ui, cx: &Cx<'_, '_>) {
        let Some((generation, at)) = self.due else {
            return;
        };
        let now = Instant::now();
        if now < at {
            ui.ctx().request_repaint_after(at - now);
            return;
        }
        self.due = None;
        self.run_search(cx, generation);
    }

    fn run_search(&mut self, cx: &Cx<'_, '_>, generation: u64) {
        if let Some(search) = self.search.start(generation) {
            ask(cx, &self.answers.0, search, move |answer| {
                Told::Searched(generation, answer)
            });
        }
    }

    fn registry(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>) {
        let theme = cx.theme();
        section(ui, theme, "Official registry");
        let mut query = self.search.query.clone();
        let (mut typed, mut enter) = (false, false);
        parts::row(
            ui,
            theme,
            "Search",
            "The work host searches the official MCP registry. Finding a server adds nothing; you review it first.",
            |ui| {
                let id = egui::Id::unique("mcp search");
                let name = "Search the official MCP registry";
                let response = field(
                    ui,
                    theme,
                    id,
                    name,
                    "github, filesystem, …",
                    260.,
                    &mut query,
                    false,
                );
                typed = response.changed();
                enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            },
        );
        if typed {
            let generation = self.search.typed(query);
            self.due = Some((generation, Instant::now() + PAUSE));
            ui.ctx().request_repaint_after(PAUSE);
        }
        if enter {
            self.due = None;
            self.run_search(cx, self.search.generation());
        }
        if let Some(hint) = self.search.hint() {
            parts::card_note(ui, theme, &hint);
        }
        if self.search.phase == Phase::Loading {
            parts::card_note(ui, theme, "Searching…");
        }
        if let Some(text) = &self.search.error {
            parts::card_failed(ui, theme, text);
        }
        if self.search.found_nothing() {
            parts::card_note(ui, theme, "Nothing found for this search.");
        }
        let mut open: Open = None;
        for candidate in &self.search.results {
            ui.push_id((&candidate.name, &candidate.version), |ui| {
                Self::candidate(ui, theme, candidate, &mut open);
            });
        }
        if self.search.next.is_some() {
            let loading = self.search.phase == Phase::LoadingMore;
            let label = if loading { "Loading…" } else { "Load more" };
            parts::card_item_compact(ui, theme, |ui| {
                if button(ui, theme, Weight::Plain, label, !loading)
                    && let Some((generation, more)) = self.search.more()
                {
                    ask(cx, &self.answers.0, more, move |answer| {
                        Told::Searched(generation, answer)
                    });
                }
            });
        }
        if let Some(form) = open {
            self.open_form(ui, form);
        }
    }

    fn candidate(ui: &mut Ui, theme: &Theme, candidate: &McpCandidate, open: &mut Open) {
        let title = candidate.title.as_deref().filter(|t| !t.is_empty());
        let title = title.unwrap_or(&candidate.name);
        parts::card_item(ui, theme, |ui| {
            let head = format!("{title} · {}", candidate.version);
            ui.label(RichText::new(head).font(crate::theme::bold(13.)));
            if title != candidate.name {
                note(ui, theme, &candidate.name);
            }
            if !candidate.description.is_empty() {
                note(ui, theme, &candidate.description);
            }
            if let Some(url) = &candidate.repository {
                note(ui, theme, url);
                if url.starts_with("https://")
                    && button(ui, theme, Weight::Plain, "Open repository", true)
                {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            }
        });
        for (at, option) in candidate.options.iter().enumerate() {
            let mut says = vec![option.target.clone()];
            says.extend(fields_text(&option.fields));
            if let Some(why) = &option.unsupported {
                says.push(format!("Cannot be added: {why}"));
            }
            ui.push_id(at, |ui| {
                parts::row(ui, theme, &option_label(option), &says.join("\n"), |ui| {
                    let draft = option.draft.as_ref();
                    if button(ui, theme, Weight::Plain, "Add", draft.is_some())
                        && let Some(draft) = draft
                    {
                        *open = Some(Form::from_draft(draft));
                    }
                });
            });
        }
    }

    fn others(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>) {
        let theme = cx.theme();
        section(ui, theme, "Found on this machine");
        let scanning = matches!(self.scan, Scan::Scanning);
        let label = match self.scan {
            Scan::Scanning => "Scanning…",
            Scan::Idle => "Scan",
            _ => "Scan again",
        };
        let mut scan = false;
        parts::row(
            ui,
            theme,
            "Servers your other tools have",
            "Looks in the files of Claude Code, Codex, Cursor, OpenCode and Antigravity on the work machine. Nothing is changed in them, and no value is read: only names.",
            |ui| scan = button(ui, theme, Weight::Plain, label, !scanning),
        );
        if scan {
            self.scan = Scan::Scanning;
            ask(cx, &self.answers.0, Ask::DiscoverMcpServers, Told::Scanned);
        }
        let mut open: Open = None;
        match &self.scan {
            Scan::Idle | Scan::Scanning => {}
            Scan::Failed(text) => parts::card_failed(ui, theme, &format!("Could not look: {text}")),
            Scan::Done {
                found,
                problems,
                truncated,
            } => {
                if found.is_empty() && problems.is_empty() {
                    parts::card_note(ui, theme, "No servers found.");
                }
                for group in found::groups(found, problems) {
                    parts::subsection(ui, theme, &group.label, Some(group.path));
                    if let Some(problem) = group.problem {
                        parts::card_failed(ui, theme, &format!("Could not be read: {problem}"));
                    }
                    for server in &group.servers {
                        let mut name = server.name.clone();
                        if let Some(on) = server.enabled {
                            name += if on { " · on there" } else { " · off there" };
                        }
                        if server.kept {
                            name += " · already in Tsumugi";
                        }
                        let mut says = target_text(&server.target).to_owned();
                        if !server.entries.is_empty() {
                            says += &format!("\nNames: {}", server.entries.join(", "));
                        }
                        ui.push_id((group.path, &server.name), |ui| {
                            parts::row(ui, theme, &name, &says, |ui| {
                                if button(ui, theme, Weight::Plain, "Use as a template", true) {
                                    open = Some(Form::from_found(server));
                                }
                            });
                        });
                    }
                }
                if *truncated {
                    parts::card_note(
                        ui,
                        theme,
                        "More places were known than were looked in, so this list may be missing some.",
                    );
                }
            }
        }
        if let Some(form) = open {
            self.open_form(ui, form);
        }
    }
}
