//! Asking a project for a task: a short title and the request, with no
//! directory, which the work host keeps.
use crate::{
    forms::parts::{self, Pending},
    sidebar::Draw,
};
use eframe::egui::{self, RichText};
use tsumugi_core::{
    attach::{Input, with_references},
    msg::Msg,
    overlay::NewTask,
    state::ViewState,
};
use tsumugi_model::{
    EnvironmentId, NewLocalIssue, SessionId, TryAs,
    project::{TASK_TITLE_CHARS, task_title},
};
use tsumugi_protocol::Ask;
use tsumugi_window_shared::launch::with_profile;

pub(super) struct Open {
    environment: EnvironmentId,
    project: String,
    id: String,
    title: String,
    request: String,
    leader: TryAs,
    worker: TryAs,
    bot: Option<String>,
    sending: Pending,
    pub editing: bool,
    focus: bool,
}

impl Open {
    /// What was left unsent when the sheet was last put away comes back.
    pub fn new(view: &ViewState, asked: &NewTask) -> Self {
        let kept = view
            .overlays
            .drafts
            .task(&asked.environment, &asked.project);
        Self {
            environment: asked.environment.clone(),
            project: asked.project.clone(),
            id: kept.id.unwrap_or_else(|| SessionId::new().to_string()),
            title: kept.title,
            request: kept.body,
            leader: TryAs::default(),
            worker: TryAs::default(),
            bot: None,
            sending: Pending::default(),
            editing: false,
            focus: true,
        }
    }

    pub fn is_for(&self, asked: &NewTask) -> bool {
        self.environment == asked.environment && self.project == asked.project
    }

    fn keep(&self, out: &mut Vec<Msg>) {
        out.push(Msg::TaskDraft {
            environment: self.environment.clone(),
            project: self.project.clone(),
            id: self.id.clone(),
            title: self.title.clone(),
            body: self.request.clone(),
        });
    }

    pub fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>, asked: &NewTask) {
        if self.sending.done() {
            // Sent: nothing is left to come back to.
            self.id = SessionId::new().to_string();
            self.title.clear();
            self.request.clear();
            self.keep(draw.out);
            draw.out.push(Msg::AttachClear(Input::NewTask));
            draw.out.push(Msg::NewTaskClose);
        }
        let work = draw.state.view.hosts.work(&self.environment);
        let name = work
            .and_then(|w| w.tree.projects.iter().find(|p| p.id == self.project))
            .map(|p| crate::emoji::plain(&p.name))
            .unwrap_or_default();
        self.editing = false;
        let title = format!("New Task · {name}");
        let closed = parts::Sheet::new("new-task", &title).show(
            ctx,
            draw,
            |ui, draw| self.body(ui, draw, asked),
            |ui, draw| parts::closes(ui, draw),
        );
        if closed {
            draw.out.push(Msg::NewTaskClose);
        }
    }

    fn body(&mut self, ui: &mut egui::Ui, draw: &mut Draw<'_>, asked: &NewTask) {
        let theme = draw.theme;
        let free = !self.sending.busy();
        let editing = &mut self.editing;
        parts::note(
            ui,
            theme,
            "Name the task shortly and say what it is. Its leader finds the repositories it needs.",
        );
        let typed = self.title.trim().chars().count();
        let ink = if typed > TASK_TITLE_CHARS {
            theme.var("--fail")
        } else {
            theme.var("--text-3")
        };
        let mut changed = false;
        ui.add_enabled_ui(free, |ui| {
            let title = parts::field(ui, theme, editing, "Title", &mut self.title, 1);
            if std::mem::take(&mut self.focus) {
                title.request_focus();
            }
            let count = format!("{typed}/{TASK_TITLE_CHARS}");
            ui.label(RichText::new(count).size(12.).color(ink));
            let request = parts::field(ui, theme, editing, "Request", &mut self.request, 8);
            changed = draw
                .state
                .editors
                .form_issue(Input::NewTask, &request, &mut self.request)
                || title.changed()
                || request.changed();
            parts::attachments(ui, draw, Input::NewTask);
            if asked.start {
                let env = &self.environment;
                parts::bot(ui, draw, editing, env, &self.project, &mut self.bot);
                let roles = [("Leader", &mut self.leader), ("Worker", &mut self.worker)];
                parts::launches(ui, draw, editing, env, roles);
            }
        });
        if changed {
            self.keep(draw.out);
        }
        self.sending.status(ui, theme);
        let trimmed = task_title(&self.title).map(str::to_owned);
        let label = if !asked.start {
            "Save issue"
        } else if free {
            "Start task"
        } else {
            "Starting…"
        };
        parts::to_right(ui, "actions", |ui| {
            if parts::button(ui, theme, parts::Weight::Plain, "Close", true) {
                draw.out.push(Msg::NewTaskClose);
            }
            let ready = free && trimmed.is_some();
            if parts::button(ui, theme, parts::Weight::Primary, label, ready)
                && let Some(title) = trimmed.clone()
            {
                self.send(draw, asked, title);
            }
        });
    }

    fn send(&mut self, draw: &Draw<'_>, asked: &NewTask, title: String) {
        let view = &draw.state.view;
        let settings = view
            .hosts
            .settings(&self.environment, &view.config.settings);
        let default = settings.profile_of(settings.default_agent()).id.clone();
        let new = NewLocalIssue {
            id: self.id.clone(),
            dir: Default::default(),
            title,
            body: with_references(&self.request, &asked.attached),
            project: Some(self.project.clone()),
            priority: Default::default(),
            after: Vec::new(),
            bot: self.bot.clone(),
        };
        let ask = if asked.start {
            Ask::StartTask {
                issue: new,
                launch: with_profile(self.leader.clone(), &default),
                worker: with_profile(self.worker.clone(), &default),
            }
        } else {
            Ask::CreateLocalIssue(new)
        };
        self.sending.send(draw.state, &self.environment, ask);
    }
}
