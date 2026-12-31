//! The form of a new issue, and the one that edits an open issue.
use super::{Change, Listed, Then};
use crate::{forms::parts, sidebar::Draw};
use eframe::egui::Ui;
use tsumugi_core::{
    attach::{Input, with_references},
    msg::Msg,
    overlay::LocalIssues,
    state::ViewState,
};
use tsumugi_model::{LocalIssue, NewLocalIssue, Priority, SessionId};
use tsumugi_protocol::Ask;
use tsumugi_window_shared::issues::priority_label;

pub(super) fn priorities() -> impl Iterator<Item = (Priority, String)> {
    Priority::ALL
        .into_iter()
        .map(|priority| (priority, priority_label(priority).to_string()))
}

pub(super) struct New {
    /// The id it is saved under, so that a lost answer does not make it twice.
    id: String,
    pub dir: String,
    title: String,
    body: String,
    priority: Priority,
    focus: bool,
    /// Whether its form shows; the list is read first.
    pub shown: bool,
}

impl New {
    /// What was left unsent when the sheet was last put away comes back.
    pub fn open(view: &ViewState, sheet: &LocalIssues) -> Self {
        let kept = view.overlays.drafts.issue();
        Self {
            id: kept.id.clone().unwrap_or_else(fresh),
            dir: sheet.place.worktree.to_string_lossy().into_owned(),
            title: kept.title.clone(),
            body: kept.body.clone(),
            priority: Priority::default(),
            focus: true,
            shown: !kept.title.is_empty() || !kept.body.is_empty(),
        }
    }

    /// Shows the form with the keys in its title.
    pub fn start(&mut self) {
        self.shown = true;
        self.focus = true;
    }

    fn keep(&self, out: &mut Vec<Msg>) {
        out.push(Msg::IssueDraft {
            id: self.id.clone(),
            title: self.title.clone(),
            body: self.body.clone(),
        });
    }

    /// The host saved it.
    pub fn sent(&mut self, out: &mut Vec<Msg>) {
        self.id = fresh();
        self.title.clear();
        self.body.clear();
        self.priority = Priority::default();
        self.shown = false;
        self.keep(out);
        out.push(Msg::AttachClear(Input::LocalIssue));
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        listed: &Listed<'_>,
        change: &mut Change,
        editing: &mut bool,
    ) {
        let theme = draw.theme;
        if !self.shown {
            ui.horizontal(|ui| {
                if parts::button(ui, theme, parts::Weight::Primary, "New issue…", true) {
                    self.start();
                }
                parts::note(ui, theme, "or press n");
            });
            return;
        }
        parts::section(ui, theme, "New issue");
        ui.add_enabled_ui(!change.busy(), |ui| {
            parts::field(ui, theme, editing, "Working directory", &mut self.dir, 1);
            let title = parts::field(ui, theme, editing, "Title", &mut self.title, 1);
            if std::mem::take(&mut self.focus) {
                title.request_focus();
                title.scroll_to_me(None);
            }
            let body = parts::field(ui, theme, editing, "Description", &mut self.body, 5);
            if draw
                .state
                .editors
                .form_issue(Input::LocalIssue, &body, &mut self.body)
                || title.changed()
                || body.changed()
            {
                self.keep(draw.out);
            }
            let id = "new-issue-priority";
            parts::select(ui, theme, editing, id, &mut self.priority, priorities());
            parts::attachments(ui, draw, Input::LocalIssue);
        });
        let ready = !change.busy() && !self.title.trim().is_empty() && !self.dir.trim().is_empty();
        let label = if change.busy() {
            "Saving…"
        } else {
            "Save issue"
        };
        let mut save = false;
        ui.horizontal(|ui| {
            save = parts::button(ui, draw.theme, parts::Weight::Primary, label, ready);
            let free = !change.busy();
            if parts::button(ui, draw.theme, parts::Weight::Plain, "Not now", free) {
                self.shown = false;
            }
        });
        if save {
            let new = NewLocalIssue {
                id: self.id.clone(),
                dir: self.dir.clone().into(),
                title: self.title.clone(),
                body: with_references(&self.body, &listed.sheet.attached),
                project: None,
                priority: self.priority,
                after: Vec::new(),
                bot: None,
            };
            let ask = Ask::CreateLocalIssue(new);
            change.send(draw.state, listed.env, ask, Then::Created);
        }
    }
}

fn fresh() -> String {
    SessionId::new().to_string()
}

/// The words of the issue being edited.
pub(super) struct Edit {
    pub id: String,
    title: String,
    body: String,
}

impl Edit {
    pub fn of(issue: &LocalIssue) -> Self {
        Self {
            id: issue.id.clone(),
            title: issue.title.clone(),
            body: issue.body.clone(),
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        listed: &Listed<'_>,
        change: &mut Change,
        editing: &mut bool,
    ) {
        let theme = draw.theme;
        ui.add_enabled_ui(!change.busy(), |ui| {
            parts::field(ui, theme, editing, "Title", &mut self.title, 1);
            let body = parts::field(ui, theme, editing, "Description", &mut self.body, 5);
            draw.state
                .editors
                .form_issue(Input::IssueEdit, &body, &mut self.body);
            parts::attachments(ui, draw, Input::IssueEdit);
        });
        ui.horizontal(|ui| {
            let theme = draw.theme;
            if parts::button(ui, theme, parts::Weight::Plain, "Cancel", !change.busy()) {
                draw.out.push(Msg::IssueEdit(None));
            }
            let ready = !change.busy() && !self.title.trim().is_empty();
            if parts::button(ui, theme, parts::Weight::Primary, "Save", ready) {
                let ask = Ask::EditLocalIssue {
                    id: self.id.clone(),
                    title: Some(self.title.clone()),
                    body: Some(with_references(&self.body, &listed.sheet.edit_attached)),
                };
                change.send(draw.state, listed.env, ask, Then::Edited);
            }
        });
    }
}
