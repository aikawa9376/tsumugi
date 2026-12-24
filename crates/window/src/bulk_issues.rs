//! Selection and batches of local issues in the desktop lists.

use std::collections::HashSet;
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;

use tsumugi_core::overlay::LocalIssues;
use tsumugi_core::tree::{Place, nav::Item};
use tsumugi_model::{EnvironmentId, Key, LocalIssue, LocalIssueState, Priority};
use tsumugi_protocol::{Answer, Ask};

use dioxus::prelude::Signal;

mod dialog;
mod lists;

pub(crate) use dialog::BulkIssueDialog;
pub(crate) use lists::{
    ActionsBar, RowSelection, SheetKeys, SheetList, focus_sheet_list, sheet_checkbox,
    tree_checkbox, tree_controls, tree_key, tree_rows,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Scope {
    Project(String),
    Directory(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Group {
    pub environment: EnvironmentId,
    pub scope: Scope,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Issue {
    pub id: String,
    pub number: u64,
    pub state: LocalIssueState,
}

impl From<&LocalIssue> for Issue {
    fn from(issue: &LocalIssue) -> Self {
        Self {
            id: issue.id.clone(),
            number: issue.number,
            state: issue.state,
        }
    }
}

impl Issue {
    fn label(&self) -> String {
        if self.number == 0 {
            self.id.clone()
        } else {
            format!("#{}", self.number)
        }
    }
}

pub(crate) fn issue_item(item: &Item) -> Option<&str> {
    match item.own() {
        Item::Task(_, id) | Item::LocalIssue(_, _, id) => Some(id),
        _ => None,
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Selection {
    group: Option<Group>,
    ids: HashSet<String>,
}

impl Selection {
    pub(crate) fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub(crate) fn group(&self) -> Option<&Group> {
        self.group.as_ref().filter(|_| !self.is_empty())
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    fn reconcile(&mut self, group: Option<&Group>, rows: &[Issue]) {
        if self.group.as_ref() != group {
            self.clear();
        } else {
            let visible: HashSet<_> = rows.iter().map(|row| row.id.as_str()).collect();
            self.ids.retain(|id| visible.contains(id.as_str()));
        }
    }

    fn select_all(&mut self, group: &Group, rows: &[Issue]) {
        self.group = Some(group.clone());
        self.ids = rows.iter().map(|row| row.id.clone()).collect();
    }

    pub(crate) fn toggle(&mut self, group: &Group, id: &str) {
        if self.group.as_ref() != Some(group) {
            self.clear();
            self.group = Some(group.clone());
        }
        if !self.ids.remove(id) {
            self.ids.insert(id.into());
        }
    }

    pub(crate) fn contains(&self, group: &Group, id: &str) -> bool {
        self.group.as_ref() == Some(group) && self.ids.contains(id)
    }

    fn ordered(&self, group: &Group, rows: &[Issue]) -> Vec<Issue> {
        let mut seen = HashSet::new();
        rows.iter()
            .filter(|row| self.contains(group, &row.id) && seen.insert(&row.id))
            .cloned()
            .collect()
    }
}

pub(crate) fn numbers(rows: &[Issue]) -> String {
    let mut seen = HashSet::new();
    rows.iter()
        .filter(|issue| issue.number != 0 && seen.insert(issue.number))
        .map(Issue::label)
        .collect::<Vec<_>>()
        .join("、")
}

fn draft_text(rows: &[Issue]) -> String {
    format!("{} を進めてください。", numbers(rows))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyAction {
    Next,
    Previous,
    Toggle,
    All,
    Clear,
    Menu,
}

pub(crate) fn key_action(
    key: &Key,
    in_sheet_list: bool,
    has_group: bool,
    has_issue: bool,
    has_selection: bool,
) -> Option<KeyAction> {
    if key.alt || key.ctrl || key.meta || (key.shift && key.key != "*") {
        return None;
    }
    match key.key.as_str() {
        "j" | "ArrowDown" if in_sheet_list => Some(KeyAction::Next),
        "k" | "ArrowUp" if in_sheet_list => Some(KeyAction::Previous),
        " " if has_issue => Some(KeyAction::Toggle),
        "*" if has_group => Some(KeyAction::All),
        "Escape" if has_selection => Some(KeyAction::Clear),
        "F2" if has_selection => Some(KeyAction::Menu),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Hide,
    Priority(Priority),
    Done,
    Close,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Hide => "Hide",
            Self::Priority(_) => "Change priority",
            Self::Done => "Mark done",
            Self::Close => "Close issues",
        }
    }

    fn explanation(self) -> String {
        match self {
            Self::Hide => "Hide the eligible issues from both the desktop and Android lists. Only their visibility changes.".into(),
            Self::Priority(priority) => format!("Set the eligible issues to {} priority.", priority.word()),
            Self::Done => "Mark the eligible issues as completed. Issues waiting for them can proceed once their other dependencies are settled.".into(),
            Self::Close => "Mark the eligible issues as abandoned. Issues waiting for them can proceed once their other dependencies are settled.".into(),
        }
    }

    fn ineligible(self, issue: &Issue) -> Option<String> {
        let state = issue.state;
        let eligible = match self {
            Self::Hide => state.can_hide(),
            Self::Priority(_) => true,
            Self::Done | Self::Close => state.can_close(),
        };
        (!eligible).then(|| {
            format!(
                "Cannot {} while {}",
                self.label().to_lowercase(),
                state.word()
            )
        })
    }

    pub(crate) fn ask(self, id: String) -> Ask {
        match self {
            Self::Hide => Ask::HideLocalIssue { id, hidden: true },
            Self::Priority(priority) => Ask::OrderLocalIssue {
                id,
                priority: Some(priority),
                after: None,
                expected_after: None,
            },
            Self::Done => Ask::DoneLocalIssue { id },
            Self::Close => Ask::CloseLocalIssue { id },
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    action: Action,
    rows: Vec<(Issue, Option<String>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    Succeeded,
    Failed(String),
    Unknown(String),
    Skipped(String),
}

impl Plan {
    pub(crate) fn new(action: Action, rows: Vec<Issue>) -> Self {
        let rows = rows
            .into_iter()
            .map(|issue| {
                let reason = action.ineligible(&issue);
                (issue, reason)
            })
            .collect();
        Self { action, rows }
    }

    fn refresh(&mut self, live: &[LocalIssue]) {
        for (issue, reason) in &mut self.rows {
            *reason = match live.iter().find(|row| row.id == issue.id) {
                Some(row) => {
                    issue.state = row.state;
                    if row.hidden {
                        Some("This issue has been hidden".into())
                    } else {
                        self.action.ineligible(issue)
                    }
                }
                None => Some("This issue is no longer listed".into()),
            };
        }
    }

    pub(crate) fn eligible(&self) -> usize {
        self.rows
            .iter()
            .filter(|(_, reason)| reason.is_none())
            .count()
    }

    pub(crate) async fn run<F, R>(self, mut send: F) -> Vec<(Issue, Outcome)>
    where
        F: FnMut(Ask) -> R,
        R: Future<Output = Option<Answer>>,
    {
        let mut stopped: Option<&str> = None;
        let mut results = Vec::with_capacity(self.rows.len());
        for (issue, reason) in self.rows {
            let outcome = if let Some(reason) = reason {
                Outcome::Skipped(reason)
            } else if let Some(reason) = stopped {
                Outcome::Skipped(reason.into())
            } else {
                match send(self.action.ask(issue.id.clone())).await {
                    Some(Answer::Done) => Outcome::Succeeded,
                    Some(Answer::Failed { text }) if text != crate::link::NOT_SENT => {
                        Outcome::Failed(text)
                    }
                    Some(Answer::Unconfirmed { text }) => {
                        stopped = Some("An earlier outcome needs to be checked");
                        Outcome::Unknown(text)
                    }
                    Some(Answer::Failed { .. }) | None => {
                        let reason = "The work connection is unavailable";
                        stopped = Some(reason);
                        Outcome::Skipped(reason.into())
                    }
                    Some(answer) => {
                        stopped = Some("An earlier outcome needs to be checked");
                        Outcome::Unknown(crate::link::refusal(answer))
                    }
                }
            };
            results.push((issue, outcome));
        }
        results
    }
}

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
