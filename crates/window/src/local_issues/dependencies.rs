//! What an issue follows and what follows it, in its details: the dependency
//! tree, opened a level at a time, and the edit of the issues it directly
//! follows. What is a row, a candidate or a verdict is decided in
//! `tsumugi_core::predecessors`; this draws it.
use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_core::predecessors::{self, Draft, Row, Side, Verdict};
use tsumugi_model::{EnvironmentId, LocalIssue};

use crate::bridge::AppCtx;
use crate::components::Button;

/// How many candidates the picker lists at once; the search narrows them.
const CANDIDATES_SHOWN: usize = 8;

/// The issues of the environment, as the work host holds them now.
fn issues_of(app: AppCtx, environment: &EnvironmentId) -> Vec<LocalIssue> {
    app.hosts
        .read()
        .work(environment)
        .map(|work| work.tree.local_issues.clone())
        .unwrap_or_default()
}

/// How an issue is named in a row: its number, else its title alone.
fn tag(number: u64) -> String {
    if number == 0 {
        String::new()
    } else {
        format!("#{number}")
    }
}

/// An issue of `all` named for a line, or the id of one that is gone.
fn name(all: &[LocalIssue], id: &str) -> String {
    all.iter().find(|issue| issue.id == id).map_or_else(
        || id.to_string(),
        |issue| format!("{} {}", tag(issue.number), issue.title),
    )
}

/// The tree of an issue and the way into the edit.
#[component]
pub(super) fn Dependencies(environment: EnvironmentId, issue: LocalIssue) -> Element {
    let app = use_context::<AppCtx>();
    let mut editing = use_signal(|| false);
    let can_edit = predecessors::can_edit(&app.hosts.read(), &environment);
    let editing_now = editing() && can_edit;
    rsx! {
        div { class: "dependencies",
            div { class: "dependencies-head",
                h4 { class: "dependencies-title", "Dependencies" }
                if !can_edit {
                    span { class: "adding-note", "The work machine needs an update to edit what an issue follows" }
                } else if !editing_now {
                    Button { onclick: move |_| editing.set(true), "Edit" }
                }
            }
            if editing_now {
                PredecessorEditor { environment: environment.clone(), issue: issue.clone(), onclose: move |_| editing.set(false) }
            }
            TreeSection { environment: environment.clone(), issue: issue.id.clone(), side: Side::Before, navigate: !editing_now }
            TreeSection { environment: environment.clone(), issue: issue.id.clone(), side: Side::After, navigate: !editing_now }
        }
    }
}

/// One side of the tree under its heading, opened on demand.
#[component]
fn TreeSection(environment: EnvironmentId, issue: String, side: Side, navigate: bool) -> Element {
    let app = use_context::<AppCtx>();
    let mut open = use_signal(|| false);
    let (label, none) = match side {
        Side::Before => ("Follows", "It follows no issue."),
        Side::After => ("Followed by", "No issue follows it."),
    };
    let path = vec![issue.clone()];
    let count = predecessors::rows(&issues_of(app, &environment), &issue, side, &path).len();
    rsx! {
        div { class: "dependency-section",
            button {
                r#type: "button", class: "dependency-toggle dependency-section-head",
                aria_expanded: "{open()}",
                onclick: move |_| open.set(!open()),
                span { class: "dependency-caret", if open() { "▾" } else { "▸" } }
                "{label} ({count})"
            }
            if open() {
                if count == 0 {
                    p { class: "adding-note", "{none}" }
                } else {
                    TreeRows { environment, parent: issue, side, path, navigate }
                }
            }
        }
    }
}

/// The rows on `side` of `parent`, each opening to its own.
#[component]
fn TreeRows(
    environment: EnvironmentId,
    parent: String,
    side: Side,
    path: Vec<String>,
    navigate: bool,
) -> Element {
    let app = use_context::<AppCtx>();
    let rows = predecessors::rows(&issues_of(app, &environment), &parent, side, &path);
    rsx! {
        div { class: "dependency-rows",
            for row in rows {
                TreeRow { key: "{row.id}", environment: environment.clone(), row, side, path: path.clone(), navigate }
            }
        }
    }
}

#[component]
fn TreeRow(
    environment: EnvironmentId,
    row: Row,
    side: Side,
    /// The ids down to the issue this row hangs from.
    path: Vec<String>,
    navigate: bool,
) -> Element {
    let app = use_context::<AppCtx>();
    let mut open = use_signal(|| false);
    let tone = row.tone.class();
    let expandable = row.more > 0 && !row.repeated;
    let holding = match side {
        Side::Before => "holds it back",
        Side::After => "held back by it",
    };
    let number = tag(row.number);
    let mut below = path.clone();
    below.push(row.id.clone());
    let id = row.id.clone();
    let visit_environment = environment.clone();
    rsx! {
        div { class: "dependency-row",
            div { class: "dependency-line",
                if expandable {
                    button {
                        r#type: "button", class: "dependency-toggle", aria_expanded: "{open()}",
                        aria_label: if open() { "Hide what hangs from it" } else { "Show what hangs from it" },
                        onclick: move |_| open.set(!open()),
                        if open() { "▾" } else { "▸" }
                    }
                } else {
                    span { class: "dependency-toggle placeholder" }
                }
                if navigate {
                    button {
                        r#type: "button", class: "dependency-link", title: "Open the details of this issue",
                        onclick: move |_| app.dispatch(Msg::LocalIssueVisit(visit_environment.clone(), id.clone())),
                        span { class: "issue-number", "{number}" }
                        span { class: "local-issue-title", "{row.title}" }
                    }
                } else {
                    span { class: "dependency-link",
                        span { class: "issue-number", "{number}" }
                        span { class: "local-issue-title", "{row.title}" }
                    }
                }
                span { class: "local-issue-state {tone}", "{row.standing}" }
                if row.blocking {
                    span { class: "dependency-blocking", title: "{holding}", "{holding}" }
                }
                if row.repeated {
                    span { class: "adding-note", "shown above" }
                }
            }
            if open() && expandable {
                div { class: "dependency-children",
                    TreeRows { environment, parent: row.id.clone(), side, path: below, navigate }
                }
            }
        }
    }
}

