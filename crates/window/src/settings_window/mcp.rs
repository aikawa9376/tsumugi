//! The MCP servers page: the servers the work host keeps for every new
//! session, the official registry to find more, and what the user's other
//! tools already have.
//!
//! What it decides lives in the modules beside it and is tested there; this
//! holds the state they work on and carries the asks out. Every change is a
//! save of the whole list, made at once.

use std::collections::BTreeMap;

use dioxus::prelude::*;
use tsumugi_model::mcp::McpScope;
use tsumugi_protocol::{Answer, Ask, McpProbeStatus, McpReview, McpReviewed, McpServerList};

use crate::components::{Button, ConfirmInline, SettingGroup, SettingsError, Toggle};
use crate::link::Link;
use tsumugi_window_shared::mcp::{form, found, ops, search};

mod discover;
mod edit;
mod oauth;
pub(super) use ops::oauth as oauth_supported;
pub(super) use ops::scopes_supported;
mod registry;

pub(super) use ops::{Gate, gate};

use form::Form;
use ops::{Op, Saved, Standing};
use search::Search;

/// A save that waits for the user to have seen what it asks them to confirm.
#[derive(Debug, Clone, PartialEq)]
struct Pending {
    op: Op,
    reviews: Vec<McpReview>,
}

#[derive(Debug, Clone, PartialEq)]
enum Probe {
    Checking,
    Done(Result<McpProbeStatus, String>),
}

/// What the work host found wrong, by entry and for the list.
#[derive(Debug, Clone, Default, PartialEq)]
struct Problems {
    by_entry: BTreeMap<String, Vec<String>>,
    of_list: Vec<String>,
}

/// The servers other tools have, once asked for.
#[derive(Debug, Clone, PartialEq)]
enum Scan {
    Idle,
    Scanning,
    Done {
        found: Vec<tsumugi_protocol::DiscoveredMcpServer>,
        problems: Vec<tsumugi_protocol::McpDiscoveryProblem>,
        truncated: bool,
    },
    Failed(String),
}

/// Everything the page holds, which its parts share.
#[derive(Clone, Copy)]
struct State {
    oauth: bool,
    /// Whether the host keeps a server's scope.
    scopes: bool,
    auth: Signal<BTreeMap<String, tsumugi_protocol::McpOAuthStatus>>,
    login: Signal<Option<String>>,
    setup: Signal<bool>,
    link: Signal<Link>,
    list: Signal<Option<McpServerList>>,
    load_error: Signal<Option<String>>,
    form: Signal<Option<Form>>,
    /// A save of the form was tried, so its hints are no longer hints.
    attempted: Signal<bool>,
    pending: Signal<Option<Pending>>,
    notice: Signal<Option<String>>,
    error: Signal<Option<String>>,
    problems: Signal<Problems>,
    probes: Signal<BTreeMap<String, Probe>>,
    deleting: Signal<Option<String>>,
    busy: Signal<bool>,
    /// Counts the answers to saves, so that a row is drawn again whatever it
    /// was left showing.
    epoch: Signal<u32>,
    search: Signal<Search>,
    scan: Signal<Scan>,
}

fn scroll_to_top() {
    document::eval("document.querySelector('.settings-pane')?.scrollTo(0, 0);");
}

impl State {
    fn new(link: Link, oauth: bool, scopes: bool) -> Self {
        Self {
            link: Signal::new(link),
            oauth,
            scopes,
            auth: Signal::new(BTreeMap::new()),
            login: Signal::new(None),
            setup: Signal::new(false),
            list: Signal::new(None),
            load_error: Signal::new(None),
            form: Signal::new(None),
            attempted: Signal::new(false),
            pending: Signal::new(None),
            notice: Signal::new(None),
            error: Signal::new(None),
            problems: Signal::new(Problems::default()),
            probes: Signal::new(BTreeMap::new()),
            deleting: Signal::new(None),
            busy: Signal::new(false),
            epoch: Signal::new(0),
            search: Signal::new(Search::new()),
            scan: Signal::new(Scan::Idle),
        }
    }

