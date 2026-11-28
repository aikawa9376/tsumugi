//! Asking a project for a task: a short title and the request, as a local
//! issue is asked, with no directory: the work host keeps the task's folder
//! and starts its work.
use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay::NewTask;
use tsumugi_model::project::{TASK_TITLE_CHARS, task_title};
use tsumugi_model::{NewLocalIssue, SessionId};
use tsumugi_protocol::{Answer, Ask};

use crate::bridge::AppCtx;
use crate::components::{Button, Dialog};

#[component]
pub(crate) fn NewTaskSheet() -> Element {
    let app = use_context::<AppCtx>();
    let asked = app.overlays.read().new_task.clone();
    rsx! {
        if let Some(asked) = asked {
            Sheet { key: "{asked.environment}:{asked.project}", asked }
        }
    }
}

#[component]
fn Sheet(asked: NewTask) -> Element {
    let app = use_context::<AppCtx>();
    let id = use_signal(|| SessionId::new().to_string());
    let mut title = use_signal(String::new);
    let mut request = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let environment = asked.environment.clone();
    let name = app
        .hosts
        .read()
        .work(&environment)
        .and_then(|work| {
            work.tree
                .projects
                .iter()
                .find(|p| p.id == asked.project)
                .map(|p| p.name.clone())
        })
        .unwrap_or_default();
    let close = move || app.dispatch(Msg::NewTaskClose);
    let send = move |_| {
        let Some(title) = task_title(&title()).map(str::to_owned) else {
            return;
        };
        if busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        let new = NewLocalIssue {
            id: id(),
            dir: Default::default(),
            title,
            body: request(),
            project: Some(asked.project.clone()),
        };
        let environment = environment.clone();
        let start = asked.start;
        spawn(async move {
            let answer = match app.ask_in(&environment, Ask::CreateLocalIssue(new)).await {
                Answer::Done if !start => Answer::Done,
                Answer::Done => {
                    app.ask_in(&environment, Ask::StartLocalIssue { id: id() })
                        .await
                }
                other => other,
            };
            match answer {
                Answer::Done => app.dispatch(Msg::NewTaskClose),
                Answer::Failed { text } | Answer::Unconfirmed { text } => error.set(Some(text)),
                _ => error.set(Some("The work host did not confirm the task".into())),
            }
            busy.set(false);
        });
    };
    let field_key = move |event: Event<KeyboardData>| {
        event.stop_propagation();
        if crate::keys::of_field(&event).is_some_and(|key| key.key == "Escape") {
            close();
        }
    };
    let typed = title().trim().chars().count();
    rsx! {
        Dialog { kind: "local-issues-dialog", title: "New Task · {name}", escapes: true, onclose: move |_| close(),
            div { class: "local-issues-body",
                p { class: "adding-note", "Name the task shortly and say what it is. Its leader finds the repositories it needs." }
                div { class: "local-issue-form",
                    div { class: "new-task-title-head",
                        label { r#for: "new-task-title", "Title" }
                        span { class: if typed > TASK_TITLE_CHARS { "new-task-count over" } else { "new-task-count" },
                            "{typed}/{TASK_TITLE_CHARS}" }
                    }
                    input { id: "new-task-title", class: "adding-input", value: "{title}", disabled: busy(),
                        onmounted: move |e| async move { let _ = e.data().set_focus(true).await; },
                        onkeydown: field_key, oninput: move |e| title.set(e.value()) }
                    label { r#for: "new-task-request", "Request" }
                    textarea { id: "new-task-request", class: "local-issue-description", value: "{request}", disabled: busy(),
                        rows: 8, onkeydown: field_key, oninput: move |e| request.set(e.value()) }
                    if let Some(text) = error() { p { class: "adding-error", role: "alert", "{text}" } }
                    div { class: "local-issue-actions",
                        Button { onclick: move |_| close(), "Close" }
                        Button { kind: "primary", disabled: busy() || task_title(&title()).is_none(), onclick: send,
                            if !asked.start { "Save issue" } else if busy() { "Starting…" } else { "Start task" }
                        }
                    }
                }
            }
        }
    }
}
