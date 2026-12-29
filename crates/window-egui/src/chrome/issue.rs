//! The local issue the core has open, and the Markdown of a description;
//! the sheet itself is in `issues/`.
use crate::sidebar::Draw;
use eframe::egui;
use tsumugi_model::LocalIssue;

/// The issue the core has open to be read.
pub fn open(view: &tsumugi_core::state::ViewState) -> Option<&LocalIssue> {
    let sheet = view.overlays.local_issues.as_ref()?;
    let id = sheet.selected.as_ref()?;
    let work = view.hosts.work(&sheet.place.environment)?;
    work.tree.local_issues.iter().find(|i| i.id == *id)
}

pub(crate) fn body(ui: &mut egui::Ui, text: &str, draw: &mut Draw<'_>) {
    crate::markdown::show(ui, text, 14.5, draw)
}

/// Resolve against the sheet's environment even if another machine has focus.
pub(crate) fn named(
    view: &tsumugi_core::state::ViewState,
    number: u64,
) -> Option<(&tsumugi_model::EnvironmentId, &LocalIssue)> {
    let env = &view.overlays.local_issues.as_ref()?.place.environment;
    let issue = tsumugi_core::tree::listed_issues(view.hosts.work(env))
        .iter()
        .find(|i| number != 0 && i.number == number)?;
    Some((env, issue))
}
