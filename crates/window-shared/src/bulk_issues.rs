//! Selection and batches of local issues, and the list a sheet moves through.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;

use tsumugi_core::content::Tab;
use tsumugi_core::host::Hosts;
use tsumugi_core::tree::{self, TreeView, nav::Item};
use tsumugi_model::{
    EnvironmentId, Key, LocalIssue, LocalIssueState, Priority, bot::Bot, github::Listing,
    project::Project,
};
use tsumugi_protocol::{Answer, Ask};

use crate::link::{NOT_SENT, refusal};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Project(String),
    Directory(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub environment: EnvironmentId,
    pub scope: Scope,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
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
    pub fn label(&self) -> String {
        if self.number == 0 {
            self.id.clone()
        } else {
            format!("#{}", self.number)
        }
    }
}

pub fn issue_item(item: &Item) -> Option<&str> {
    match item.own() {
        Item::Task(_, id) | Item::LocalIssue(_, _, id) => Some(id),
        _ => None,
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Selection {
    pub group: Option<Group>,
    ids: HashSet<String>,
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn group(&self) -> Option<&Group> {
        self.group.as_ref().filter(|_| !self.is_empty())
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn reconcile(&mut self, group: Option<&Group>, rows: &[Issue]) {
        if self.group.as_ref() != group {
            self.clear();
        } else {
            let visible: HashSet<_> = rows.iter().map(|row| row.id.as_str()).collect();
            self.ids.retain(|id| visible.contains(id.as_str()));
        }
    }

    pub fn select_all(&mut self, group: &Group, rows: &[Issue]) {
        self.group = Some(group.clone());
        self.ids = rows.iter().map(|row| row.id.clone()).collect();
    }

    pub fn toggle(&mut self, group: &Group, id: &str) {
        if self.group.as_ref() != Some(group) {
            self.clear();
            self.group = Some(group.clone());
        }
        if !self.ids.remove(id) {
            self.ids.insert(id.into());
        }
    }

    pub fn contains(&self, group: &Group, id: &str) -> bool {
        self.group.as_ref() == Some(group) && self.ids.contains(id)
    }

    pub fn ordered(&self, group: &Group, rows: &[Issue]) -> Vec<Issue> {
        let mut seen = HashSet::new();
        rows.iter()
            .filter(|row| self.contains(group, &row.id) && seen.insert(&row.id))
            .cloned()
            .collect()
    }
}

pub fn numbers(rows: &[Issue]) -> String {
    let mut seen = HashSet::new();
    rows.iter()
        .filter(|issue| issue.number != 0 && seen.insert(issue.number))
        .map(Issue::label)
        .collect::<Vec<_>>()
        .join("、")
}

pub fn draft_text(rows: &[Issue]) -> String {
    format!("{} を進めてください。", numbers(rows))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Next,
    Previous,
    Toggle,
    All,
    Clear,
    Menu,
}

pub fn key_action(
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
pub enum Action {
    Hide,
    Priority(Priority),
    Done,
    Close,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Hide => "Hide",
            Self::Priority(_) => "Change priority",
            Self::Done => "Mark done",
            Self::Close => "Close issues",
        }
    }

    pub fn explanation(self) -> String {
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

    pub fn ask(self, id: String) -> Ask {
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
pub struct Plan {
    pub action: Action,
    pub rows: Vec<(Issue, Option<String>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Succeeded,
    Failed(String),
    Unknown(String),
    Skipped(String),
}

impl Plan {
    pub fn new(action: Action, rows: Vec<Issue>) -> Self {
        let rows = rows
            .into_iter()
            .map(|issue| {
                let reason = action.ineligible(&issue);
                (issue, reason)
            })
            .collect();
        Self { action, rows }
    }

    pub fn refresh(&mut self, live: &[LocalIssue]) {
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

    pub fn eligible(&self) -> usize {
        self.rows
            .iter()
            .filter(|(_, reason)| reason.is_none())
            .count()
    }

    pub async fn run<F, R>(self, mut send: F) -> Vec<(Issue, Outcome)>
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
                    Some(Answer::Failed { text }) if text != NOT_SENT => Outcome::Failed(text),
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
                        Outcome::Unknown(refusal(answer))
                    }
                }
            };
            results.push((issue, outcome));
        }
        results
    }
}

pub fn sheet_group(environment: &EnvironmentId, issue: &LocalIssue) -> Group {
    let scope = issue.project.as_ref().map_or_else(
        || Scope::Directory(issue.dir.clone()),
        |project| Scope::Project(project.clone()),
    );
    Group {
        environment: environment.clone(),
        scope,
    }
}

#[derive(Clone, PartialEq)]
pub struct SheetList {
    pub group: Option<Group>,
    pub rows: Vec<Issue>,
    pub cursor: Option<String>,
    pub cursor_group: Option<Group>,
}

impl SheetList {
    pub fn new(
        environment: &EnvironmentId,
        cursor: Option<String>,
        issues: &[LocalIssue],
        checked_group: Option<&Group>,
    ) -> Self {
        let issues: Vec<_> = issues.iter().filter(|issue| !issue.hidden).collect();
        Self::of(environment, cursor, &issues, checked_group)
    }

    /// As [`SheetList::new`], of the rows a list draws, in its order.
    pub fn of(
        environment: &EnvironmentId,
        cursor: Option<String>,
        issues: &[&LocalIssue],
        checked_group: Option<&Group>,
    ) -> Self {
        let visible = || issues.iter().copied();
        let active = cursor
            .and_then(|id| visible().find(|issue| issue.id == id))
            .or_else(|| visible().next());
        let cursor_group = active.map(|issue| sheet_group(environment, issue));
        let group = checked_group
            .filter(|group| &group.environment == environment)
            .or(cursor_group.as_ref())
            .cloned();
        let rows = visible()
            .filter(|issue| Some(sheet_group(environment, issue)) == group)
            .map(Issue::from)
            .collect();
        let cursor = active.map(|issue| issue.id.clone());
        Self {
            group,
            rows,
            cursor,
            cursor_group,
        }
    }

    pub fn move_cursor(&self, issues: &[LocalIssue], down: bool) -> Option<String> {
        let cursor = self.cursor.as_ref()?;
        let mut visible = issues.iter().filter(|issue| !issue.hidden);
        let next = if down {
            visible.find(|issue| &issue.id == cursor)?;
            visible.next()
        } else {
            visible.rfind(|issue| &issue.id == cursor)?;
            visible.next_back()
        };
        next.map(|issue| issue.id.clone())
    }

    pub fn toggle_cursor(&self, selection: &mut Selection) {
        if let (Some(group), Some(id)) = (&self.cursor_group, &self.cursor) {
            selection.toggle(group, id);
        }
    }
}

#[derive(Default)]
pub struct TreeRows {
    pub items: HashMap<Item, (Group, Issue)>,
    pub group: Option<Group>,
    pub rows: Vec<Issue>,
}

impl TreeRows {
    pub fn reconcile(&self, selection: &mut Selection) {
        selection.reconcile(self.group.as_ref(), &self.rows);
    }
}

pub fn tree_rows(view: &TreeView, hosts: &Hosts, checked_group: Option<&Group>) -> TreeRows {
    let mut facts = HashMap::new();
    let mut ordered = Vec::new();
    for item in view.rows() {
        let Some(id) = issue_item(item) else {
            continue;
        };
        let environment = item.environment();
        let issues = facts.entry(environment).or_insert_with(|| {
            tree::listed_issues(hosts.work(environment))
                .iter()
                .filter(|issue| !issue.hidden)
                .map(|issue| (issue.id.as_str(), issue))
                .collect::<HashMap<_, _>>()
        });
        let Some(issue) = issues.get(id).copied() else {
            continue;
        };
        let scope = match &issue.project {
            Some(id) => Scope::Project(id.clone()),
            None => Scope::Directory(
                tree::nav::issue_workspace(tree::listed(hosts.work(environment)), &issue.dir)
                    .unwrap_or(&issue.dir)
                    .to_owned(),
            ),
        };
        ordered.push((
            item,
            Group {
                environment: environment.clone(),
                scope,
            },
            Issue::from(issue),
        ));
    }
    let checked_group = checked_group.filter(|group| {
        view.selected
            .as_ref()
            .is_none_or(|row| row.environment() == &group.environment)
    });
    let group = checked_group.cloned().or_else(|| {
        let selected = view.selected.as_ref()?;
        if let Some((_, group, _)) = ordered.iter().find(|(item, ..)| *item == selected) {
            return Some(group.clone());
        }
        let scope = match selected.own() {
            Item::Project(_, project) | Item::ProjectPart(_, project, _) => {
                Scope::Project(project.clone())
            }
            Item::GitHub(_, root, Listing::Issues)
            | Item::GitHubItem(_, root, Listing::Issues, _)
            | Item::GitHubFailed(_, root, Listing::Issues) => Scope::Directory(root.clone()),
            _ => {
                let Item::InTask(id, _) = selected else {
                    return None;
                };
                return ordered.iter().find_map(|(item, group, _)| {
                    matches!(item.own(), Item::Task(env, task) if task == id && env == selected.environment())
                        .then(|| group.clone())
                });
            }
        };
        Some(Group {
            environment: selected.environment().clone(),
            scope,
        })
    });
    let rows = ordered
        .iter()
        .filter(|(_, here, _)| group.as_ref() == Some(here))
        .map(|(_, _, issue)| issue.clone())
        .collect();
    let items = ordered
        .into_iter()
        .map(|(item, group, issue)| (item.clone(), (group, issue)))
        .collect();
    TreeRows { items, group, rows }
}

pub fn tree_controls(selection: &Selection, group: &Group) -> bool {
    selection.group() == Some(group)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowSelection {
    Select,
    Toggle,
}

impl RowSelection {
    pub fn click(ctrl: bool, meta: bool) -> Option<Self> {
        (ctrl || meta).then_some(Self::Toggle)
    }

    pub fn apply(self, selection: &mut Selection, group: &Group, id: &str) {
        if matches!(self, Self::Toggle) || !selection.contains(group, id) {
            selection.toggle(group, id);
        }
    }
}

pub fn projects<'a>(group: &Group, projects: &'a [Project]) -> impl Iterator<Item = &'a Project> {
    projects.iter().filter(move |project| {
        !project.archived
            && !project.bots.is_empty()
            && match &group.scope {
                Scope::Project(id) => project.id == *id,
                Scope::Directory(_) => true,
            }
    })
}

pub fn home_tab(
    environment: &EnvironmentId,
    tree: &tsumugi_model::Tree,
    bot: &Bot,
    terminal: &str,
) -> Option<Tab> {
    tree::nav::home_chats(tree, bot)
        .iter()
        .any(|id| id == terminal)
        .then(|| Tab::Session(environment.clone(), terminal.into()))
}

#[cfg(test)]
mod tests;
