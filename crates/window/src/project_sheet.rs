//! Making a project and changing one: its name and description, the
//! repositories it is made of, and its archive.
use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_model::SessionId;
use tsumugi_model::project::Project;
use tsumugi_protocol::{Answer, Ask};

use crate::bridge::AppCtx;
use crate::components::{Button, Dialog};
use crate::icons::{Icon, IconView};

#[component]
pub(crate) fn ProjectSheet() -> Element {
    let app = use_context::<AppCtx>();
    let asked = app.overlays.read().project_sheet.clone();
    rsx! {
        if let Some(asked) = asked {
            Sheet { key: "{asked.environment}:{asked.project:?}", asked }
        }
    }
}

#[component]
fn Sheet(asked: tsumugi_core::overlay::ProjectSheet) -> Element {
    let app = use_context::<AppCtx>();
    let environment = asked.environment.clone();
    // A new project's id is made here, so the repositories added while the
    // sheet is open go to the project it made.
    let id = use_signal(|| {
        asked
            .project
            .clone()
            .unwrap_or_else(|| SessionId::new().to_string())
    });
    let kept: Option<Project> = app
        .hosts
        .read()
        .work(&environment)
        .and_then(|work| work.tree.projects.iter().find(|p| p.id == id()).cloned());
    let mut name = use_signal(|| kept.as_ref().map(|p| p.name.clone()).unwrap_or_default());
    let mut description = use_signal(|| {
        kept.as_ref()
            .map(|p| p.description.clone())
            .unwrap_or_default()
    });
    let mut dir = use_signal(String::new);
    let mut alias = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let made = kept.is_some();
    let close = move || app.dispatch(Msg::ProjectSheetClose);
    let ask = {
        let environment = environment.clone();
        move |asks: Vec<Ask>, then: Option<Box<dyn FnOnce()>>| {
            if busy() {
                return;
            }
            busy.set(true);
            error.set(None);
            let environment = environment.clone();
            spawn(async move {
                for ask in asks {
                    match app.ask_in(&environment, ask).await {
                        Answer::Done => {}
                        Answer::Failed { text } | Answer::Unconfirmed { text } => {
                            error.set(Some(text));
                            busy.set(false);
                            return;
                        }
                        _ => {
                            error.set(Some("The work host did not confirm it".into()));
                            busy.set(false);
                            return;
                        }
                    }
                }
                busy.set(false);
                if let Some(then) = then {
                    then();
                }
            });
        }
    };
    let save = {
        let mut ask = ask.clone();
        move |_| {
            let asked = if made {
                Ask::EditProject {
                    id: id(),
                    name: name(),
                    description: description(),
                }
            } else {
                Ask::CreateProject {
                    id: id(),
                    name: name(),
                    description: description(),
                }
            };
            ask(vec![asked], None);
        }
    };
    let add = {
        let mut ask = ask.clone();
        move |_| {
            let typed = alias().trim().to_owned();
            ask(
                vec![Ask::AddProjectRepository {
                    id: id(),
                    dir: dir().trim().into(),
                    alias: (!typed.is_empty()).then_some(typed),
                }],
                Some(Box::new(move || {
                    dir.set(String::new());
                    alias.set(String::new());
                })),
            );
        }
    };
    let archive = {
        let mut ask = ask.clone();
        move |_| {
            ask(
                vec![Ask::ArchiveProject {
                    id: id(),
                    archived: true,
                }],
                Some(Box::new(move || app.dispatch(Msg::ProjectSheetClose))),
            );
        }
    };
    let field_key = move |event: Event<KeyboardData>| {
        event.stop_propagation();
        if crate::keys::of_field(&event).is_some_and(|key| key.key == "Escape") {
            close();
        }
    };
    let title = if made {
        format!("Project · {}", name())
    } else {
        "New Project".to_owned()
    };
    let repositories = kept.map(|p| p.repositories).unwrap_or_default();
    rsx! {
        Dialog { kind: "local-issues-dialog", title, escapes: true, onclose: move |_| close(),
            div { class: "local-issues-body",
                div { class: "local-issue-form",
                    label { r#for: "project-name", "Name" }
                    input { id: "project-name", class: "adding-input", value: "{name}", disabled: busy(),
                        autofocus: true, onkeydown: field_key, oninput: move |e| name.set(e.value()) }
                    label { r#for: "project-description", "Description" }
                    textarea { id: "project-description", class: "adding-input", value: "{description}", disabled: busy(),
                        rows: 3, onkeydown: field_key, oninput: move |e| description.set(e.value()) }
                    div { class: "local-issue-actions",
                        Button { kind: "primary", disabled: busy() || name().trim().is_empty(), onclick: save,
                            if made { "Save" } else { "Make project" }
                        }
                    }
                }
                if made {
                    div { class: "local-issues-list",
                        p { class: "adding-note", "Repositories: each by the name its tasks know it by. Taking one out keeps the repository and its worktrees." }
                        if repositories.is_empty() { p { class: "adding-note", "No repository yet." } }
                        for member in repositories {
                            div { class: "local-issue-row", key: "{member.alias}",
                                span { class: "list-row-name mono", "{member.alias}" }
                                span { class: "dim", "{member.path.display()}" }
                                button { r#type: "button", class: "icon-button local-issue-action",
                                    title: "Take it out of the project", disabled: busy(),
                                    onclick: {
                                        let mut ask = ask.clone();
                                        let alias = member.alias.clone();
                                        move |_| ask(vec![Ask::RemoveProjectRepository { id: id(), alias: alias.clone() }], None)
                                    },
                                    IconView { icon: Icon::X, size: 12 }
                                }
                            }
                        }
                    }
                    div { class: "local-issue-form",
                        label { r#for: "project-dir", "Add a repository by any directory of it" }
                        input { id: "project-dir", class: "adding-input", value: "{dir}", disabled: busy(),
                            placeholder: "/path/to/repository", onkeydown: field_key, oninput: move |e| dir.set(e.value()) }
                        input { id: "project-alias", class: "adding-input", value: "{alias}", disabled: busy(),
                            placeholder: "alias (its directory's name when empty)", onkeydown: field_key, oninput: move |e| alias.set(e.value()) }
                        div { class: "local-issue-actions",
                            Button { onclick: archive, disabled: busy(), "Archive project" }
                            Button { kind: "primary", disabled: busy() || dir().trim().is_empty(), onclick: add, "Add repository" }
                        }
                    }
                }
                if let Some(text) = error() { p { class: "adding-error", role: "alert", "{text}" } }
                div { class: "local-issue-actions",
                    Button { onclick: move |_| close(), "Close" }
                }
            }
        }
    }
}
