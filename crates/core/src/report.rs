//! The sheet a scheduled run's report is read in.

use tsumugi_model::{EnvironmentId, Report};
use tsumugi_protocol::WorkSnapshot;

use crate::actions::Action;
use crate::effect::Effect;
use crate::msg::Msg;
use crate::state::ViewState;
use crate::viewers::Scroll;
use crate::{content, update};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportSheet {
    pub environment: EnvironmentId,
    /// The report as it was listed; its words are read apart.
    pub report: Report,
}

/// Where a report came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The session that wrote it, by its id in the tree.
    Session(String),
    Issue(String),
}

/// The session that wrote `report` while it is listed, or else the issue it
/// came from while it exists.
pub fn source(work: Option<&WorkSnapshot>, report: &Report) -> Option<Source> {
    let tree = &work?.tree;
    if let Some(session) = report.written_in(tree.sessions()) {
        return Some(Source::Session(session.id.clone()));
    }
    let issue = report.issue.as_ref()?;
    tree.local_issues
        .iter()
        .any(|i| i.id == *issue)
        .then(|| Source::Issue(issue.clone()))
}

pub(crate) fn open(state: &mut ViewState, environment: EnvironmentId, report: Report) {
    state.overlays.menu = None;
    state.overlays.report = Some(ReportSheet {
        environment,
        report,
    });
}

/// Open the report `id` of those `environment` lists.
pub(crate) fn show(state: &mut ViewState, environment: EnvironmentId, id: u64) -> Vec<Effect> {
    let report = state
        .hosts
        .work(&environment)
        .and_then(|work| work.tree.reports.iter().find(|r| r.id == id).cloned());
    if let Some(report) = report {
        open(state, environment, report);
    }
    Vec::new()
}

/// Put the sheet away for what the report it shows came from.
pub(crate) fn follow(state: &mut ViewState) -> Vec<Effect> {
    let Some(ReportSheet {
        environment,
        report,
    }) = state.overlays.report.clone()
    else {
        return Vec::new();
    };
    let Some(source) = source(state.hosts.work(&environment), &report) else {
        return Vec::new();
    };
    state.overlays.report = None;
    match source {
        Source::Session(id) => content::show_session(state, environment, id),
        Source::Issue(id) => update::step(state, Msg::LocalIssueShow(environment, id)),
    }
}

/// A key while the sheet is open.
pub(crate) fn act(state: &mut ViewState, action: Option<Action>) -> Vec<Effect> {
    let scroll = |scroll| vec![Effect::ScrollReport(scroll)];
    match action {
        Some(Action::OverlayClose) => {
            state.overlays.report = None;
            Vec::new()
        }
        Some(Action::OverlayChoose) => follow(state),
        Some(Action::OverlayDown) => scroll(Scroll::Lines(1)),
        Some(Action::OverlayUp) => scroll(Scroll::Lines(-1)),
        Some(Action::ScrollHalfDown) => scroll(Scroll::HalfPages(1)),
        Some(Action::ScrollHalfUp) => scroll(Scroll::HalfPages(-1)),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
