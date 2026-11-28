//! Asking a project for a task: only the request is written; the work host
//! keeps the task's folder and starts its work.
use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay::NewTask;
use tsumugi_model::{NewLocalIssue, SessionId};
use tsumugi_protocol::{Answer, Ask};

use crate::bridge::AppCtx;
use crate::components::{Button, Dialog};

/// The longest a task's title may be, taken from its request's first line.
const TITLE: usize = 256;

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
        let text = request();
        let Some(title) = title_of(&text) else {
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
            body: text,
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
    rsx! {
        Dialog { kind: "local-issues-dialog", title: "New Task · {name}", escapes: true, onclose: move |_| close(),
            div { class: "local-issues-body",
                p { class: "adding-note", "Say what the task is. Its leader finds the repositories it needs; its first line names it." }
                div { class: "local-issue-form",
                    textarea { id: "new-task-request", class: "adding-input", value: "{request}", disabled: busy(),
                        rows: 8, autofocus: true, onkeydown: field_key, oninput: move |e| request.set(e.value()) }
                    if let Some(text) = error() { p { class: "adding-error", role: "alert", "{text}" } }
                    div { class: "local-issue-actions",
                        Button { onclick: move |_| close(), "Close" }
                        Button { kind: "primary", disabled: busy() || title_of(&request()).is_none(), onclick: send,
                            if !asked.start { "Save issue" } else if busy() { "Starting…" } else { "Start task" }
                        }
                    }
                }
            }
        }
    }
}

/// A task's title: its request's first line that says something, cut to
/// what a title holds.
fn title_of(request: &str) -> Option<String> {
    let line = request.lines().map(str::trim).find(|l| !l.is_empty())?;
    let mut end = line.len().min(TITLE);
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    Some(line[..end].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_is_named_by_the_first_line_of_its_request_that_says_something() {
        assert_eq!(
            title_of("\n  Add editing  \nto members"),
            Some("Add editing".into())
        );
        assert_eq!(title_of(" \n\t"), None);
        let long = "会".repeat(100);
        let title = title_of(&long).unwrap();
        assert!(title.len() <= TITLE && long.starts_with(&title));
    }
}
