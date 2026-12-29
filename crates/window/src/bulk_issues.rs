//! Selection and batches of local issues in the desktop lists.

use std::rc::Rc;

use tsumugi_core::overlay::LocalIssues;
use tsumugi_core::tree::Place;
use tsumugi_model::EnvironmentId;

use dioxus::prelude::Signal;

mod dialog;
mod lists;

pub(crate) use dialog::BulkIssueDialog;
pub(crate) use lists::{
    ActionsBar, RowSelection, SheetKeys, focus_sheet_list, reconcile_list, reconcile_tree,
    sheet_checkbox, tree_checkbox, tree_controls, tree_key, tree_rows,
};
pub(crate) use tsumugi_window_shared::bulk_issues::{
    Action, Group, Issue, KeyAction, Outcome, Plan, Scope, Selection, SheetList, draft_text,
    issue_item, key_action, numbers, sheet_group,
};

pub(crate) const FOCUS_SHEET_LIST: &str =
    "document.getElementById('local-issue-list-keys')?.focus();";

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ListFocus {
    Tree,
    Sheet(Place),
}

impl ListFocus {
    pub(crate) fn script(
        &self,
        in_tree: bool,
        sheet: Option<&LocalIssues>,
    ) -> Option<&'static str> {
        match self {
            Self::Tree if in_tree => Some("document.getElementById('tsumugi-keys')?.focus();"),
            Self::Sheet(place)
                if sheet.is_some_and(|sheet| {
                    sheet.place == *place && sheet.selected.is_none() && !sheet.leader
                }) =>
            {
                Some(
                    "(document.getElementById('local-issue-list-keys') ?? document.getElementById('local-issue-title'))?.focus();",
                )
            }
            _ => None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Target {
    group: Group,
    rows: Vec<Issue>,
    selection: Signal<Selection>,
    from: ListFocus,
    link: Option<Rc<crate::link::Link>>,
}

impl PartialEq for Target {
    fn eq(&self, other: &Self) -> bool {
        self.group == other.group
            && self.rows == other.rows
            && self.selection == other.selection
            && self.from == other.from
            && match (&self.link, &other.link) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

#[derive(Clone)]
pub(crate) enum DialogState {
    Menu(Target),
    Bot(Target, Option<String>),
    Priority(Target),
    Confirm(Target, Plan),
    Working,
    Results(EnvironmentId, Vec<(Issue, Outcome)>, ListFocus),
}

#[cfg(test)]
mod tests;
