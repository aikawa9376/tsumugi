use super::*;
use tsumugi_core::host::Link;
use tsumugi_core::project_secrets::{Draft, KINDS, kind_label};
use tsumugi_model::time::{ago, now_ms};
use tsumugi_protocol::{PROJECT_SECRETS, ProjectSecret, ProjectSecretKind};

pub(super) fn speaks(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= PROJECT_SECRETS)
}

fn summary(entry: &ProjectSecret, now: u64) -> String {
    let value = match entry.kind {
        ProjectSecretKind::Variable => entry.value.clone().unwrap_or_default(),
        ProjectSecretKind::Secret if entry.set => format!(
            "Set · updated {}",
            ago(now.saturating_sub(entry.updated_ms))
        ),
        ProjectSecretKind::Secret => "Not set".into(),
    };
    let count = entry.allowed_commands.len();
    let plural = if count == 1 { "" } else { "s" };
    format!(
        "{} · {value} · {count} allowed command{plural}",
        kind_label(entry.kind)
    )
}

#[derive(Default)]
struct Form {
    entries: Option<Vec<ProjectSecret>>,
    draft: Draft,
    editing: bool,
    deleting: Option<String>,
    busy: bool,
    error: String,
}

impl Form {
    fn can_retry(&self) -> bool {
        self.entries.is_none() && !self.busy && !self.error.is_empty()
    }

    fn can_add(&self) -> bool {
        self.entries.is_some() && !self.editing && self.deleting.is_none()
    }

    fn edit(&mut self, draft: Draft) {
        self.error.clear();
        self.draft = draft;
        self.editing = true;
    }

    fn delete(&mut self, name: String) {
        self.error.clear();
        self.deleting = Some(name);
    }

    fn cancel(&mut self) {
        self.draft = Draft::default();
        self.editing = false;
        self.deleting = None;
        self.error.clear();
    }

    fn answer(&mut self, answer: Answer) {
        self.busy = false;
        match answer {
            Answer::ProjectSecrets { entries } => {
                self.cancel();
                self.entries = Some(entries);
            }
            Answer::Failed { text } | Answer::Unconfirmed { text } => self.error = text,
            _ => self.error = "The work host did not confirm it".into(),
        }
    }
}

