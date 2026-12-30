//! Making a project and changing one: its name and description, the
//! repositories it is made of, its secrets and its archive.
mod secrets;

use super::parts::{self, Pending, Weight};
use crate::{client::State, sidebar::Draw};
use eframe::egui::{self, RichText, Ui};
use std::{collections::VecDeque, path::PathBuf};
use tsumugi_core::{msg::Msg, overlay::ProjectSheet, tree};
use tsumugi_model::{EnvironmentId, SessionId, project::Project};
use tsumugi_protocol::{Ask, PROJECT_SECRETS};

pub use secrets::forget;

/// What follows once the host did all that was asked.
#[derive(Default, PartialEq, Eq)]
enum After {
    #[default]
    Nothing,
    Close,
    /// The repository's fields are emptied for the next.
    Added,
}

#[derive(Clone, Copy)]
enum Foot {
    Save,
    Archive,
    Close,
}

pub struct Form {
    pub opened: ProjectSheet,
    /// The name takes the keys once, as the sheet opens.
    fresh: bool,
    /// A new project's is made here, so that the repositories added while the
    /// sheet is open go to the project it made.
    id: String,
    filled: bool,
    name: String,
    description: String,
    dir: String,
    alias: String,
    /// The environment a repository is added from.
    place: EnvironmentId,
    change: Pending,
    /// What is asked once the host did the change under way.
    next: VecDeque<Ask>,
    after: After,
    /// Whether archiving is being asked about.
    asking: bool,
    secrets: secrets::Secrets,
}