    fn ask(self, ask: Ask) -> impl std::future::Future<Output = Answer> + use<> {
        self.link.peek().ask(ask)
    }

    /// Read the list from the work host.
    fn reload(mut self) {
        let answer = self.ask(Ask::ReadMcpServers);
        spawn(async move {
            match answer.await {
                Answer::McpServers(list) => {
                    self.load_error.set(None);
                    self.take(*list);
                }
                other => self.load_error.set(Some(crate::link::refusal(other))),
            }
        });
    }

    /// Take `list` as the list now, and the form as it stands against it.
    fn take(mut self, list: McpServerList) {
        let rebased = self.form.peek().clone().map(|form| form.rebased(&list));
        for view in &list.servers {
            if matches!(
                view.server.transport,
                tsumugi_model::mcp::McpTransport::Remote { .. }
            ) {
                self.auth_status(view.server.id.clone());
            }
        }
        self.list.set(Some(list));
        if rebased.is_some() {
            self.form.set(rebased);
        }
    }

    fn open_form(mut self, form: Form) {
        self.setup.set(false);
        self.login.set(None);
        self.form.set(Some(form));
        self.attempted.set(false);
        self.pending.set(None);
        self.deleting.set(None);
        self.notice.set(None);
        self.error.set(None);
        self.problems.set(Problems::default());
        scroll_to_top();
    }