/// The edit of the issues an issue directly follows: the list as a draft, a
/// picker for more, and a confirmation of what changes before it is saved.
#[component]
fn PredecessorEditor(
    environment: EnvironmentId,
    /// The issue as the work host holds it now, which the draft is compared
    /// with.
    issue: LocalIssue,
    onclose: EventHandler<()>,
) -> Element {
    let app = use_context::<AppCtx>();
    let mut draft = use_signal(|| Draft::of(&issue));
    let mut query = use_signal(String::new);
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut refusal = use_signal(|| None::<String>);
    let mut refused_stale = use_signal(|| false);
    let all = issues_of(app, &environment);
    let held = draft();
    let changes = held.changes();
    let stale = held.is_stale(&issue) || refused_stale();
    let found = predecessors::candidates(&all, &issue.id, held.current(), &query());
    let hidden_count = found.len().saturating_sub(CANDIDATES_SHOWN);
    let save = {
        let environment = environment.clone();
        move |_| {
            if busy() {
                return;
            }
            let Some(ask) = draft.peek().ask() else {
                return;
            };
            busy.set(true);
            refusal.set(None);
            let answer = app.ask_in(&environment, ask);
            spawn(async move {
                let verdict = predecessors::verdict(answer.await);
                busy.set(false);
                match verdict {
                    Verdict::Saved => onclose.call(()),
                    // Nothing was saved: the draft stays for another try.
                    Verdict::Refused { text, stale } => {
                        refusal.set(Some(text));
                        refused_stale.set(stale);
                        confirming.set(false);
                    }
                }
            });
        }
    };
    let latest = issue.clone();
    rsx! {
        div { class: "predecessor-editor",
            p { class: "adding-note", "Saving does not start work. A queued issue may start once what it waits for is done or closed." }
            if stale {
                div { class: "adding-error", role: "status",
                    "What this issue follows was changed elsewhere."
                    Button { disabled: busy(), onclick: move |_| {
                        draft.write().reload(&latest);
                        refusal.set(None);
                        refused_stale.set(false);
                        confirming.set(false);
                    }, "Load the latest" }
                }
            }
            if let Some(text) = refusal() { p { class: "adding-error", role: "alert", "{text}" } }
            if confirming() {
                div { class: "predecessor-summary",
                    if changes.cleared {
                        p { "It will follow no issue." }
                    }
                    for id in changes.added.clone() {
                        div { key: "add-{id}", class: "predecessor-change added", "Follow {name(&all, &id)}" }
                    }
                    for id in changes.removed.clone() {
                        div { key: "remove-{id}", class: "predecessor-change removed", "Stop following {name(&all, &id)}" }
                    }
                }
                div { class: "local-issue-actions",
                    Button { disabled: busy(), onclick: move |_| confirming.set(false), "Back" }
                    Button { kind: "primary", disabled: busy() || stale || !changes.any(), onclick: save,
                        if busy() { "Saving…" } else { "Save" }
                    }
                }
            } else {
                div { class: "predecessor-chosen",
                    if held.current().is_empty() { p { class: "adding-note", "It follows no issue." } }
                    for id in held.current().to_vec() {
                        div { key: "{id}", class: "predecessor-chip",
                            span { class: "local-issue-title", "{name(&all, &id)}" }
                            button {
                                r#type: "button", class: "icon-button", title: "Stop following this issue", aria_label: "Stop following this issue",
                                disabled: busy(),
                                onclick: {
                                    let id = id.clone();
                                    move |_| draft.write().remove(&id)
                                },
                                "×"
                            }
                        }
                    }
                }
                input {
                    class: "adding-input", placeholder: "Add an issue by number or title", aria_label: "Search the issues to follow",
                    value: "{query}", disabled: busy(),
                    onkeydown: |e: Event<KeyboardData>| e.stop_propagation(),
                    oninput: move |e| query.set(e.value()),
                }
                div { class: "predecessor-candidates",
                    if found.is_empty() { p { class: "adding-note", "No issue to add." } }
                    for candidate in found.iter().take(CANDIDATES_SHOWN) {
                        button {
                            key: "{candidate.id}", r#type: "button", class: "dependency-link predecessor-candidate",
                            disabled: busy(),
                            onclick: {
                                let id = candidate.id.clone();
                                move |_| draft.write().add(&id)
                            },
                            span { class: "issue-number", "{tag(candidate.number)}" }
                            span { class: "local-issue-title", "{candidate.title}" }
                            span { class: "local-issue-state {tsumugi_core::tone::local_issue(candidate).class()}", "{candidate.standing()}" }
                        }
                    }
                    if hidden_count > 0 { p { class: "adding-note", "{hidden_count} more; search to narrow them." } }
                }
                div { class: "local-issue-actions",
                    Button { disabled: busy() || held.current().is_empty(), onclick: move |_| draft.write().clear(), "Clear all" }
                    Button { disabled: busy(), onclick: move |_| onclose.call(()), "Cancel" }
                    Button { kind: "primary", disabled: busy() || stale || !changes.any(), onclick: move |_| confirming.set(true), "Review" }
                }
            }
        }
    }
}
