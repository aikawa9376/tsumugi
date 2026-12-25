//! Making a project and changing one: its name and description, the
//! repositories it is made of, and its archive.
use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_model::project::Project;
use tsumugi_model::{EnvironmentId, SessionId};
use tsumugi_protocol::{Answer, Ask};

use crate::bridge::AppCtx;
use crate::components::{Button, ConfirmInline, Dialog, Hue, PlaceMark};
use crate::icons::{Icon, IconView};

mod secrets;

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
    // The environment a repository is added from: the keeping one unless
    // another is chosen.
    let mut place = use_signal(|| environment.clone());
    let places: Vec<(EnvironmentId, String)> = app
        .hosts
        .read()
        .each()
        .map(|(e, _)| (e.clone(), app.environment_name(e)))
        .collect();
    let seed = asked.seed.clone();
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let made = kept.is_some();
    let archived = kept.as_ref().is_some_and(|p| p.archived);
    let kept_name = kept.as_ref().map(|p| p.name.clone()).unwrap_or_default();
    let asking = use_signal(|| false);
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
        let environment = environment.clone();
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
            let mut asks = vec![asked];
            // A project made of a project of its own takes its repository.
            if !made && let Some((there, root)) = seed.clone() {
                asks.push(Ask::AddProjectRepository {
                    id: id(),
                    dir: root,
                    alias: None,
                    environment: (there != environment).then(|| there.to_string()),
                });
            }
            ask(asks, None);
        }
    };
    let add = {
        let mut ask = ask.clone();
        let environment = environment.clone();
        move |_| {
            let typed = alias().trim().to_owned();
            let there = place();
            let mut typed_dir = std::path::PathBuf::from(dir().trim());
            let elsewhere = there != environment;
            if elsewhere {
                // Only that environment's work host can look into it: it
                // keeps the directory listed, and the repository is known by
                // the workspace it lists the directory in, when it does.
                if let Some(ws) = tsumugi_core::tree::listed(app.hosts.read().work(&there))
                    .workspace_of(&typed_dir)
                {
                    typed_dir = ws.root.clone();
                }
                app.tell_host_in(
                    &there,
                    tsumugi_protocol::Request::KeepWorkspace {
                        dir: typed_dir.clone(),
                        project: None,
                    },
                );
            }
            ask(
                vec![Ask::AddProjectRepository {
                    id: id(),
                    dir: typed_dir,
                    alias: (!typed.is_empty()).then_some(typed),
                    environment: elsewhere.then(|| there.to_string()),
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
        move |archived: bool| {
            // A project brought back stays open, to be worked on.
            let then: Option<Box<dyn FnOnce()>> = if archived {
                Some(Box::new(move || app.dispatch(Msg::ProjectSheetClose)))
            } else {
                None
            };
            ask(vec![Ask::ArchiveProject { id: id(), archived }], then);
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
        Dialog { kind: "sheet-dialog", icon: Icon::LayoutDashboard, hue: Hue::Project, title, escapes: true, onclose: move |_| close(),
            div { class: "sheet-body",
                div { class: "form",
                    label { r#for: "project-name", "Name" }
                    input { id: "project-name", class: "form-field", value: "{name}", disabled: busy(),
                        autofocus: true, onkeydown: field_key, oninput: move |e| name.set(e.value()) }
                    label { r#for: "project-description", "Description" }
                    textarea { id: "project-description", class: "form-field", value: "{description}", disabled: busy(),
                        rows: 3, onkeydown: field_key, oninput: move |e| description.set(e.value()) }
                    div { class: "form-actions",
                        if !made {
                            Button { onclick: move |_| close(), "Close" }
                        }
                        Button { kind: "primary", disabled: busy() || name().trim().is_empty(), onclick: save,
                            if made { "Save" } else { "Make project" }
                        }
                    }
                }
                if made {
                    section { class: "sheet-part",
                        h3 { class: "sheet-heading", "Repositories" }
                        p { class: "adding-note", "Each by the name its tasks know it by. Taking one out keeps the repository and its worktrees." }
                        if repositories.is_empty() { p { class: "adding-note", "No repository yet." } }
                        for member in repositories {
                            div { class: "project-repository", key: "{member.alias}",
                                PlaceMark { icon: Icon::Folder, hue: Hue::Repo }
                                span { class: "project-repository-name", "{member.alias}" }
                                span { class: "local-issue-directory", "{member.path.display()}" }
                                if let Some(there) = &member.environment {
                                    span { class: "local-issue-state", title: "The environment it is in",
                                        "{app.environment_name(&EnvironmentId::new(there))}"
                                    }
                                }
                                button { r#type: "button", class: "icon-button",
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
                        div { class: "form",
                        label { r#for: "project-dir", "Add a repository by any directory of it" }
                        if places.len() > 1 {
                            select { id: "project-place", class: "form-field", disabled: busy(),
                                onchange: move |e| place.set(EnvironmentId::new(e.value())),
                                for (there, name) in places.clone() {
                                    option { value: "{there}", selected: there == place(), "{name}" }
                                }
                            }
                        }
                        input { id: "project-dir", class: "form-field mono", value: "{dir}", disabled: busy(),
                            placeholder: "/path/to/repository", onkeydown: field_key, oninput: move |e| dir.set(e.value()) }
                        input { id: "project-alias", class: "form-field", value: "{alias}", disabled: busy(),
                            placeholder: "alias (its directory's name when empty)", onkeydown: field_key, oninput: move |e| alias.set(e.value()) }
                        div { class: "form-actions",
                            Button { kind: "primary", disabled: busy() || dir().trim().is_empty(), onclick: add, "Add repository" }
                        }
                    }
                    }
                    if secrets::speaks(app.hosts.read().get(&environment).map(|host| &host.link)) {
                        secrets::Secrets { environment: environment.clone(), project: id() }
                    }
                }
                if let Some(text) = error() { p { class: "adding-error", role: "alert", "{text}" } }
                if made {
                    Footer {
                        name: kept_name,
                        archived,
                        asking,
                        busy: busy(),
                        onarchive: archive,
                        onclose: move |()| close(),
                    }
                }
            }
        }
    }
}

/// What pressing the sheet's archive button does.
#[derive(Debug, PartialEq, Eq)]
enum Press {
    /// Ask before archiving.
    Ask,
    /// Send this as whether the project is archived.
    Send(bool),
}

fn press(archived: bool) -> Press {
    if archived {
        Press::Send(false)
    } else {
        Press::Ask
    }
}

/// The foot of a made project's sheet: its archive and Close.
#[component]
fn Footer(
    name: String,
    archived: bool,
    mut asking: Signal<bool>,
    busy: bool,
    onarchive: EventHandler<bool>,
    onclose: EventHandler<()>,
) -> Element {
    let label = if archived {
        "Unarchive project"
    } else {
        "Archive project"
    };
    rsx! {
        if asking() && !archived {
            ConfirmInline {
                question: "Archive {name}?",
                confirm: "Archive",
                keep: "Cancel",
                busy,
                onconfirm: move |()| onarchive.call(true),
                onkeep: move |()| asking.set(false),
                p { class: "settings-agent-note",
                    "Its sessions keep running. It leaves the project tree and takes no new tasks."
                }
            }
        }
        div { class: "form-actions",
            Button { disabled: busy,
                onclick: move |_| match press(archived) {
                    Press::Ask => asking.set(true),
                    Press::Send(archived) => {
                        asking.set(false);
                        onarchive.call(archived);
                    }
                },
                "{label}"
            }
            Button { onclick: move |_| onclose.call(()), "Close" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, PartialEq, Props)]
    struct Shown {
        archived: bool,
        asking: bool,
    }

    fn frame(shown: Shown) -> Element {
        let asking = use_signal(|| shown.asking);
        rsx! {
            Footer {
                name: "Shop",
                archived: shown.archived,
                asking,
                busy: false,
                onarchive: |_| {},
                onclose: |()| {},
            }
        }
    }

    /// The text the foot draws that its template does not fix.
    fn drawn(archived: bool, asking: bool) -> String {
        let mut dom = VirtualDom::new_with_props(frame, Shown { archived, asking });
        let mut edits = dioxus::core::Mutations::default();
        dom.rebuild(&mut edits);
        format!("{:?}", edits.edits)
    }

    #[test]
    fn archiving_from_the_sheet_asks_first_and_can_be_taken_back() {
        assert_eq!(press(false), Press::Ask);
        let resting = drawn(false, false);
        assert!(resting.contains("Archive project"), "{resting}");
        assert!(!resting.contains("Archive Shop?"), "{resting}");
        let asked = drawn(false, true);
        assert!(asked.contains("Archive Shop?"), "{asked}");
        assert!(asked.contains("Cancel"), "{asked}");
    }

    #[test]
    fn an_archived_projects_sheet_brings_it_back_without_asking() {
        assert_eq!(press(true), Press::Send(false));
        let drawn = drawn(true, true);
        assert!(drawn.contains("Unarchive project"), "{drawn}");
        assert!(!drawn.contains("Archive Shop?"), "{drawn}");
    }
}