#[component]
pub(super) fn Secrets(environment: EnvironmentId, project: String) -> Element {
    let app = use_context::<AppCtx>();
    // The sheet is keyed by environment and project. Its tasks and the draft
    // signal drop together when it closes or switches projects.
    let mut form = use_signal(Form::default);
    let ask = use_callback(move |ask: Ask| {
        if form.peek().busy {
            return;
        }
        // ask_in falls back to the local host if a remote was removed.
        if app.exact_link(&environment).is_none()
            || !speaks(app.hosts.peek().get(&environment).map(|host| &host.link))
        {
            form.write().error = "The project host is unavailable".into();
            return;
        }
        form.write().busy = true;
        form.write().error.clear();
        let answer = app.ask_in(&environment, ask);
        spawn(async move {
            let answer = answer.await;
            form.write().answer(answer);
        });
    });
    let load = use_callback({
        let project = project.clone();
        move |()| {
            ask.call(Ask::ListProjectSecrets {
                project: project.clone(),
            })
        }
    });
    use_effect(move || load.call(()));
    let save = {
        let project = project.clone();
        move |_| {
            let request = form.peek().draft.save(&project);
            match request {
                Ok(request) => ask.call(request),
                Err(text) => form.write().error = text,
            }
        }
    };
    let state = form.read();
    let entries = state.entries.as_deref().unwrap_or_default();
    let draft = &state.draft;
    let busy = state.busy;
    let locked = busy || state.editing || state.deleting.is_some();
    let now = now_ms();
    let secret = draft.kind == ProjectSecretKind::Secret;
    rsx! {
        section { class: "sheet-part",
            h3 { class: "sheet-heading", "Secrets & Variables" }
            if state.entries.is_none() && !state.can_retry() {
                p { class: "adding-note", "Loading…" }
            } else if state.entries.is_some() && entries.is_empty() && !busy && state.error.is_empty() {
                p { class: "adding-note", "No entry yet." }
            }
            div { class: "local-issues-list",
                for entry in entries {
                    div { class: "local-issue", key: "{entry.name}",
                        div { class: "schedule-head",
                            span { class: "local-issue-title", "{entry.name}" }
                            button { r#type: "button", class: "icon-button", title: "Edit {entry.name}", disabled: locked,
                                onclick: {
                                    let entry = entry.clone();
                                    move |_| form.write().edit(Draft::of(&entry))
                                },
                                IconView { icon: Icon::Pencil, size: 12 }
                            }
                            button { r#type: "button", class: "icon-button", title: "Delete {entry.name}", disabled: locked,
                                onclick: {
                                    let name = entry.name.clone();
                                    move |_| form.write().delete(name.clone())
                                },
                                IconView { icon: Icon::Trash, size: 12 }
                            }
                        }
                        div { class: "local-issue-directory", "{summary(entry, now)}" }
                        if !entry.description.is_empty() {
                            div { class: "local-issue-request", "{entry.description}" }
                        }
                        if state.deleting.as_ref() == Some(&entry.name) {
                            p { class: "adding-note", "Delete {entry.name}?" }
                            div { class: "form-actions",
                                Button { disabled: busy, onclick: move |_| form.write().cancel(), "Cancel" }
                                Button { kind: "danger", disabled: busy,
                                    onclick: {
                                        let project = project.clone();
                                        let name = entry.name.clone();
                                        move |_| ask.call(Ask::DeleteProjectSecret { project: project.clone(), name: name.clone() })
                                    }, "Confirm deletion" }
                            }
                        }
                    }
                }
            }
            if state.editing {
                div { class: "form",
                    onkeydown: move |event| {
                        if event.key() != Key::Escape { event.stop_propagation(); }
                    },
                    label { r#for: "entry-kind", "Kind" }
                    select { id: "entry-kind", class: "form-field", disabled: busy,
                        onchange: move |event| {
                            if let Some(kind) = KINDS.into_iter().find(|kind| kind_label(*kind) == event.value()) {
                                let mut state = form.write();
                                state.draft.kind = kind;
                                state.draft.value.clear();
                            }
                        },
                        for kind in KINDS {
                            option { value: kind_label(kind), selected: draft.kind == kind, "{kind_label(kind)}" }
                        }
                    }
                    label { r#for: "entry-name", "Name" }
                    input { id: "entry-name", class: "form-field", disabled: busy || draft.kept.is_some(),
                        value: "{draft.name}", oninput: move |e| form.write().draft.name = e.value() }
                    label { r#for: "entry-value", "Value" }
                    if secret {
                        crate::components::SecretInput { id: "entry-value", disabled: busy,
                            oninput: move |value| form.write().draft.value = value }
                        p { class: "adding-note",
                            "A Secret is one line of text. Once saved, its value is never shown again."
                            if draft.keeps_value() { " Leave blank to keep the current value." }
                        }
                    } else {
                        input { id: "entry-value", class: "form-field", r#type: "text", disabled: busy,
                            value: "{draft.value}", oninput: move |e| form.write().draft.value = e.value() }
                    }
                    label { r#for: "entry-description", "Description" }
                    textarea { id: "entry-description", class: "form-field", rows: 2, disabled: busy,
                        value: "{draft.description}", oninput: move |e| form.write().draft.description = e.value() }
                    label { r#for: "entry-commands", "Allowed commands (one per line)" }
                    textarea { id: "entry-commands", class: "form-field mono", rows: 3, disabled: busy,
                        value: "{draft.commands}", oninput: move |e| form.write().draft.commands = e.value() }
                    p { class: "adding-note", "The whole command must match. Tsumugi asks the first time and again if the folder or a file named in the command changes. ~ and $NAME are not expanded." }
                    div { class: "form-actions",
                        Button { disabled: busy, onclick: move |_| form.write().cancel(), "Cancel" }
                        Button { kind: "primary", disabled: busy || !draft.is_ready(), onclick: save, "Save" }
                    }
                }
            } else if state.can_add() {
                div { class: "form-actions",
                    Button { disabled: busy, onclick: move |_| form.write().edit(Draft::default()), "Add entry" }
                }
            }
            if !state.error.is_empty() { p { class: "adding-error", role: "alert", "{state.error}" } }
            if state.can_retry() {
                div { class: "form-actions",
                    Button { onclick: move |_| load.call(()), "Retry" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_protocol::Version;

    fn variable() -> ProjectSecret {
        ProjectSecret {
            name: "ZONE".into(),
            kind: ProjectSecretKind::Variable,
            description: String::new(),
            allowed_commands: vec![vec!["deploy".into()]],
            updated_ms: 1000,
            set: true,
            value: Some("west".into()),
        }
    }

    #[test]
    fn a_failed_first_read_offers_retry_until_even_an_empty_list_loads() {
        let mut form = Form::default();
        assert!(form.entries.is_none());
        assert!(!form.can_add());
        form.busy = true;
        assert!(!form.can_retry());
        form.answer(Answer::Failed {
            text: "Offline".into(),
        });
        assert!(form.entries.is_none());
        assert_eq!(form.error, "Offline");
        assert!(form.can_retry());
        assert!(!form.can_add());
        form.answer(Answer::ProjectSecrets { entries: vec![] });
        assert!(matches!(form.entries.as_deref(), Some([])));
        assert!(form.error.is_empty());
        assert!(!form.can_retry());
        assert!(form.can_add());
    }

    #[test]
    fn a_failed_refresh_keeps_the_last_entries_visible() {
        let mut form = Form::default();
        form.answer(Answer::ProjectSecrets {
            entries: vec![variable()],
        });
        form.answer(Answer::Failed {
            text: "Offline".into(),
        });
        assert!(form.entries.as_ref().is_some_and(|rows| rows.len() == 1));
        assert!(!form.can_retry());
    }

    #[test]
    fn starting_an_edit_deletion_or_addition_clears_the_previous_error() {
        let mut form = Form::default();
        let entry = variable();
        form.answer(Answer::ProjectSecrets {
            entries: vec![entry.clone()],
        });
        form.error = "Offline".into();
        form.edit(Draft::of(&entry));
        assert!(form.error.is_empty());
        assert!(!form.can_add());
        form.cancel();
        form.error = "Offline".into();
        form.delete(entry.name);
        assert!(form.error.is_empty());
        assert!(!form.can_add());
        form.cancel();
        form.error = "Offline".into();
        form.edit(Draft::default());
        assert!(form.error.is_empty());
        assert!(!form.can_add());
    }

    #[test]
    fn the_sheet_requires_a_connected_host_with_project_secrets() {
        assert!(!speaks(None));
        assert!(!speaks(Some(&Link::Ready {
            version: Version(88)
        })));
        assert!(speaks(Some(&Link::Ready {
            version: Version(89)
        })));
    }

    #[test]
    fn rows_show_a_variables_value_and_a_secrets_update_time() {
        let mut entry = variable();
        assert_eq!(
            summary(&entry, 61000),
            "Variable · west · 1 allowed command"
        );
        entry.kind = ProjectSecretKind::Secret;
        entry.allowed_commands.clear();
        assert_eq!(
            summary(&entry, 61000),
            "Secret · Set · updated 1 min ago · 0 allowed commands"
        );
    }

    #[test]
    fn saving_or_cancelling_clears_the_value_while_a_failed_save_keeps_it() {
        let mut form = Form::default();
        form.draft.value = "typed".into();
        form.answer(Answer::Failed {
            text: "Try again".into(),
        });
        assert!(form.draft.value == "typed");
        assert_eq!(form.error, "Try again");
        form.answer(Answer::ProjectSecrets { entries: vec![] });
        assert!(form.draft.value.is_empty());
        form.draft.value = "typed".into();
        form.cancel();
        assert!(form.draft.value.is_empty());
    }
}
