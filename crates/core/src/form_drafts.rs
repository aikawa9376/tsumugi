//! What was typed in the Local Issues and New Task sheets, kept when the
//! sheet is put away so that closing one never costs the request being
//! written.

use std::collections::BTreeMap;
use std::path::PathBuf;

use tsumugi_model::EnvironmentId;

use crate::effect::Effect;
use crate::overlay::{LocalIssues, NewTask};
use crate::state::ViewState;

/// One request left unsent: the id it will be saved under, its words and
/// what is attached to it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    /// The id the request is saved under, so that sending it again after an
    /// answer was lost does not make it twice; none until something is typed.
    pub id: Option<String>,
    pub title: String,
    pub body: String,
    pub attached: Vec<PathBuf>,
}

impl Draft {
    fn is_empty(&self) -> bool {
        self.title.is_empty() && self.body.is_empty() && self.attached.is_empty()
    }
}

/// The unsent requests: one for the Local Issues sheet, wherever it was
/// opened, and one for each project's New Task.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Drafts {
    issue: Draft,
    tasks: BTreeMap<(EnvironmentId, String), Draft>,
}

impl Drafts {
    pub fn issue(&self) -> &Draft {
        &self.issue
    }

    pub fn task(&self, environment: &EnvironmentId, project: &str) -> Draft {
        self.tasks
            .get(&(environment.clone(), project.to_owned()))
            .cloned()
            .unwrap_or_default()
    }
}

/// The words of the issue sheet's form as they stand.
pub(crate) fn type_issue(state: &mut ViewState, id: String, title: String, body: String) {
    let draft = &mut state.overlays.drafts.issue;
    (draft.id, draft.title, draft.body) = (Some(id), title, body);
    forget_if_empty(&mut state.overlays.drafts.issue);
}

/// The words of `project`'s New Task form as they stand.
pub(crate) fn type_task(
    state: &mut ViewState,
    environment: EnvironmentId,
    project: String,
    (id, title, body): (String, String, String),
) {
    let draft = state
        .overlays
        .drafts
        .tasks
        .entry((environment.clone(), project.clone()))
        .or_default();
    (draft.id, draft.title, draft.body) = (Some(id), title, body);
    if draft.is_empty() {
        state.overlays.drafts.tasks.remove(&(environment, project));
    }
}

fn forget_if_empty(draft: &mut Draft) {
    if draft.is_empty() {
        *draft = Draft::default();
    }
}

/// The issue sheet opened with what was left in it.
pub(crate) fn show_issues(state: &mut ViewState, mut sheet: LocalIssues) -> Vec<Effect> {
    sheet.attached = state.overlays.drafts.issue.attached.clone();
    state.overlays.menu = None;
    state.overlays.local_issues = Some(sheet);
    Vec::new()
}

/// The New Task sheet of `project` opened with what was left in it.
pub(crate) fn open_task(
    state: &mut ViewState,
    environment: EnvironmentId,
    project: String,
    start: bool,
) {
    state.overlays.menu = None;
    let attached = state.overlays.drafts.task(&environment, &project).attached;
    state.overlays.new_task = Some(NewTask {
        environment,
        project,
        start,
        attached,
    });
}

/// The issue sheet put away, its attachments kept with its words.
pub(crate) fn put_away_issues(state: &mut ViewState) {
    let Some(sheet) = state.overlays.local_issues.take() else {
        return;
    };
    // A sheet opened on one issue or to hand issues over has no form.
    if sheet.selected.is_some() || sheet.leader {
        return;
    }
    let draft = &mut state.overlays.drafts.issue;
    draft.attached = sheet.attached;
    forget_if_empty(draft);
}

/// The New Task sheet put away, its attachments kept with its words.
pub(crate) fn put_away_task(state: &mut ViewState) {
    let Some(sheet) = state.overlays.new_task.take() else {
        return;
    };
    let key = (sheet.environment, sheet.project);
    let draft = state.overlays.drafts.tasks.entry(key.clone()).or_default();
    draft.attached = sheet.attached;
    if draft.is_empty() {
        state.overlays.drafts.tasks.remove(&key);
    }
}

#[cfg(test)]
mod tests;
