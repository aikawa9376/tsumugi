//! The secrets and variables a project's commands may use. A secret's value
//! is never shown, logged or kept by egui once it was sent.
use super::super::{
    parts::{self, Pending, Weight},
    read::Read,
};
use crate::sidebar::Draw;
use eframe::egui::{self, RichText, Ui};
use tsumugi_core::project_secrets::{Draft, KINDS, kind_label};
use tsumugi_model::{EnvironmentId, time::now_ms};
use tsumugi_protocol::{Answer, Ask, ProjectSecret, ProjectSecretKind};
use tsumugi_window_shared::project_sheet::summary;

#[derive(Default)]
pub struct Secrets {
    listed: Read<Vec<ProjectSecret>>,
    draft: Option<Draft>,
    deleting: Option<String>,
    change: Pending,
}

fn value_id() -> egui::Id {
    egui::Id::unique("project-secret-value")
}

/// Drops what egui kept of the secret's field.
pub fn forget(ctx: &egui::Context) {
    parts::forget(ctx, value_id());
}

fn entries(answer: Answer) -> Option<Vec<ProjectSecret>> {
    match answer {
        Answer::ProjectSecrets { entries } => Some(entries),
        _ => None,
    }
}

impl Secrets {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        editing: &mut bool,
        env: &EnvironmentId,
        project: &str,
    ) {
        let (state, theme) = (draw.state, draw.theme);
        // A change answers with the list as it now is.
        if let Some(listed) = self.change.receive().and_then(entries) {
            self.listed.value = Some(listed);
            self.cancel(ui.ctx());
        }
        let asked = project.to_owned();
        self.listed.poll(
            ui.ctx(),
            state,
            env,
            || Ask::ListProjectSecrets { project: asked },
            entries,
        );
        parts::section(ui, theme, "Secrets & Variables");
        let busy = self.change.busy() || self.listed.pending.busy();
        match &self.listed.value {
            None if busy => parts::note(ui, theme, "Loading…"),
            Some(listed) if listed.is_empty() => parts::note(ui, theme, "No entry yet."),
            _ => {}
        }
        let locked = busy || self.draft.is_some() || self.deleting.is_some();
        let now = now_ms();
        for entry in self.listed.value.clone().unwrap_or_default() {
            ui.push_id(&entry.name, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&entry.name).strong());
                    if parts::button(ui, theme, Weight::Plain, "Edit", !locked) {
                        self.draft = Some(Draft::of(&entry));
                    }
                    if parts::button(ui, theme, Weight::Danger, "Delete", !locked) {
                        self.deleting = Some(entry.name.clone());
                    }
                });
                parts::note(ui, theme, &summary(&entry, now));
                if !entry.description.is_empty() {
                    parts::note(ui, theme, &entry.description);
                }
                if self.deleting.as_ref() == Some(&entry.name) {
                    ui.label(format!("Delete {}?", entry.name));
                    ui.horizontal(|ui| {
                        if parts::button(ui, theme, Weight::Plain, "Cancel", !busy) {
                            self.deleting = None;
                        }
                        if parts::button(ui, theme, Weight::Danger, "Confirm deletion", !busy) {
                            let ask = Ask::DeleteProjectSecret {
                                project: project.to_owned(),
                                name: entry.name.clone(),
                            };
                            self.change.send(state, env, ask);
                        }
                    });
                }
            });
        }
        if self.draft.is_some() {
            self.form(ui, draw, editing, env, project);
        } else if self.listed.value.is_some() {
            let ready = !busy && self.deleting.is_none();
            if parts::button(ui, theme, Weight::Plain, "Add entry", ready) {
                self.draft = Some(Draft::default());
            }
        }
        self.listed.pending.status(ui, theme);
        self.change.status(ui, theme);
        if self.listed.value.is_none() && parts::button(ui, theme, Weight::Plain, "Retry", !busy) {
            self.listed.reload();
        }
    }

    fn cancel(&mut self, ctx: &egui::Context) {
        self.draft = None;
        self.deleting = None;
        forget(ctx);
    }

    fn form(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        editing: &mut bool,
        env: &EnvironmentId,
        project: &str,
    ) {
        let theme = draw.theme;
        let busy = self.change.busy();
        let Some(draft) = &mut self.draft else {
            return;
        };
        ui.add_enabled_ui(!busy, |ui| {
            let kinds = KINDS.map(|kind| (kind, kind_label(kind).to_string()));
            if parts::select(ui, theme, editing, "entry-kind", &mut draft.kind, kinds) {
                draft.value.clear();
                forget(ui.ctx());
            }
            ui.add_enabled_ui(draft.kept.is_none(), |ui| {
                parts::field(ui, theme, editing, "Name", &mut draft.name, 1);
            });
            if draft.kind == ProjectSecretKind::Secret {
                let id = value_id();
                parts::secret_field(ui, theme, editing, id, "Value", &mut draft.value);
                parts::note(
                    ui,
                    theme,
                    "A Secret is one line of text. Once saved, its value is never shown again.",
                );
                if draft.keeps_value() {
                    parts::note(ui, theme, "Leave blank to keep the current value.");
                }
            } else {
                parts::field(ui, theme, editing, "Value", &mut draft.value, 1);
            }
            let label = "Description";
            parts::field(ui, theme, editing, label, &mut draft.description, 2);
            let label = "Allowed commands (one per line)";
            parts::field(ui, theme, editing, label, &mut draft.commands, 3);
            parts::note(
                ui,
                theme,
                "The whole command must match. Tsumugi asks the first time and again if the \
                 folder or a file named in the command changes. ~ and $NAME are not expanded.",
            );
        });
        let mut cancel = false;
        let mut save = None;
        ui.horizontal(|ui| {
            cancel = parts::button(ui, theme, Weight::Plain, "Cancel", !busy);
            let ready = !busy && draft.is_ready();
            if parts::button(ui, theme, Weight::Primary, "Save", ready) {
                save = Some(draft.save(project));
            }
        });
        match save {
            Some(Ok(ask)) => {
                self.change.send(draw.state, env, ask);
                forget(ui.ctx());
            }
            Some(Err(text)) => draw.out.push(tsumugi_core::msg::Msg::Notice(text)),
            None => {}
        }
        if cancel {
            self.cancel(ui.ctx());
        }
    }
}
