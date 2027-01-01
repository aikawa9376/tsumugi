//! Broadcast remembers the tab that was armed, never its recipients.
use super::{Area, Tab, worktrees::TabGroup};
use crate::{chrome::status_line, effect::Effect, overlay, state::ViewState, tree};
use tsumugi_model::TerminalProgram;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Scope {
    group: Option<TabGroup>,
    tab: u64,
}

pub fn enabled(view: &ViewState) -> bool {
    view.console.broadcast.is_some()
}

pub fn targets(view: &ViewState) -> Vec<&Tab> {
    let Some(tab) = view.content.windows.current() else {
        return vec![];
    };
    if tab.zoomed()
        || view.console.broadcast.as_ref().is_some_and(|scope| {
            scope.tab != tab.key() || scope.group != view.content.layouts.shown_of
        })
    {
        return vec![];
    }
    tab.visible_windows()
        .into_iter()
        .filter_map(|window| {
            let Tab::Terminal(env, id) = &window.shows else {
                return None;
            };
            let host = view.hosts.get(env)?;
            if host.failed() {
                return None;
            }
            tree::terminals(host.work.as_ref())
                .iter()
                .any(|t| {
                    t.id == *id && !t.floating && t.program == TerminalProgram::Shell && t.running()
                })
                .then_some(&window.shows)
        })
        .collect()
}

pub fn accepts_input(view: &ViewState) -> bool {
    enabled(view)
        && view.content.focus == Area::Console
        && !view.floating.focused
        && overlay::holder(view).is_none()
        && !view.console.reading
        && view
            .content
            .active()
            .is_some_and(|tab| targets(view).contains(&tab))
}

pub(crate) fn toggle(view: &mut ViewState) -> Vec<Effect> {
    if view.console.broadcast.take().is_none() {
        if targets(view).len() < 2 {
            return status_line::notice(
                &mut view.chrome.status,
                "Broadcast needs two visible live shells".into(),
            );
        }
        view.console.broadcast = view.content.windows.current().map(|tab| Scope {
            group: view.content.layouts.shown_of.clone(),
            tab: tab.key(),
        });
    }
    vec![]
}

pub(crate) fn disarm(view: &mut ViewState) -> Vec<Effect> {
    if view.console.broadcast.take().is_some() {
        return status_line::notice(&mut view.chrome.status, "Broadcast input turned off".into());
    }
    vec![]
}

pub(crate) fn settle(view: &mut ViewState) -> Vec<Effect> {
    if enabled(view) && targets(view).len() < 2 {
        disarm(view)
    } else {
        vec![]
    }
}
