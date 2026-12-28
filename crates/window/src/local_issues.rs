//! The environment's issue queue and the request to put on it.
use dioxus::prelude::*;
use tsumugi_core::attach::{Input, with_references};
use tsumugi_core::msg::Msg;
use tsumugi_core::settings::{Discretion, Settings, Tier};
use tsumugi_core::tree::Place;
use tsumugi_model::{
    EnvironmentId, LocalIssue, LocalIssueState, NewLocalIssue, Priority, SessionId,
    markdown_issue_references,
};
use tsumugi_protocol::{Answer, Ask};

use crate::bridge::AppCtx;
use crate::components::{Button, Dialog, Hue};
use crate::icons::{Icon, IconView};

mod attempts;
mod dependencies;

pub(crate) fn show_reference(app: AppCtx, environment: &EnvironmentId, number: u64) {
    let id = app.hosts.read().work(environment).and_then(|work| {
        work.tree
            .local_issues
            .iter()
            .find(|issue| number != 0 && issue.number == number)
            .map(|issue| issue.id.clone())
    });
    if let Some(id) = id {
        app.dispatch(Msg::LocalIssueShow(environment.clone(), id));
    }
}

#[component]
fn IssueRequest(environment: EnvironmentId, body: String) -> Element {
    let app = use_context::<AppCtx>();
    let references = use_memo(use_reactive((&body,), |(body,)| {
        markdown_issue_references(&body)
    }));
    let shown = references();
    let hosts = app.hosts.read();
    let mut parts = Vec::new();
    let mut start = 0;
    if let Some(work) = hosts.work(&environment) {
        for (range, number) in shown {
            if work
                .tree
                .local_issues
                .iter()
                .any(|issue| issue.number == number)
            {
                parts.push((&body[start..range.start], &body[range.clone()], number));
                start = range.end;
            }
        }
    }
    rsx! {
        p { class: "local-issue-request",
            for (before, label, number) in parts {
                "{before}"
                a {
                    href: "#local-issue-{number}",
                    class: "local-issue-reference",
                    onclick: {
                        let environment = environment.clone();
                        move |event| {
                            event.prevent_default();
                            show_reference(app, &environment, number);
                        }
                    },
                    "{label}"
                }
            }
            {&body[start..]}
        }
    }
}

#[component]
pub(crate) fn StartIssue(environment: tsumugi_model::EnvironmentId, issue: LocalIssue) -> Element {
    if !matches!(
        issue.state,
        LocalIssueState::Open | LocalIssueState::Failed | LocalIssueState::Cancelled
    ) {
        return rsx! {};
    }
    let app = use_context::<AppCtx>();
    rsx! { button { r#type: "button", class: "icon-button local-issue-action", title: "Start local issue", aria_label: "Start local issue",
    onmousedown: move |e| e.prevent_default(), onclick: move |e| { e.stop_propagation(); app.dispatch(Msg::LocalIssueShow(environment.clone(), issue.id.clone())); }, "▸" } }
}

#[component]
pub(crate) fn HideIssue(environment: tsumugi_model::EnvironmentId, issue: LocalIssue) -> Element {
    if !issue.state.can_hide() {
        return rsx! {};
    }
    rsx! {
        IssueAction { environment, ask: Ask::HideLocalIssue { id: issue.id, hidden: true }, title: "Take the issue off the list",
            IconView { icon: Icon::X, size: 12 }
        }
    }
}

#[component]
fn IssueAction(
    environment: tsumugi_model::EnvironmentId,
    ask: Ask,
    title: String,
    children: Element,
) -> Element {
    let app = use_context::<AppCtx>();
    let mut busy = use_signal(|| false);
    rsx! {
        button {
            r#type: "button", class: "icon-button local-issue-action",
            title: title.clone(), aria_label: title, disabled: busy(),
            onmousedown: move |event| event.prevent_default(),
            onclick: move |event| {
                event.stop_propagation();
                if busy() { return; }
                busy.set(true);
                let answer = app.ask_in(&environment, ask.clone());
                spawn(async move {
                    match answer.await {
                        Answer::Done => {},
                        Answer::Failed { text } | Answer::Unconfirmed { text } => app.dispatch(Msg::Notice(text)),
                        _ => app.dispatch(Msg::Notice("The work host did not confirm the issue change".into())),
                    }
                    busy.set(false);
                });
            }, {children}
        }
    }
}