    /// Save the list after `op`, with what the user confirmed.
    fn save(mut self, op: Op, reviewed: Vec<McpReviewed>) {
        let Some(list) = self.list.peek().clone() else {
            return;
        };
        if *self.busy.peek() {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        let answer = self.ask(ops::save_ask(&list, &op, reviewed));
        spawn(async move {
            let outcome = ops::saved(answer.await);
            self.settled(op, outcome);
        });
    }

    /// What an answer to a save of `op` does to the page.
    fn settled(mut self, op: Op, outcome: Saved) {
        self.busy.set(false);
        let epoch = *self.epoch.peek() + 1;
        self.epoch.set(epoch);
        self.pending.set(None);
        match outcome {
            Saved::Done(list) => {
                self.notice.set(None);
                self.problems.set(Problems::default());
                self.deleting.set(None);
                // What they found is of the servers as they were.
                self.probes.write().clear();
                if let Op::Upsert(edit) = op {
                    if self.oauth
                        && *self.setup.peek()
                        && edit.server.enabled
                        && matches!(
                            edit.server.transport,
                            tsumugi_model::mcp::McpTransport::Remote { .. }
                        )
                    {
                        self.auth.write().remove(&edit.server.id);
                        self.login.set(Some(edit.server.id));
                        scroll_to_top();
                    }
                    self.form.set(None);
                    self.attempted.set(false);
                }
                self.take(list);
            }
            Saved::Review { reviews, current } => {
                self.take(current);
                self.pending.set(Some(Pending { op, reviews }));
                scroll_to_top();
            }
            Saved::Stale(current) => {
                let was_kept = self.form.peek().as_ref().is_some_and(|form| !form.is_new);
                self.take(current);
                let gone = was_kept && self.form.peek().as_ref().is_some_and(|form| form.is_new);
                self.notice.set(Some(
                    if gone {
                        "The list was changed elsewhere, so it was read again and nothing was saved. The server you are editing is gone from it: saving the form adds it again."
                    } else {
                        "The list was changed elsewhere, so it was read again and nothing was saved. Look at it and make the change again."
                    }
                    .to_owned(),
                ));
            }
            Saved::Invalid {
                problems,
                about_list,
                current,
            } => {
                self.take(current);
                self.problems.set(Problems {
                    by_entry: problems,
                    of_list: about_list,
                });
                self.notice.set(None);
            }
            Saved::Failed(text) => self.error.set(Some(text)),
        }
    }

    /// Ask whether the server of `id` answers.
    fn check(mut self, id: String) {
        self.probes.write().insert(id.clone(), Probe::Checking);
        let answer = self.ask(Ask::ProbeMcpServer { id: id.clone() });
        spawn(async move {
            let result = ops::probed(answer.await);
            self.probes.write().insert(id, Probe::Done(result));
        });
    }

    /// Ask for the first page of the query of `generation`, if it is still
    /// the query.
    fn run_search(mut self, generation: u64) {
        let Some(ask) = self.search.write().start(generation) else {
            return;
        };
        let answer = self.ask(ask);
        spawn(async move {
            let answer = answer.await;
            self.search.write().arrived(generation, answer);
        });
    }

    fn more_results(mut self) {
        let Some((generation, ask)) = self.search.write().more() else {
            return;
        };
        let answer = self.ask(ask);
        spawn(async move {
            let answer = answer.await;
            self.search.write().arrived(generation, answer);
        });
    }

    fn scan_others(mut self) {
        if matches!(*self.scan.peek(), Scan::Scanning) {
            return;
        }
        self.scan.set(Scan::Scanning);
        let answer = self.ask(Ask::DiscoverMcpServers);
        spawn(async move {
            self.scan.set(match answer.await {
                Answer::McpDiscovered {
                    found,
                    problems,
                    truncated,
                } => Scan::Done {
                    found,
                    problems,
                    truncated,
                },
                other => Scan::Failed(crate::link::refusal(other)),
            });
        });
    }
}

/// The page, or why it cannot be used now.
#[component]
pub(super) fn McpPane(gate: Gate, oauth: bool, scopes: bool) -> Element {
    match gate {
        Gate::Ready => rsx! { Ready {key:"{oauth}{scopes}",oauth, scopes} },
        Gate::Offline => rsx! {
            SettingGroup {
                div { class: "settings-row",
                    "The work machine cannot be reached. Its MCP servers are kept on it: they show here, and can be changed, once it is connected again."
                }
            }
        },
        Gate::Waiting => rsx! {
            SettingGroup { div { class: "settings-row", role: "status", "Waiting for the work host…" } }
        },
        Gate::TooOld => rsx! {
            SettingGroup {
                div { class: "settings-row",
                    "This work host is too old to keep MCP servers. Update Tsumugi on the work machine and connect again; it needs protocol version 64."
                }
            }
        },
    }
}

#[component]
fn Ready(oauth: bool, scopes: bool) -> Element {
    let link = use_context::<Link>();
    let state = use_hook(|| {
        let state = State::new(link, oauth, scopes);
        provide_context(state);
        state
    });
    use_hook(|| state.reload());
    let given = state
        .list
        .read()
        .as_ref()
        .map(|list| list.agents.clone())
        .unwrap_or_default();
    rsx! {
        p { class: "settings-agent-note",
            if state.list.read().is_some() {
                "{ops::agents_note(&given)} Running sessions keep what they started with."
            } else {
                "Servers kept here are given to new sessions of the agents that take MCP servers."
            }
        }
        p { class: "settings-agent-note",
            "Everything on this page is saved at once on the work machine, not with the other settings. The Google and Slack connectors of a bot are separate: set them up in the bot's sheet."
        }
        Notices {}
        Review {}
        if let Some(id) = (state.login)() {
            if let Some(initial) = state.auth.read().get(&id).cloned() {
                oauth::Panel { key: "{id}", id: id.clone(), initial }
            }
        }
        edit::FormPanel {}
        Servers {}
        registry::Registry {}
        discover::Others {}
    }
}

/// What came of the last thing done, said once at the top.
#[component]
fn Notices() -> Element {
    let state = use_context::<State>();
    rsx! {
        if let Some(text) = (state.notice)() {
            p { class: "settings-notice", role: "status", "{text}" }
        }
        if let Some(text) = (state.error)() {
            SettingsError { "Could not save: {text}" }
        }
        for text in state.problems.read().of_list.clone() {
            SettingsError { key: "{text}", "{text}" }
        }
    }
}

/// What the work host asks the user to confirm before it lets a server run.
#[component]
fn Review() -> Element {
    let state = use_context::<State>();
    let Some(pending) = (state.pending)() else {
        return rsx! {};
    };
    let many = pending.reviews.len() > 1;
    let reviewed = ops::reviewed_by(&pending.reviews);
    let op = pending.op.clone();
    rsx! {
        ConfirmInline {
            question: if many { "Confirm what these servers run?" } else { "Confirm what this server runs?" },
            confirm: "Confirm and save",
            keep: "Cancel",
            busy: (state.busy)(),
            onconfirm: move |()| state.save(op.clone(), reviewed.clone()),
            onkeep: move |()| {
                let mut pending = state.pending;
                pending.set(None);
            },
            p { class: "settings-agent-note",
                "An agent starts it with your permissions on the work machine. Nothing is saved until you confirm; a change to any of this asks again."
            }
            for review in pending.reviews.iter() {
                ReviewEntry { key: "{review.id}", text: ops::review_text(review) }
            }
        }
    }
}

#[component]
fn ReviewEntry(text: ops::ReviewText) -> Element {
    rsx! {
        div { class: "mcp-review",
            p { class: "settings-confirm-head",
                "{text.name}"
                if text.is_new {
                    span { class: "login-standing out", "new" }
                }
            }
            p { class: "mcp-review-line", span { class: "mcp-review-key", "From" } "{text.provider}" }
            p { class: "mcp-review-line",
                span { class: "mcp-review-key", "{text.target_label}" }
                code { "{text.target}" }
            }
            if !text.entries.is_empty() {
                ul { class: "mcp-review-entries",
                    for entry in text.entries.iter() {
                        li { key: "{entry}", code { "{entry}" } }
                    }
                }
            }
            if let Some(kept) = text.kept {
                p { class: "mcp-review-line mcp-review-kept", "{kept}" }
            }
        }
    }
}

/// The registered servers.
#[component]
fn Servers() -> Element {
    let state = use_context::<State>();
    let list = state.list.read().clone();
    let epoch = (state.epoch)();
    rsx! {
        SettingGroup { title: "Servers",
            div { class: "settings-row",
                div { class: "settings-row-label",
                    "Registered servers"
                    div { class: "settings-hint", "Added by hand, from the registry or from another tool's." }
                }
                div { class: "settings-row-control",
                    Button { onclick: move |_| state.reload(), "Reload" }
                    Button {
                        kind: "primary",
                        disabled: list.is_none(),
                        onclick: move |_| state.open_form(Form::blank()),
                        "Add server"
                    }
                }
            }
            if let Some(text) = (state.load_error)() {
                div { class: "settings-row", SettingsError { "Could not read the servers: {text}" } }
            }
            match list {
                None => rsx! {
                    if (state.load_error)().is_none() {
                        div { class: "settings-row", role: "status", "Reading the servers…" }
                    }
                },
                Some(list) if list.servers.is_empty() => rsx! {
                    div { class: "settings-row", "None yet. Add one, search the registry below, or look at what your other tools have." }
                },
                Some(list) => rsx! {
                    for view in list.servers {
                        Row { key: "{view.server.id}-{epoch}", view }
                    }
                },
            }
        }
    }
}

#[component]
fn Row(view: tsumugi_protocol::McpServerView) -> Element {
    let state = use_context::<State>();
    let standing = ops::standing(&view);
    let id = view.server.id.clone();
    let probe = state.probes.read().get(&id).cloned();
    let checking = matches!(probe, Some(Probe::Checking));
    let problems = state
        .problems
        .read()
        .by_entry
        .get(&id)
        .cloned()
        .unwrap_or_default();
    let busy = (state.busy)();
    let summary = ops::summary(&view.server.transport);
    let limited = if view.server.agents.is_empty() {
        String::new()
    } else {
        let names: Vec<&str> = view.server.agents.iter().map(|a| a.label()).collect();
        format!(" · only {}", names.join(", "))
    };
    let selected = if view.server.scope() == McpScope::Bots {
        " · Selected bots only"
    } else {
        ""
    };
    let chip = match standing {
        Standing::Off => "login-standing",
        Standing::On => "login-standing in",
        Standing::Waiting => "login-standing out",
    };
    let deleting = (state.deleting)().as_deref() == Some(id.as_str());
    rsx! {
        div { class: "mcp-entry",
            div { class: "settings-row",
                div { class: "settings-row-label",
                    div { class: "mcp-name",
                        "{view.server.name}"
                        span { class: chip, "{standing.text()}" }
                    }
                    div { class: "settings-hint mcp-target", "{summary}" }
                    div { class: "settings-hint", "{ops::origin_text(&view.server.origin)}{limited}{selected}" }
                }
                div { class: "settings-row-control",
                    Toggle {
                        checked: standing != Standing::Off,
                        disabled: busy,
                        label: "Turn {view.server.name} on or off",
                        onchange: {
                            let id = id.clone();
                            move |enabled| state.save(Op::Switch { id: id.clone(), enabled }, vec![])
                        },
                    }
                    if standing == Standing::Waiting {
                        Button {
                            disabled: busy,
                            title: "Review what it runs, to let it start",
                            onclick: move |_| state.save(Op::Confirm, vec![]),
                            "Confirm"
                        }
                    }
                    Button {
                        disabled: standing != Standing::On || checking,
                        title: "Ask the work host whether it answers; only a server that is on and confirmed can be checked",
                        onclick: {
                            let id = id.clone();
                            move |_| state.check(id.clone())
                        },
                        if checking { "Checking…" } else { "Check" }
                    }
                    Button {
                        disabled: busy,
                        onclick: {
                            let view = view.clone();
                            move |_| state.open_form(Form::of(&view))
                        },
                        "Edit"
                    }
                    Button {
                        kind: "danger",
                        disabled: busy,
                        onclick: {
                            let id = id.clone();
                            move |_| {
                                let mut deleting = state.deleting;
                                deleting.set(Some(id.clone()));
                            }
                        },
                        "Delete"
                    }
                }
            }
            if let Some(Probe::Done(result)) = probe {
                {probe_line(result)}
            }
            if matches!(view.server.transport, tsumugi_model::mcp::McpTransport::Remote { .. }) {
                oauth::Controls { id: id.clone(), enabled: standing == Standing::On }
            }
            for problem in problems {
                p { key: "{problem}", class: "settings-error mcp-problem", "{problem}" }
            }
            if deleting {
                ConfirmInline {
                    question: "Delete {view.server.name}?",
                    confirm: "Delete server",
                    busy,
                    onconfirm: {
                        let id = id.clone();
                        move |()| state.save(Op::Delete { id: id.clone() }, vec![])
                    },
                    onkeep: move |()| {
                        let mut deleting = state.deleting;
                        deleting.set(None);
                    },
                    p { class: "settings-agent-note",
                        "New sessions stop being given it, and the secrets held for it are removed. Sessions that already run keep it until they end."
                    }
                }
            }
        }
    }
}

fn probe_line(result: Result<McpProbeStatus, String>) -> Element {
    match result {
        Ok(status) => {
            let (tone, text) = ops::probe_text(&status);
            let class = match tone {
                ops::Tone::Good => "mcp-probe good",
                ops::Tone::Warn => "mcp-probe warn",
                ops::Tone::Bad => "mcp-probe bad",
            };
            rsx! { p { class, role: "status", "{text}" } }
        }
        Err(text) => {
            rsx! { p { class: "mcp-probe bad", role: "status", "Could not check: {text}" } }
        }
    }
}