impl Form {
    pub fn new(opened: ProjectSheet) -> Self {
        Self {
            id: opened
                .project
                .clone()
                .unwrap_or_else(|| SessionId::new().to_string()),
            place: opened.environment.clone(),
            opened,
            fresh: true,
            filled: false,
            name: String::new(),
            description: String::new(),
            dir: String::new(),
            alias: String::new(),
            change: Pending::default(),
            next: VecDeque::new(),
            after: After::Nothing,
            asking: false,
            secrets: Default::default(),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>, editing: &mut bool) {
        let state = draw.state;
        let env = self.opened.environment.clone();
        let kept: Option<Project> = state
            .view
            .hosts
            .work(&env)
            .and_then(|work| work.tree.projects.iter().find(|p| p.id == self.id).cloned());
        let made = kept.is_some();
        if !self.filled && (self.opened.project.is_none() || made) {
            self.filled = true;
            if let Some(project) = &kept {
                self.name = project.name.clone();
                self.description = project.description.clone();
            }
        }
        self.receive(state, draw);
        let title = if made {
            format!("Project · {}", crate::emoji::plain(&self.name))
        } else {
            "New Project".to_owned()
        };
        let busy = self.change.busy();
        let ready = !busy && !self.name.trim().is_empty();
        let archived = kept.as_ref().is_some_and(|p| p.archived);
        let mut pressed = None;
        let closed = parts::Sheet::new("project-sheet", &title).show(
            ctx,
            draw,
            |ui, draw| self.body(ui, draw, editing, kept.as_ref()),
            |ui, draw| {
                let theme = draw.theme;
                let save = if made { "Save" } else { "Make project" };
                if parts::button(ui, theme, Weight::Primary, save, ready) {
                    pressed = Some(Foot::Save);
                }
                if made {
                    let label = if archived {
                        "Unarchive project"
                    } else {
                        "Archive project"
                    };
                    if parts::button(ui, theme, Weight::Plain, label, !busy) {
                        pressed = Some(Foot::Archive);
                    }
                }
                if parts::button(ui, theme, Weight::Plain, "Close", true) {
                    pressed = Some(Foot::Close);
                }
                parts::closes(ui, draw);
            },
        );
        match pressed {
            Some(Foot::Save) => self.save(state, made),
            // A project brought back stays open, to be worked on.
            Some(Foot::Archive) if archived => self.archive(state, false),
            Some(Foot::Archive) => self.asking = true,
            Some(Foot::Close) => draw.out.push(Msg::ProjectSheetClose),
            None if closed => draw.out.push(Msg::ProjectSheetClose),
            None => {}
        }
    }

    fn receive(&mut self, state: &State, draw: &mut Draw<'_>) {
        if self.change.done() {
            if let Some(ask) = self.next.pop_front() {
                self.change.send(state, &self.opened.environment, ask);
                return;
            }
            match std::mem::take(&mut self.after) {
                After::Nothing => {}
                After::Close => draw.out.push(Msg::ProjectSheetClose),
                After::Added => {
                    self.dir.clear();
                    self.alias.clear();
                }
            }
        } else if !self.change.busy() {
            // Refused: what was to follow is not asked.
            self.next.clear();
        }
    }

    fn send(&mut self, state: &State, ask: Ask, after: After) {
        self.after = after;
        self.change.send(state, &self.opened.environment, ask);
    }

    fn save(&mut self, state: &State, made: bool) {
        let (id, name, description) =
            (self.id.clone(), self.name.clone(), self.description.clone());
        let ask = if made {
            Ask::EditProject {
                id,
                name,
                description,
            }
        } else {
            Ask::CreateProject {
                id,
                name,
                description,
            }
        };
        self.next.clear();
        // A project made of a project of its own takes its repository.
        if !made && let Some((there, root)) = self.opened.seed.clone() {
            self.next.push_back(Ask::AddProjectRepository {
                id: self.id.clone(),
                dir: root,
                alias: None,
                environment: (there != self.opened.environment).then(|| there.to_string()),
            });
        }
        self.send(state, ask, After::Nothing);
    }

    fn archive(&mut self, state: &State, archived: bool) {
        self.asking = false;
        let after = if archived {
            After::Close
        } else {
            After::Nothing
        };
        let id = self.id.clone();
        self.send(state, Ask::ArchiveProject { id, archived }, after);
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        editing: &mut bool,
        kept: Option<&Project>,
    ) {
        let (state, theme) = (draw.state, draw.theme);
        let env = self.opened.environment.clone();
        let busy = self.change.busy();
        ui.add_enabled_ui(!busy, |ui| {
            let typed = parts::field(ui, theme, editing, "Name", &mut self.name, 1);
            if std::mem::take(&mut self.fresh) {
                typed.request_focus();
            }
            if typed.changed() {
                ui.ctx().request_repaint();
            }
            let label = "Description";
            parts::field(ui, theme, editing, label, &mut self.description, 3);
        });
        if let Some(project) = kept {
            if self.asking && !project.archived {
                ui.label(format!("Archive {}?", project.name));
                parts::note(
                    ui,
                    theme,
                    "Its sessions keep running. It leaves the project tree and takes no new tasks.",
                );
                ui.horizontal(|ui| {
                    if parts::button(ui, theme, Weight::Plain, "Cancel", !busy) {
                        self.asking = false;
                    }
                    if parts::button(ui, theme, Weight::Danger, "Archive", !busy) {
                        self.archive(state, true);
                    }
                });
            }
            self.repositories(ui, draw, editing, project);
            let speaks = state
                .view
                .hosts
                .get(&env)
                .is_some_and(|host| super::speaks(&host.link, PROJECT_SECRETS));
            if speaks {
                let id = self.id.clone();
                self.secrets.show(ui, draw, editing, &env, &id);
            }
        }
        self.change.status(ui, theme);
    }

    fn repositories(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        editing: &mut bool,
        project: &Project,
    ) {
        let (state, theme) = (draw.state, draw.theme);
        let busy = self.change.busy();
        parts::section(ui, theme, "Repositories");
        parts::note(
            ui,
            theme,
            "Each by the name its tasks know it by. Taking one out keeps the repository and its \
             worktrees.",
        );
        if project.repositories.is_empty() {
            parts::note(ui, theme, "No repository yet.");
        }
        for member in &project.repositories {
            ui.push_id(&member.alias, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&member.alias).strong());
                    let path = member.path.display().to_string();
                    parts::note(ui, theme, &path);
                    if let Some(there) = &member.environment {
                        let name = state.name(&EnvironmentId::new(there));
                        parts::note(ui, theme, &name);
                    }
                    let out = parts::compact(ui, theme, "✕", !busy);
                    out.widget_info(|| {
                        let label = format!("Take {} out of the project", member.alias);
                        egui::WidgetInfo::labeled(egui::Role::Button, !busy, label)
                    });
                    if out.on_hover_text("Take it out of the project").clicked() {
                        let ask = Ask::RemoveProjectRepository {
                            id: self.id.clone(),
                            alias: member.alias.clone(),
                        };
                        self.next.clear();
                        self.send(state, ask, After::Nothing);
                    }
                });
            });
        }
        parts::note(ui, theme, "Add a repository by any directory of it");
        let places: Vec<(EnvironmentId, String)> = state
            .view
            .hosts
            .each()
            .map(|(e, _)| (e.clone(), state.name(e)))
            .collect();
        if places.len() > 1 {
            parts::select(ui, theme, editing, "place", &mut self.place, places);
        }
        parts::field(
            ui,
            theme,
            editing,
            "Directory (/path/to/repository)",
            &mut self.dir,
            1,
        );
        parts::field(
            ui,
            theme,
            editing,
            "Alias (its directory's name when empty)",
            &mut self.alias,
            1,
        );
        let ready = !busy && !self.dir.trim().is_empty();
        if parts::button(ui, theme, Weight::Primary, "Add repository", ready) {
            let typed = self.alias.trim().to_owned();
            let mut dir = PathBuf::from(self.dir.trim());
            let elsewhere = self.place != self.opened.environment;
            // Only that environment can say which workspace holds it.
            if elsewhere
                && let Some(workspace) =
                    tree::listed(state.view.hosts.work(&self.place)).workspace_of(&dir)
            {
                dir = workspace.root.clone();
            }
            let ask = Ask::AddProjectRepository {
                id: self.id.clone(),
                dir,
                alias: (!typed.is_empty()).then_some(typed),
                environment: elsewhere.then(|| self.place.to_string()),
            };
            self.next.clear();
            self.send(state, ask, After::Added);
        }
    }
}