#[component]
pub(crate) fn LocalIssues() -> Element {
    let app = use_context::<AppCtx>();
    let sheet = app.overlays.read().local_issues.clone();
    rsx! {
        if let Some(sheet) = sheet {
            IssueSheet { key: "{sheet.place.environment}:{sheet.place.worktree.display()}:{sheet.selected:?}:{sheet.leader}", place: sheet.place, selected: sheet.selected, leader: sheet.leader, attached: sheet.attached }
        }
    }
}

#[component]
fn IssueSheet(
    place: Place,
    selected: Option<String>,
    leader: bool,
    attached: Vec<std::path::PathBuf>,
) -> Element {
    let app = use_context::<AppCtx>();
    // What was left unsent when the sheet was last put away comes back.
    let kept = app.overlays.peek().drafts.issue().clone();
    let mut id = use_signal(|| {
        kept.id
            .clone()
            .unwrap_or_else(|| SessionId::new().to_string())
    });
    let mut dir = use_signal(|| place.worktree.to_string_lossy().into_owned());
    let mut title = use_signal(|| kept.title.clone());
    let mut body = use_signal(|| kept.body.clone());
    let mut priority = use_signal(Priority::default);
    let keep = move |title: String, body: String| {
        app.dispatch(Msg::IssueDraft {
            id: id(),
            title,
            body,
        });
    };
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let environment = place.environment.clone();
    let cursor = use_signal(|| None::<String>);
    let selection = use_signal(crate::bulk_issues::Selection::default);
    let mut issues = app
        .hosts
        .read()
        .work(&environment)
        .map(|work| work.tree.local_issues.clone())
        .unwrap_or_default();
    // Higher priorities first; the sort keeps the order of saving within one.
    issues.sort_by_key(|issue| issue.priority);
    let list = crate::bulk_issues::SheetList::new(
        &environment,
        cursor.read().clone(),
        &issues,
        selection.read().group(),
    );
    let selection_rows = use_memo(move || {
        let hosts = app.hosts.read();
        let sheet = app.overlays.read();
        sheet.local_issues.as_ref().map(|sheet| {
            let mut issues =
                tsumugi_core::tree::listed_issues(hosts.work(&sheet.place.environment)).to_vec();
            issues.sort_by_key(|issue| issue.priority);
            crate::bulk_issues::SheetList::new(
                &sheet.place.environment,
                cursor.read().clone(),
                &issues,
                selection.read().group(),
            )
        })
    });
    use_effect(move || {
        if let Some(list) = &*selection_rows.read() {
            list.reconcile(selection);
        }
    });
    use_effect(move || {
        if cursor.read().is_some() {
            document::eval(
                "requestAnimationFrame(() => document.querySelector('[data-issue-cursor]')?.scrollIntoView({block: 'nearest'}));",
            );
        }
    });
    let titles_of = |issue: &LocalIssue| -> Vec<String> {
        issue
            .waiting_on(&issues)
            .iter()
            .map(|followed| followed.title.clone())
            .collect()
    };
    let schedules = app
        .hosts
        .read()
        .work(&environment)
        .map(|work| work.tree.schedules.clone())
        .unwrap_or_default();
    let name = app.environment_name(&environment);
    let selected_id = selected.clone();
    let mutate_environment = environment.clone();
    let mutate = EventHandler::new(move |ask: Ask| {
        if busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        let create = matches!(ask, Ask::CreateLocalIssue(_));
        let deleting_selected = matches!(&ask,
            Ask::DeleteLocalIssue { id } | Ask::HideLocalIssue { id, hidden: true }
                if selected_id.as_ref() == Some(id));
        let answer = app.ask_in(&mutate_environment, ask);
        spawn(async move {
            match answer.await {
                Answer::Done => {
                    if deleting_selected {
                        app.dispatch(Msg::LocalIssuesClose);
                    }
                    if create {
                        id.set(SessionId::new().to_string());
                        title.set(String::new());
                        body.set(String::new());
                        priority.set(Priority::default());
                        keep(String::new(), String::new());
                        app.dispatch(Msg::AttachClear(Input::LocalIssue));
                    }
                }
                Answer::Failed { text } | Answer::Unconfirmed { text } => error.set(Some(text)),
                _ => error.set(Some(
                    "The work host did not confirm the issue change".into(),
                )),
            }
            busy.set(false);
        });
    });
    let close = move || app.dispatch(Msg::LocalIssuesClose);
    if leader {
        return rsx! {
            Dialog { kind: "sheet-dialog", icon: Icon::ListTree, hue: Hue::Issue, title: "Let the leader handle it · {name}", escapes: true, onclose: move |_| close(),
                LeaderHandOver { environment: place.environment.clone(), issues }
            }
        };
    }
    let clear_or_close = move || {
        let mut selection = selection;
        if selection.peek().is_empty() {
            close();
        } else {
            selection.write().clear();
        }
    };
    let has_trail = app
        .overlays
        .read()
        .local_issues
        .as_ref()
        .is_some_and(|sheet| !sheet.trail.is_empty());
    let has_list = selected.is_none() && issues.iter().any(|issue| !issue.hidden);
    let field_key = move |event: Event<KeyboardData>| {
        event.stop_propagation();
        match crate::keys::of_field(&event) {
            Some(key) if key.key == "Escape" => clear_or_close(),
            Some(key) if has_list && key == tsumugi_model::Key::new("F2") => {
                event.prevent_default();
                crate::bulk_issues::focus_sheet_list();
            }
            Some(key) if crate::attach::opens_menu(app, &key) => {
                event.prevent_default();
                crate::attach::open_menu(app, Input::LocalIssue);
            }
            _ => {}
        }
    };
    rsx! {
        Dialog { kind: "sheet-dialog", icon: Icon::ListTree, hue: Hue::Issue, title: "Local Issues · {name}", escapes: true, onclose: move |_| clear_or_close(),
            div { class: "sheet-body",
                if selected.is_none() {
                    p { class: "adding-note", "Save issues for later, then choose an agent and model to start, or try one several ways, each in a worktree of its own. One issue runs at a time in each working directory." }
                }
                if selected.is_some() && has_trail {
                    div { class: "form-actions dependency-back",
                        Button { onclick: move |_| app.dispatch(Msg::LocalIssueBack), "← Back" }
                    }
                }
                if has_list {
                    crate::bulk_issues::SheetKeys { environment: environment.clone(), issues: issues.clone(), cursor, selection }
                }
                div { class: if selected.is_some() { "issue-shown" } else { "local-issues-list" },
                    if selected.is_none() && issues.iter().all(|issue| issue.hidden) {
                        p { class: "adding-note", "No local issues yet." }
                    }
                    for issue in issues.clone() {
                        if selected.as_ref().map_or(!issue.hidden, |id| *id == issue.id) {
                            if selected.is_none() {
                                div {
                                    key: "{issue.id}", class: "bulk-issue-sheet-row",
                                    "data-issue-cursor": (list.cursor.as_ref() == Some(&issue.id)).then_some("true"),
                                    {crate::bulk_issues::sheet_checkbox(&environment, &issue, cursor, selection)}
                                    IssueRow { environment: environment.clone(), waiting: titles_of(&issue), issue: issue.clone(), busy: busy(), detailed: false, mutate }
                                }
                            } else {
                                IssueRow { key: "{issue.id}", environment: environment.clone(), waiting: titles_of(&issue), issue, busy: busy(), detailed: true, mutate }
                            }
                        }
                    }
                }
                if selected.is_none() {
                    crate::schedules::Schedules { environment: place.environment.clone(), schedules, dir: dir() }
                }
                if selected.is_none() {
                  div { class: "sheet-part",
                    h3 { class: "sheet-heading", "New issue" }
                    div { class: "form",
                    label { r#for: "local-issue-dir", "Working directory" }
                    input { id: "local-issue-dir", class: "form-field mono", value: "{dir}", disabled: busy(),
                        onkeydown: field_key, oninput: move |e| dir.set(e.value()) }
                    label { r#for: "local-issue-title", "Title" }
                    input { id: "local-issue-title", class: "form-field", value: "{title}", disabled: busy(),
                        onmounted: move |e| async move { let _ = e.data().set_focus(true).await; },
                        onkeydown: field_key, oninput: move |e| { title.set(e.value()); keep(e.value(), body()); } }
                    label { r#for: "local-issue-body", "Description" }
                    textarea { id: "local-issue-body", class: "form-field", value: "{body}", disabled: busy(),
                        rows: 5, onkeydown: field_key, oninput: move |e| { body.set(e.value()); keep(title(), e.value()); } }
                    label { r#for: "local-issue-priority", "Priority" }
                    PrioritySelect { id: "local-issue-priority", current: priority(), disabled: busy(),
                        onkeydown: field_key, onpick: move |picked| priority.set(picked) }
                    crate::attach::FormAttachments { input: Input::LocalIssue, environment: place.environment.clone(), paths: attached.clone(), disabled: busy() }
                    if let Some(text) = error() { p { class: "adding-error", role: "alert", "{text}" } }
                    div { class: "form-actions",
                        Button { onclick: move |_| close(), "Close" }
                        Button { kind: "primary", disabled: busy() || title().trim().is_empty() || dir().trim().is_empty(),
                            onclick: move |_| mutate.call(Ask::CreateLocalIssue(NewLocalIssue {
                                id: id(), dir: dir().into(), title: title(), body: with_references(&body(), &attached), project: None,
                                priority: priority(),
                                after: Vec::new(),
                                bot: None,
                            })),
                            if busy() { "Saving…" } else { "Save issue" }
                        }
                    }
                    }
                  }
                } else {
                    if let Some(text) = error() { p { class: "adding-error", role: "alert", "{text}" } }
                    div { class: "form-actions",
                        Button { onclick: move |_| close(), "Close" }
                    }
                }
            }
        }
    }
}

fn priority_label(priority: Priority) -> &'static str {
    match priority {
        Priority::High => "High priority",
        Priority::Normal => "Normal priority",
        Priority::Low => "Low priority",
    }
}

/// The choice of an issue's priority.
#[component]
fn PrioritySelect(
    id: String,
    current: Priority,
    disabled: bool,
    onkeydown: EventHandler<Event<KeyboardData>>,
    onpick: EventHandler<Priority>,
) -> Element {
    rsx! {
        select { id: "{id}", class: "form-field local-issue-priority-select", aria_label: "Priority", disabled,
            onkeydown: move |e| onkeydown.call(e),
            onchange: move |e| if let Some(picked) = Priority::parse(&e.value()) { onpick.call(picked) },
            for priority in Priority::ALL {
                option { value: "{priority.word()}", selected: priority == current, "{priority_label(priority)}" }
            }
        }
    }
}

#[component]
fn IssueRow(
    environment: tsumugi_model::EnvironmentId,
    issue: LocalIssue,
    /// The titles of the issues it follows that are not finished.
    waiting: Vec<String>,
    busy: bool,
    /// The details of this one issue, which show the dependency tree, and not
    /// a row of the list.
    detailed: bool,
    mutate: EventHandler<Ask>,
) -> Element {
    let app = use_context::<AppCtx>();
    let (editing, edit_attached) = {
        let overlays = app.overlays.read();
        let sheet = overlays.local_issues.as_ref();
        (
            sheet.is_some_and(|sheet| sheet.editing.as_deref() == Some(issue.id.as_str())),
            sheet
                .map(|sheet| sheet.edit_attached.clone())
                .unwrap_or_default(),
        )
    };
    let mut edit_title = use_signal(|| issue.title.clone());
    let mut edit_body = use_signal(|| issue.body.clone());
    let mut edit_busy = use_signal(|| false);
    let mut edit_error = use_signal(|| None::<String>);
    let edit_id = issue.id.clone();
    let edit_id_open = issue.id.clone();
    let edit_environment = environment.clone();
    let attach_environment = environment.clone();
    let edit_key = move |event: Event<KeyboardData>| {
        event.stop_propagation();
        if let Some(key) = crate::keys::of_field(&event)
            && crate::attach::opens_menu(app, &key)
        {
            event.prevent_default();
            crate::attach::open_menu(app, Input::IssueEdit);
        }
    };
    let from_schedule = issue.schedule.as_ref().map(|id| {
        app.hosts
            .read()
            .work(&environment)
            .and_then(|work| work.tree.schedules.iter().find(|s| s.id == *id))
            .map_or_else(|| id.clone(), |s| format!("#{} {}", s.number, s.name))
    });
    let original_title = issue.title.clone();
    let original_body = issue.body.clone();
    let status = tsumugi_core::tone::issue_status(&issue, app.hosts.read().work(&environment));
    let state = status.display();
    let tone = status.tone.class();
    let priority_tone = tsumugi_core::tone::priority(issue.priority).class();
    let pulls =
        tsumugi_core::tree::issue_pulls(app.hosts.read().work(&environment), &issue.id).to_vec();
    let left: Vec<String> = issue
        .orphaned()
        .into_iter()
        .map(|(member, why)| format!("{} · {} ({why})", member.alias, member.path.display()))
        .collect();
    let usage = app
        .hosts
        .read()
        .work(&environment)
        .and_then(|work| work.details.task_usage.get(&issue.id))
        .map(tsumugi_core::details::task_usage_facts)
        .unwrap_or_default();
    let held =
        tsumugi_core::held::of_issue(app.hosts.read().work(&environment), &issue.id).cloned();
    let priority_id = issue.id.clone();
    let cancel_id = issue.id.clone();
    let close_id = issue.id.clone();
    let done_id = issue.id.clone();
    let reopen_id = issue.id.clone();
    let delete_id = issue.id.clone();
    let hide_id = issue.id.clone();
    rsx! {
        div { class: "local-issue",
            if editing {
                div { class: "form",
                    label { "Title" }
                    input { class: "form-field", value: "{edit_title}", disabled: edit_busy(),
                        onkeydown: edit_key, oninput: move |e| edit_title.set(e.value()) }
                    label { "Description" }
                    textarea { class: "form-field", value: "{edit_body}", rows: 5, disabled: edit_busy(),
                        onkeydown: edit_key, oninput: move |e| edit_body.set(e.value()) }
                    crate::attach::FormAttachments { input: Input::IssueEdit, environment: attach_environment, paths: edit_attached.clone(), disabled: edit_busy() }
                    if let Some(text) = edit_error() { p { class: "adding-error", role: "alert", "{text}" } }
                    div { class: "form-actions",
                        Button { disabled: edit_busy(), onclick: move |_| { app.dispatch(Msg::IssueEdit(None)); edit_error.set(None); }, "Cancel" }
                        Button { kind: "primary", disabled: edit_busy() || edit_title().trim().is_empty(), onclick: move |_| {
                            edit_busy.set(true);
                            edit_error.set(None);
                            let answer = app.ask_in(&edit_environment, Ask::EditLocalIssue { id: edit_id.clone(), title: Some(edit_title()), body: Some(with_references(&edit_body(), &edit_attached)) });
                            spawn(async move {
                                match answer.await {
                                    Answer::Done => app.dispatch(Msg::IssueEdit(None)),
                                    Answer::Failed { text } | Answer::Unconfirmed { text } => edit_error.set(Some(text)),
                                    _ => edit_error.set(Some("The work host did not confirm the issue change".into())),
                                }
                                edit_busy.set(false);
                            });
                        }, "Save" }
                    }
                }
            } else {
            details { open: true,
                summary {
                    if let Some(number) = issue.tag() {
                        span { class: "issue-number", title: "Local issue {number}", "{number}" }
                    }
                    span { class: "local-issue-title", "{issue.title}" }
                    span { class: "local-issue-state {tone}",
                        if status.pulse {
                            span { class: "state-glyph run" }
                        } else if tone == "run" || tone == "wait" {
                            span { class: "issue-dot" }
                        }
                        "{state}"
                        if let Some(since) = status.since {
                            crate::sidebar::WorkElapsed { since }
                        }
                    }
                    if !issue.priority.is_normal() {
                        span { class: "local-issue-priority {priority_tone}", "{priority_label(issue.priority)}" }
                    }
                }
                IssueRequest { environment: environment.clone(), body: issue.body.clone() }
            }
            }
            div { class: "local-issue-directory",
                "{issue.dir.display()}"
                if let Some(schedule) = from_schedule { " · from schedule {schedule}" }
            }
            crate::pull_links::PullLinks { environment: environment.clone(), pulls, close_sheet: true }
            if !usage.is_empty() {
                dl { class: "local-issue-consumption",
                    for (label, value) in usage {
                        dt { "{label}" }
                        dd { "{value}" }
                    }
                }
            }
            if detailed && !editing && let Some(held) = held {
                crate::content::bodies::HeldCard { key: "{held.id}", environment: environment.clone(), held }
            }
            if !waiting.is_empty() {
                div { class: "local-issue-directory", "Waits for: {waiting.join(\", \")}" }
            }
            if detailed && !editing {
                dependencies::Dependencies { environment: environment.clone(), issue: issue.clone() }
            }
            if let Some(text) = &issue.error { p { class: "adding-error", "{text}" } }
            if !left.is_empty() {
                div { class: "adding-error", role: "status",
                    "Its worktrees stayed when it ended, holding work that would be lost:"
                    for line in left {
                        div { class: "local-issue-directory", "{line}" }
                    }
                }
            }
            if !issue.attempts.is_empty() {
                attempts::Attempts { environment: environment.clone(), issue: issue.clone() }
            }
            if !editing && matches!(issue.state, LocalIssueState::Open | LocalIssueState::Failed | LocalIssueState::Cancelled) {
                StartForm { environment: environment.clone(), issue: issue.clone(), busy, mutate }
                attempts::TryForm { environment: environment.clone(), issue: issue.id.clone(), busy, mutate }
            }
            if !editing {
            div { class: "form-actions",
                PrioritySelect { id: "issue-{issue.id}-priority", current: issue.priority, disabled: busy,
                    onkeydown: |e: Event<KeyboardData>| e.stop_propagation(),
                    onpick: move |picked| mutate.call(Ask::OrderLocalIssue { id: priority_id.clone(), priority: Some(picked), after: None, expected_after: None }) }
                if issue.state == LocalIssueState::Open {
                    Button { disabled: busy, onclick: move |_| { edit_title.set(original_title.clone()); edit_body.set(original_body.clone()); app.dispatch(Msg::IssueEdit(Some(edit_id_open.clone()))); }, "Edit" }
                }
                if let Some(session) = issue.session {
                    Button { onclick: move |_| {
                        app.dispatch(Msg::LocalIssuesClose);
                        app.dispatch(Msg::ShowSession(environment.clone(), session.clone()));
                    }, "Open session" }
                }
                if matches!(issue.state, LocalIssueState::Open | LocalIssueState::Queued) {
                    Button { disabled: busy, onclick: move |_| mutate.call(Ask::CancelLocalIssue { id: cancel_id.clone() }), "Cancel" }
                }
                if issue.state.can_close() {
                    Button { disabled: busy, onclick: move |_| mutate.call(Ask::DoneLocalIssue { id: done_id.clone() }), "Done" }
                    Button { disabled: busy, onclick: move |_| mutate.call(Ask::CloseLocalIssue { id: close_id.clone() }), "Close issue" }
                }
                if issue.state.can_reopen() {
                    Button { disabled: busy, onclick: move |_| mutate.call(Ask::ReopenLocalIssue { id: reopen_id.clone() }), "Reopen" }
                }
                if issue.state.can_hide() {
                    Button { disabled: busy, onclick: move |_| mutate.call(Ask::HideLocalIssue { id: hide_id.clone(), hidden: !issue.hidden }), if issue.hidden { "Unhide" } else { "Hide" } }
                }
                if issue.state.can_delete() {
                    Button { kind: "danger", disabled: busy, onclick: move |_| mutate.call(Ask::DeleteLocalIssue { id: delete_id.clone() }), "Delete issue" }
                }
            }
            }
        }
    }
}

#[component]
fn StartForm(
    environment: tsumugi_model::EnvironmentId,
    issue: LocalIssue,
    busy: bool,
    mutate: EventHandler<Ask>,
) -> Element {
    let app = use_context::<AppCtx>();
    let mut launch_pick = use_signal(crate::new_task::LaunchPick::default);
    let mut worker_pick = use_signal(crate::new_task::LaunchPick::default);
    let mut as_bot = use_signal(|| issue.bot.clone());
    let hosts = app.hosts.read();
    let work = hosts.work(&environment);
    let settings = work
        .map(|w| tsumugi_core::config::Config::of_work(&w.config).settings)
        .unwrap_or_default();
    let profiles = tsumugi_core::profiles::startable(&settings);
    let default = settings.profile_of(settings.default_agent());
    let catalog = work.map_or(&[][..], |w| w.profile_models.as_slice());
    let project = issue.project.is_some();
    let close = move || app.dispatch(Msg::LocalIssuesClose);
    let field_key = move |e: Event<KeyboardData>| {
        e.stop_propagation();
        if crate::keys::of_field(&e).is_some_and(|key| key.key == "Escape") {
            app.dispatch(Msg::LocalIssuesClose);
        }
    };
    let (launch, fields) = crate::new_task::launch_fields(
        (
            if project { "Leader" } else { "Issue" },
            &format!("issue-{}-launch", issue.id),
        ),
        profiles
            .iter()
            .filter(|p| !project || p.agent() != tsumugi_model::Agent::Generic),
        &default,
        catalog,
        (
            launch_pick(),
            EventHandler::new(move |p| launch_pick.set(p)),
        ),
        busy,
        (field_key, close),
    );
    let (worker, worker_fields) = crate::new_task::launch_fields(
        ("Worker", &format!("issue-{}-worker", issue.id)),
        profiles.iter(),
        &default,
        catalog,
        (
            worker_pick(),
            EventHandler::new(move |p| worker_pick.set(p)),
        ),
        busy,
        (field_key, close),
    );
    let retry = issue.state != LocalIssueState::Open;
    let bots = issue
        .project
        .as_deref()
        .and_then(|id| work.and_then(|w| w.tree.projects.iter().find(|p| p.id == id)))
        .map(|p| p.bots.clone())
        .unwrap_or_default();
    let bot_fields = crate::new_task::bot_field(
        &format!("issue-{}-bot", issue.id),
        &environment,
        &bots,
        as_bot(),
        EventHandler::new(move |bot| as_bot.set(bot)),
        busy,
    );
    rsx! {
        div { class: "new-task-roles", if project { {bot_fields} } {fields} if project { {worker_fields} } }
        div { class: "form-actions",
            Button { kind: "primary", disabled: busy, onclick: move |_| mutate.call(Ask::StartLocalIssueAs { id: issue.id.clone(), retry, launch: launch.clone(), worker: worker.clone(), bot: as_bot(), }),
                if retry { "Retry" } else { "▸ Start" }
            }
        }
    }
}

/// The profile `profile` names, or the default one, by the name it has.
fn profile_called(
    profile: Option<&tsumugi_model::profile::ProfileId>,
    settings: &Settings,
) -> String {
    profile.map_or("default profile".to_string(), |p| settings.profile_label(p))
}

/// What a tier starts, as the confirmation says it.
fn tier_line(tier: Tier, settings: &Settings) -> String {
    match settings.worker_tiers.resolve(tier) {
        Ok(found) => {
            let profile = profile_called(found.profile.as_ref(), settings);
            match found.model.as_str() {
                "" => format!("{profile}, its default model"),
                model => format!("{profile}, {model}"),
            }
        }
        Err(_) => "not defined".to_string(),
    }
}

/// The confirmation before issues go to a leader: which issues, how many
/// workers at once, what each tier runs and what the leader may decide.
#[component]
fn LeaderHandOver(environment: tsumugi_model::EnvironmentId, issues: Vec<LocalIssue>) -> Element {
    let app = use_context::<AppCtx>();
    let settings = app.config.read().settings.clone();
    let open: Vec<LocalIssue> = issues
        .into_iter()
        .filter(|issue| issue.state == LocalIssueState::Open && !issue.hidden)
        .collect();
    let mut chosen = use_signal({
        let ids: Vec<String> = open.iter().map(|issue| issue.id.clone()).collect();
        move || ids
    });
    let mut workers = use_signal(|| settings.leader.max_workers.to_string());
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let discretion = &settings.leader.discretion;
    let decides = discretion.listed(Discretion::Decide);
    let asks = discretion.listed(Discretion::Ask);
    let ready = !busy() && !chosen().is_empty() && workers().parse::<u32>().is_ok_and(|n| n > 0);
    let hand_over = move |_| {
        if busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        let ask = Ask::StartLeader {
            issues: chosen(),
            max_workers: workers().parse().ok(),
        };
        let answer = app.ask_in(&environment, ask);
        spawn(async move {
            match answer.await {
                Answer::Done => app.dispatch(Msg::LocalIssuesClose),
                Answer::Failed { text } | Answer::Unconfirmed { text } => error.set(Some(text)),
                _ => error.set(Some("The work host did not confirm the leader".into())),
            }
            busy.set(false);
        });
    };
    rsx! {
        div { class: "sheet-body",
            p { class: "adding-note", "The leader carries these issues through itself and asks you only for what is outside its discretion." }
            section { class: "sheet-part",
            h3 { class: "sheet-heading", "Issues" }
            if open.is_empty() { p { class: "adding-note", "No open issues to hand over." } }
            for issue in open {
                label { key: "{issue.id}", class: "form-check leader-issue",
                    input {
                        r#type: "checkbox",
                        checked: chosen().contains(&issue.id),
                        disabled: busy(),
                        onchange: {
                            let id = issue.id.clone();
                            move |event| {
                                let mut now = chosen();
                                now.retain(|held| *held != id);
                                if event.checked() { now.push(id.clone()); }
                                chosen.set(now);
                            }
                        },
                    }
                    span { class: "leader-issue-text",
                        "{issue.title}"
                        span { class: "local-issue-directory", "{issue.dir.display()}" }
                    }
                }
            }
            }
            section { class: "sheet-part",
            h3 { class: "sheet-heading", "Workers" }
            div { class: "leader-workers",
            label { r#for: "leader-workers", "At most at once" }
            input { id: "leader-workers", class: "form-field", r#type: "number", min: "1", max: "32",
                value: "{workers}", disabled: busy(), oninput: move |e| workers.set(e.value()) }
            }
            ul { class: "sheet-list",
                for tier in Tier::ALL {
                    li { key: "{tier.name()}", "{tier.name()}: {tier_line(tier, &settings)}" }
                }
            }
            p { class: "adding-note",
                "Leader: {profile_called(settings.leader.profile.as_ref(), &settings)}"
                if !settings.leader.model.is_empty() { ", {settings.leader.model}" }
            }
            }
            section { class: "sheet-part",
            h3 { class: "sheet-heading", "It decides" }
            ul { class: "sheet-list", for act in decides { li { key: "{act.label()}", "{act.label()}" } } }
            h3 { class: "sheet-heading", "It asks you first" }
            ul { class: "sheet-list", for act in asks { li { key: "{act.label()}", "{act.label()}" } } }
            p { class: "adding-note", "Change these under Settings → Leader." }
            }
            if let Some(text) = error() { p { class: "adding-error", role: "alert", "{text}" } }
            div { class: "form-actions",
                Button { onclick: move |_| app.dispatch(Msg::LocalIssuesClose), "Cancel" }
                Button { kind: "primary", disabled: !ready, onclick: hand_over,
                    if busy() { "Starting…" } else { "Start the leader" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_confirmation_says_what_each_tier_runs_and_which_are_not_defined() {
        let settings = Settings::parse(
            "[worker_tiers.light]\nprofile = 'k3m9x2qa'\nmodel = 'gpt-5'\n[worker_tiers.standard]\nmodel = 'sonnet'\n[[profiles]]\nid = 'k3m9x2qa'\nname = 'Review'\nagent = 'codex'\n",
        )
        .unwrap();
        // A profile goes by its name, never its id.
        assert_eq!(tier_line(Tier::Light, &settings), "Review, gpt-5");
        assert_eq!(
            tier_line(Tier::Standard, &settings),
            "default profile, sonnet"
        );
        assert_eq!(tier_line(Tier::Heavy, &settings), "not defined");
    }
}
