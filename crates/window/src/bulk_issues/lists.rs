use std::collections::HashMap;

use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_core::sidebar::Panel;
use tsumugi_core::tree::{self, TreeView, nav::Item};
use tsumugi_model::{EnvironmentId, Key, LocalIssue, github::Listing};

use super::{
    DialogState, FOCUS_SHEET_LIST, Group, Issue, KeyAction, ListFocus, Scope, Selection, Target,
    issue_item, key_action,
};
use crate::bridge::AppCtx;
use crate::components::Button;

pub(crate) struct TreeRows {
    pub items: HashMap<Item, (Group, Issue)>,
    pub group: Option<Group>,
    pub rows: Vec<Issue>,
}

pub(crate) fn tree_rows(
    view: &TreeView,
    hosts: &tsumugi_core::host::Hosts,
    checked_group: Option<&Group>,
) -> TreeRows {
    let mut facts = HashMap::new();
    let mut ordered = Vec::new();
    for item in view.rows() {
        let Some(id) = issue_item(item) else { continue };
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
            Item::Project(_, project) | Item::ProjectPart(_, project, _) => Scope::Project(project.clone()),
            Item::GitHub(_, root, Listing::Issues)
            | Item::GitHubItem(_, root, Listing::Issues, _)
            | Item::GitHubFailed(_, root, Listing::Issues) => Scope::Directory(root.clone()),
            _ => {
                let Item::InTask(id, _) = selected else { return None };
                return ordered.iter().find_map(|(item, group, _)| {
                    matches!(item.own(), Item::Task(env, task) if task == id && env == selected.environment()).then(|| group.clone())
                });
            }
        };
        Some(Group { environment: selected.environment().clone(), scope })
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

impl TreeRows {
    pub fn reconcile(&self, selection: Signal<Selection>) {
        reconcile(selection, self.group.as_ref(), &self.rows);
    }
}

fn reconcile(mut selection: Signal<Selection>, group: Option<&Group>, rows: &[Issue]) {
    let mut next = selection.peek().clone();
    next.reconcile(group, rows);
    if next != *selection.peek() {
        selection.set(next);
    }
}

pub(crate) fn tree_key(app: AppCtx, key: &Key) -> bool {
    let mut selection = app.bulk_tree;
    if app.sidebar.peek().panel != Panel::Tree
        || !matches!(key.key.as_str(), " " | "*" | "Escape" | "F2")
    {
        return false;
    }
    let view = app.tree.peek();
    let TreeRows { items, group, rows } =
        tree_rows(&view, &app.hosts.peek(), selection.peek().group());
    let issue = view.selected.as_ref().and_then(|row| items.get(row));
    let selected = !selection.peek().is_empty();
    match key_action(key, false, !rows.is_empty(), issue.is_some(), selected) {
        Some(KeyAction::Toggle) => {
            if let Some((group, issue)) = issue {
                selection.write().toggle(group, &issue.id);
            }
        }
        Some(KeyAction::All) => {
            if let Some(group) = group {
                selection.write().select_all(&group, &rows);
            }
        }
        Some(KeyAction::Clear) => selection.write().clear(),
        Some(KeyAction::Menu) => {
            if let Some(group) = group {
                menu(app, selection, group, &rows);
            }
        }
        _ => return false,
    }
    true
}

pub(crate) fn tree_controls(selection: &Selection, group: &Group) -> bool {
    selection.group() == Some(group)
}

#[derive(Clone, Copy)]
pub(crate) enum RowSelection {
    Select,
    Toggle,
}

impl RowSelection {
    pub(crate) fn click(ctrl: bool, meta: bool) -> Option<Self> {
        (ctrl || meta).then_some(Self::Toggle)
    }

    fn apply(self, selection: &mut Selection, group: &Group, id: &str) {
        if matches!(self, Self::Toggle) || !selection.contains(group, id) {
            selection.toggle(group, id);
        }
    }

    pub(crate) fn run(self, app: AppCtx, item: Item) {
        let mut selection = app.bulk_tree;
        let rows = tree_rows(&app.tree.peek(), &app.hosts.peek(), None);
        let Some((group, issue)) = rows.items.get(&item) else {
            return;
        };
        app.dispatch(Msg::TreeCursor(item));
        self.apply(&mut selection.write(), group, &issue.id);
    }
}

pub(crate) fn tree_checkbox(app: AppCtx, item: Item, group: Group, issue: Issue) -> Element {
    let mut selection = app.bulk_tree;
    if !tree_controls(&selection.read(), &group) {
        return rsx! {};
    }
    rsx! {
        Checkbox {
            label: issue.label(), tree: true,
            checked: selection.read().contains(&group, &issue.id),
            ontoggle: move |_| {
                if app.sidebar.peek().panel != Panel::Tree {
                    app.dispatch(Msg::SidebarPanel(Panel::Tree));
                }
                app.dispatch(Msg::TreeCursor(item.clone()));
                selection.write().toggle(&group, &issue.id);
            }
        }
    }
}

fn menu(app: AppCtx, selection: Signal<Selection>, group: Group, rows: &[Issue]) {
    let rows = selection.peek().ordered(&group, rows);
    if !rows.is_empty() {
        let from = if selection == app.bulk_tree {
            ListFocus::Tree
        } else if let Some(sheet) = app.overlays.peek().local_issues.as_ref() {
            ListFocus::Sheet(sheet.place.clone())
        } else {
            return;
        };
        let mut dialog = app.bulk_issues;
        let link = app.exact_link(&group.environment);
        dialog.set(Some(DialogState::Menu(Target {
            group,
            rows,
            selection,
            from,
            link,
        })));
    }
}

#[component]
pub(crate) fn ActionsBar(group: Group, rows: Vec<Issue>, selection: Signal<Selection>) -> Element {
    let app = use_context::<AppCtx>();
    let count = selection.read().ordered(&group, &rows).len();
    let mut selection = selection;
    let (all_group, all_rows) = (group.clone(), rows.clone());
    rsx! {
        div { class: "issue-selection-bar", role: "group", aria_label: "Issue selection",
            span { role: "status", "{count} selected" }
            Button { kind: "compact", title: "Select visible issues in this group (*)", disabled: rows.is_empty(), onclick: move |_| {
                selection.write().select_all(&all_group, &all_rows);
            }, "Select all" }
            if count > 0 {
                Button { kind: "compact", title: "Clear issue selection (Escape)", onclick: move |_| selection.write().clear(), "Clear" }
                Button { kind: "compact", title: "Selected issue actions (F2)", onclick: move |_| menu(app, selection, group.clone(), &rows), "Actions…" }
            }
        }
    }
}

#[component]
pub(crate) fn Checkbox(
    label: String,
    checked: bool,
    #[props(default)] tree: bool,
    ontoggle: EventHandler<()>,
) -> Element {
    rsx! {
        input { r#type: "checkbox", class: "issue-selection-checkbox",
            aria_label: "Select issue {label}", checked,
            "data-tree-issue-checkbox": tree.then_some("true"),
            tabindex: if tree { "-1" } else { "0" },
            onmousedown: move |e| {if tree { e.stop_propagation(); }},
            onclick: move |e| e.stop_propagation(),
            onchange: move |_| ontoggle.call(())
        }
    }
}

fn sheet_group(environment: &EnvironmentId, issue: &LocalIssue) -> Group {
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
pub(crate) struct SheetList {
    pub group: Option<Group>,
    pub rows: Vec<Issue>,
    pub cursor: Option<String>,
    pub(super) cursor_group: Option<Group>,
}

impl SheetList {
    pub fn new(
        environment: &EnvironmentId,
        cursor: Option<String>,
        issues: &[LocalIssue],
        checked_group: Option<&Group>,
    ) -> Self {
        let visible = || issues.iter().filter(|issue| !issue.hidden);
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

    pub(super) fn move_cursor(&self, issues: &[LocalIssue], down: bool) -> Option<String> {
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

    pub(super) fn toggle_cursor(&self, selection: &mut Selection) {
        if let (Some(group), Some(id)) = (&self.cursor_group, &self.cursor) {
            selection.toggle(group, id);
        }
    }

    pub fn reconcile(&self, selection: Signal<Selection>) {
        reconcile(selection, self.group.as_ref(), &self.rows);
    }
}

pub(crate) fn focus_sheet_list() {
    document::eval(FOCUS_SHEET_LIST);
}

#[component]
pub(crate) fn SheetKeys(
    environment: EnvironmentId,
    issues: Vec<LocalIssue>,
    cursor: Signal<Option<String>>,
    selection: Signal<Selection>,
) -> Element {
    let app = use_context::<AppCtx>();
    let mut cursor = cursor;
    let mut selection = selection;
    let list = SheetList::new(
        &environment,
        cursor.read().clone(),
        &issues,
        selection.read().group(),
    );
    let keydown = move |event: KeyboardEvent| {
        let Some(key) = crate::keys::of_field(&event) else {
            return;
        };
        let list = SheetList::new(
            &environment,
            cursor.peek().clone(),
            &issues,
            selection.peek().group(),
        );
        let Some(action) = key_action(
            &key,
            true,
            !list.rows.is_empty(),
            list.cursor.is_some(),
            !selection.peek().is_empty(),
        ) else {
            return;
        };
        event.prevent_default();
        event.stop_propagation();
        match action {
            KeyAction::Next | KeyAction::Previous => {
                let next = list.move_cursor(&issues, action == KeyAction::Next);
                if let Some(next) = next {
                    cursor.set(Some(next));
                }
            }
            KeyAction::Toggle => list.toggle_cursor(&mut selection.write()),
            KeyAction::All => {
                if let Some(group) = list.group {
                    selection.write().select_all(&group, &list.rows);
                }
            }
            KeyAction::Clear => selection.write().clear(),
            KeyAction::Menu => {
                if let Some(group) = list.group {
                    menu(app, selection, group, &list.rows);
                }
            }
        }
    };
    rsx! {
        div { class: "issue-list-controls",
            button {
                r#type: "button",
                id: "local-issue-list-keys",
                class: "button compact issue-list-focus",
                title: "Move with j/k, toggle with Space",
                onclick: move |_| focus_sheet_list(),
                onkeydown: keydown,
                "Issue list"
            }
            if let Some(group) = list.group && !list.rows.is_empty() {
                ActionsBar { group, rows: list.rows, selection }
            }
        }
    }
}

pub(crate) fn sheet_checkbox(
    environment: &EnvironmentId,
    issue: &LocalIssue,
    mut cursor: Signal<Option<String>>,
    mut selection: Signal<Selection>,
) -> Element {
    let group = sheet_group(environment, issue);
    let issue = Issue::from(issue);
    rsx! {
        Checkbox {
            label: issue.label(), checked: selection.read().contains(&group, &issue.id),
            ontoggle: move |_| {
                cursor.set(Some(issue.id.clone()));
                selection.write().toggle(&group, &issue.id);
                focus_sheet_list();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modified_click_toggles_menu_and_hold_select_and_plain_click_opens() {
        let group = Group {
            environment: EnvironmentId::new("local"),
            scope: Scope::Project("a".into()),
        };
        let mut selection = Selection::default();
        assert!(RowSelection::click(false, false).is_none());
        for (ctrl, meta) in [(true, false), (false, true)] {
            let click = RowSelection::click(ctrl, meta).unwrap();
            click.apply(&mut selection, &group, "1");
            assert!(selection.contains(&group, "1"));
            click.apply(&mut selection, &group, "1");
            assert!(selection.is_empty());
        }
        for _ in 0..2 {
            RowSelection::Select.apply(&mut selection, &group, "1");
            assert!(selection.contains(&group, "1"));
        }
    }

    #[test]
    fn tree_controls_follow_only_the_checked_group_and_vanish_on_last_untick_or_clear() {
        let group = Group {
            environment: EnvironmentId::new("local"),
            scope: Scope::Project("a".into()),
        };
        let other = Group {
            scope: Scope::Project("b".into()),
            ..group.clone()
        };
        let mut selected = Selection::default();
        assert!(!tree_controls(&selected, &group));
        selected.toggle(&group, "1");
        assert!(tree_controls(&selected, &group));
        assert!(!tree_controls(&selected, &other));
        selected.toggle(&group, "1");
        assert!(!tree_controls(&selected, &group));
        selected.toggle(&group, "1");
        selected.clear();
        assert!(!tree_controls(&selected, &group));
    }
}
