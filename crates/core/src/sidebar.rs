//! The sidebar's independent directory and agent-family views.
use std::collections::{BTreeMap, BTreeSet};

use tsumugi_model::{EnvironmentId, Session};

use crate::host::Hosts;
use crate::standing::{self, Standing};
use crate::tree::{self, Sweep};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Panel {
    #[default]
    Tree,
    Agents,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Identity {
    Session(String),
    Parent(String),
    /// The heading of the project of this id; none for that of the sessions
    /// of no project.
    Project(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeKey {
    pub environment: EnvironmentId,
    pub identity: Identity,
}

impl NodeKey {
    pub fn session(environment: EnvironmentId, id: impl Into<String>) -> Self {
        Self {
            environment,
            identity: Identity::Session(id.into()),
        }
    }
}

/// The sessions counted as they are marked ([`Standing`]): those that need
/// the user, whether for a dialog or for a reply, together; those whose turn
/// ended with a report with the idle; a program that exited with the failed;
/// and those asleep apart.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    pub starting: usize,
    pub working: usize,
    pub background: usize,
    pub waiting: usize,
    pub idle: usize,
    pub failed: usize,
    /// Asleep: nothing runs for them.
    pub resting: usize,
}

impl Counts {
    pub fn active(&self) -> usize {
        self.starting + self.working + self.background
    }
    pub fn total(&self) -> usize {
        self.active() + self.waiting + self.idle + self.failed + self.resting
    }
    fn add_standing(&mut self, standing: &Standing) {
        match standing.word {
            "starting" => self.starting += 1,
            "working" => self.working += 1,
            "background" => self.background += 1,
            "waiting" => self.waiting += 1,
            "failed" | "exited" => self.failed += 1,
            "hibernated" => self.resting += 1,
            _ => self.idle += 1,
        }
    }
    fn add(&mut self, other: &Self) {
        self.starting += other.starting;
        self.working += other.working;
        self.background += other.background;
        self.waiting += other.waiting;
        self.idle += other.idle;
        self.failed += other.failed;
        self.resting += other.resting;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub key: NodeKey,
    /// The name a project's heading says; none on any other row.
    pub heading: Option<String>,
    pub session: Option<Session>,
    /// How the session is marked; none for a parent no longer listed.
    pub standing: Option<Standing>,
    pub parent: Option<NodeKey>,
    pub depth: usize,
    pub children: usize,
    pub counts: Counts,
    pub open: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sidebar {
    pub panel: Panel,
    pub selected: Option<NodeKey>,
    pub collapsed: BTreeSet<NodeKey>,
    pub filter: String,
    pub filtering: bool,
    pub totals: Counts,
    /// The row the cursor came to and that is not shown yet, none within for
    /// one that shows nothing.
    pub(crate) due: Option<Option<tree::nav::Item>>,
    /// How often the cursor moved, to tell its last move from those before.
    pub(crate) moves: u64,
    rows: Vec<Row>,
    all: Vec<Row>,
    built: Option<BuiltFrom>,
}

type BuiltFrom = (
    Vec<(EnvironmentId, Option<crate::host::Revision>)>,
    String,
    BTreeSet<NodeKey>,
);

impl Sidebar {
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The cursor goes to `key`, unfolding the family it hangs in. Under a
    /// filter that leaves it out, or for a session the panel does not list,
    /// it stays where it was.
    pub(crate) fn select_shown(&mut self, key: NodeKey) {
        if !self.all.iter().any(|row| row.key == key)
            || (!self.filter.is_empty() && !self.rows.iter().any(|row| row.key == key))
        {
            return;
        }
        let mut at = self.all.iter().find(|row| row.key == key);
        while let Some(parent) = at.and_then(|row| row.parent.as_ref()) {
            self.collapsed.remove(parent);
            at = self.all.iter().find(|row| row.key == *parent);
        }
        self.selected = Some(key);
    }
    pub(crate) fn rebuild(&mut self, hosts: &Hosts) {
        let from = (
            hosts
                .each()
                .map(|(e, h)| (e.clone(), h.versioned_work().map(|(revision, _)| revision)))
                .collect(),
            self.filter.clone(),
            self.collapsed.clone(),
        );
        if self.built.as_ref() == Some(&from) {
            return;
        }
        self.built = Some(from);
        let projects = projects::Projects::of(hosts);
        let mut owners = BTreeMap::new();
        let mut nodes = BTreeMap::new();
        let mut identities: BTreeMap<_, Vec<NodeKey>> = BTreeMap::new();
        self.totals = Counts::default();
        for (environment, host) in hosts.each() {
            let listed = tree::listed(host.work.as_ref());
            let replies = tree::replies(host.work.as_ref());
            for (workspace, worktree, session) in listed.workspaces.iter().flat_map(|ws| {
                ws.worktrees
                    .iter()
                    .flat_map(move |wt| wt.sessions.iter().map(move |s| (ws, wt, s)))
            }) {
                let key = NodeKey::session(environment.clone(), &session.id);
                if nodes.contains_key(&key) {
                    continue;
                }
                let owner = projects.owner(environment, &workspace.root, &worktree.worktree.path);
                owners.insert(key.clone(), owner);
                let standing = standing::of(session, replies);
                self.totals.add_standing(&standing);
                if let Some(id) = session.delegation {
                    identities
                        .entry((environment.clone(), id))
                        .or_default()
                        .push(key.clone());
                }
                nodes.insert(
                    key.clone(),
                    Row {
                        key,
                        heading: None,
                        session: Some(session.clone()),
                        standing: Some(standing),
                        parent: None,
                        depth: 0,
                        children: 0,
                        counts: Counts::default(),
                        open: true,
                    },
                );
            }
        }
        let mut parents = BTreeMap::new();
        for (key, row) in &nodes {
            let live = |id| match identities
                .get(&(key.environment.clone(), id))
                .map(Vec::as_slice)
            {
                Some([parent]) => Some(parent.clone()),
                _ => None,
            };
            let parent = match row.session.as_ref() {
                // A task's leader hangs under the session that holds its
                // reports; with none listed it stays at the top, and the row
                // names its requester, so no placeholder stands for it.
                Some(Session {
                    requester: Some(requester),
                    ..
                }) => requester.holder.and_then(live),
                session => session.and_then(|s| s.parent).map(|id| {
                    live(id).unwrap_or_else(|| NodeKey {
                        environment: key.environment.clone(),
                        identity: Identity::Parent(id.to_string()),
                    })
                }),
            };
            parents.insert(key.clone(), parent);
        }
        for parent in parents.values().flatten() {
            nodes.entry(parent.clone()).or_insert_with(|| Row {
                key: parent.clone(),
                heading: None,
                session: None,
                standing: None,
                parent: None,
                depth: 0,
                children: 0,
                counts: Counts::default(),
                open: true,
            });
        }
        let mut children: BTreeMap<NodeKey, Vec<NodeKey>> = BTreeMap::new();
        let mut ordered: Vec<_> = nodes.keys().cloned().collect();
        ordered.sort_by_key(|key| {
            let session = nodes[key].session.as_ref();
            (
                key.environment.clone(),
                session.and_then(|s| s.started_ms).unwrap_or_default(),
                session.map(|s| s.name.to_lowercase()).unwrap_or_default(),
                key.clone(),
            )
        });
        for key in &ordered {
            if let Some(parent) = parents.get(key).and_then(Option::as_ref) {
                children
                    .entry(parent.clone())
                    .or_default()
                    .push(key.clone());
            }
        }
        self.all.clear();
        let mut visited = BTreeSet::new();
        // Real roots first; a remaining cycle gets one deterministic root.
        for (environment, _) in hosts.each() {
            let in_environment = || ordered.iter().filter(|key| &key.environment == environment);
            let mut families = Vec::new();
            for key in in_environment()
                .filter(|k| parents.get(*k).is_none_or(Option::is_none))
                .chain(in_environment())
            {
                let mut family = Vec::new();
                append(key, None, 0, &nodes, &children, &mut visited, &mut family);
                if !family.is_empty() {
                    families.push(family);
                }
            }
            projects.group(environment, families, &owners, &mut self.all);
        }
        let mut keep = BTreeSet::new();
        let filter = self.filter.to_lowercase();
        for row in &self.all {
            let matches = filter.is_empty()
                || row.session.as_ref().is_some_and(|s| {
                    [
                        s.name.clone(),
                        s.id.clone(),
                        s.code.as_ref().map(ToString::to_string).unwrap_or_default(),
                        s.cwd.to_string_lossy().into_owned(),
                        s.agent.label().to_owned(),
                    ]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&filter))
                });
            if matches {
                let mut at = Some(&row.key);
                while let Some(key) = at {
                    if !keep.insert(key.clone()) {
                        break;
                    }
                    at = self
                        .all
                        .iter()
                        .find(|r| &r.key == key)
                        .and_then(|r| r.parent.as_ref());
                }
            }
        }
        let before = std::mem::take(&mut self.rows);
        let mut hidden = None;
        for row in &self.all {
            // A heading stands a level above the sessions it heads.
            let level = row.heading.as_ref().map_or(row.depth + 1, |_| 0);
            if hidden.is_some_and(|hidden| level > hidden) {
                continue;
            }
            hidden = None;
            if !keep.contains(&row.key) {
                continue;
            }
            let mut row = row.clone();
            row.open =
                row.children > 0 && (!self.collapsed.contains(&row.key) || !filter.is_empty());
            if row.children > 0 && !row.open {
                hidden = Some(level);
            }
            self.rows.push(row);
        }
        let selected = self.selected.as_ref().and_then(|key| {
            if self.rows.iter().any(|r| &r.key == key) {
                return Some(key.clone());
            }
            let at = before.iter().position(|r| &r.key == key)?;
            let parent = &before[at].parent;
            let visible: BTreeSet<_> = self
                .rows
                .iter()
                .filter(|row| filter.is_empty() || row.heading.is_none())
                .map(|row| &row.key)
                .collect();
            let mut nearby = before[at + 1..].iter().chain(before[..at].iter().rev());
            nearby
                .clone()
                .find(|row| &row.parent == parent && visible.contains(&row.key))
                .map(|row| &row.key)
                .or_else(|| {
                    // Folding a whole family can hide the immediate parent too.
                    let mut ancestor = parent.as_ref()?;
                    for row in before[..at].iter().rev() {
                        if &row.key == ancestor {
                            if visible.contains(ancestor) {
                                return Some(ancestor);
                            }
                            ancestor = row.parent.as_ref()?;
                        }
                    }
                    None
                })
                .or_else(|| {
                    nearby
                        .find(|row| visible.contains(&row.key))
                        .map(|row| &row.key)
                })
                .cloned()
        });
        self.selected = selected.or_else(|| {
            let first = self.rows.iter().find(|r| r.heading.is_none());
            first.or(self.rows.first()).map(|r| r.key.clone())
        });
    }
}

fn append(
    key: &NodeKey,
    parent: Option<&NodeKey>,
    depth: usize,
    nodes: &BTreeMap<NodeKey, Row>,
    children: &BTreeMap<NodeKey, Vec<NodeKey>>,
    visited: &mut BTreeSet<NodeKey>,
    rows: &mut Vec<Row>,
) -> Option<Counts> {
    if !visited.insert(key.clone()) {
        return None;
    }
    let mut row = nodes[key].clone();
    row.parent = parent.cloned();
    row.depth = depth;
    if let Some(standing) = &row.standing {
        row.counts.add_standing(standing);
    }
    let at = rows.len();
    rows.push(row);
    for child in children.get(key).into_iter().flatten() {
        if let Some(counts) = append(child, Some(key), depth + 1, nodes, children, visited, rows) {
            rows[at].children += 1;
            rows[at].counts.add(&counts);
        }
    }
    Some(rows[at].counts.clone())
}

pub(crate) fn switch(
    state: &mut crate::state::ViewState,
    panel: Panel,
) -> Vec<crate::effect::Effect> {
    // The keys coming into a panel, from elsewhere or from the sidebar's
    // other panel, find its cursor on what the focused window shows.
    let entering =
        state.sidebar.panel != panel || state.content.focus != crate::content::Area::Sidebar;
    switch_with(state, panel, entering)
}

/// Switch to `panel` with its cursor where it was just put, as revealing a
/// row there does.
pub(crate) fn switch_to_selected(
    state: &mut crate::state::ViewState,
    panel: Panel,
) -> Vec<crate::effect::Effect> {
    switch_with(state, panel, false)
}

fn switch_with(
    state: &mut crate::state::ViewState,
    panel: Panel,
    entering: bool,
) -> Vec<crate::effect::Effect> {
    use crate::effect::Effect;
    if state.sidebar.panel != panel {
        state.overlays.rename = None;
        state.overlays.naming = None;
    }
    state.sidebar.panel = panel;
    state.content.focus = crate::content::Area::Sidebar;
    if entering {
        follow_shown(state);
    }
    state.console.pending.clear();
    let mut effects = crate::chrome::panels::show(
        &mut state.chrome.panels,
        crate::chrome::panels::layout::Side::Sidebar,
    );
    if state.tree.filtering || state.sidebar.filtering {
        state.tree.filtering = false;
        state.sidebar.filtering = false;
        effects.push(Effect::FilterFocus(false));
    }
    effects
}

/// The keys have come into the sidebar from elsewhere: the cursor of the
/// panel in view goes to the row of what the focused window shows.
pub(crate) fn follow_shown(state: &mut crate::state::ViewState) {
    match state.sidebar.panel {
        Panel::Tree => tree::follow_shown(state),
        Panel::Agents => {
            let Some(crate::content::Tab::Session(environment, id)) = state.content.active() else {
                return;
            };
            let key = NodeKey::session(environment.clone(), id);
            state.sidebar.select_shown(key);
        }
    }
}

/// The sidebar row commands act on, independently of the other tab's cursor.
/// The details panel gone into from Agents goes on telling of its row.
pub fn selected(state: &crate::state::ViewState) -> Option<tree::nav::Item> {
    use crate::content::Area;
    let from_sidebar = match state.content.focus {
        Area::Sidebar => true,
        Area::Details => state.details.sidebar_tab.is_some(),
        _ => false,
    };
    if from_sidebar && state.sidebar.panel == Panel::Agents {
        let key = state.sidebar.selected.as_ref()?;
        match &key.identity {
            Identity::Session(id) => Some(tree::nav::Item::Session(
                key.environment.clone(),
                id.clone(),
            )),
            Identity::Parent(_) | Identity::Project(_) => None,
        }
    } else {
        state.tree.selected.clone()
    }
}

/// Agent bindings replace directory bindings, including those of a hidden file.
pub fn contexts(
    panel: Panel,
    area: crate::content::Area,
    mut contexts: Vec<crate::keymap::Context>,
) -> Vec<crate::keymap::Context> {
    use crate::keymap::Context;
    if panel == Panel::Agents && area == crate::content::Area::Sidebar {
        contexts.retain(|context| *context != Context::Filer);
        for context in &mut contexts {
            if *context == Context::Tree {
                *context = Context::Agents;
            }
        }
    }
    contexts
}

pub(crate) fn press(
    state: &mut crate::state::ViewState,
    action: &crate::actions::Action,
) -> Option<Vec<crate::effect::Effect>> {
    use crate::actions::Action;
    use crate::content::{Area, Opening};
    if state.content.focus != Area::Sidebar || state.sidebar.panel != Panel::Agents {
        return None;
    }
    let before = state.sidebar.selected.clone();
    let view = &mut state.sidebar;
    let at = view
        .selected
        .as_ref()
        .and_then(|key| view.rows.iter().position(|r| &r.key == key))
        .unwrap_or_default();
    match action {
        Action::CursorGo if view.rows.get(at).is_some_and(|r| r.heading.is_some()) => {
            let key = view.rows[at].key.clone();
            toggle(view, key);
        }
        Action::TreeFoldOthers => fold_headings(view, at, Sweep::Others),
        Action::TreeFoldAll => fold_headings(view, at, Sweep::All),
        Action::TreeUnfoldAll => fold_headings(view, at, Sweep::Unfold),
        Action::AgentsReveal => {
            if let Some(tree::nav::Item::Session(environment, id)) = selected(state)
                && tree::reveal_session(
                    &mut state.tree,
                    &environment,
                    tree::listed(state.hosts.work(&environment)),
                    tree::listed_projects(state.hosts.own().work.as_ref()),
                    &id,
                )
            {
                return Some(switch_to_selected(state, Panel::Tree));
            }
        }
        Action::CursorDown | Action::CursorUp | Action::CursorFirst | Action::CursorLast => {
            if !view.rows.is_empty() {
                let last = view.rows.len() - 1;
                let at = match action {
                    Action::CursorDown => (at + 1).min(last),
                    Action::CursorUp => at.saturating_sub(1),
                    Action::CursorLast => last,
                    _ => 0,
                };
                view.selected = Some(view.rows[at].key.clone());
            }
        }
        Action::AgentsCollapse | Action::CursorFold => {
            if let Some(row) = view.rows.get(at) {
                if row.children > 0 && row.open {
                    view.collapsed.insert(row.key.clone());
                } else if let Some(parent) = &row.parent {
                    view.selected = Some(parent.clone());
                }
            }
        }
        Action::AgentsExpand => {
            if let Some(row) = view.rows.get(at) {
                if row.children > 0 {
                    if row.open {
                        view.selected = view.rows.get(at + 1).map(|r| r.key.clone());
                    } else {
                        view.collapsed.remove(&row.key);
                    }
                } else if let Some(item) = selected(state) {
                    return Some(crate::content::open_row(
                        state,
                        item,
                        Some(Opening::Existing),
                        true,
                    ));
                }
            }
        }
        _ => return None,
    }
    if state.sidebar.selected != before {
        let row = selected(state);
        return Some(preview_soon(state, row));
    }
    Some(Vec::new())
}

/// Show `row` once the cursor rests on it: a held key passes many rows, and
/// showing each would hold the cursor back.
pub(crate) fn preview_soon(
    state: &mut crate::state::ViewState,
    row: Option<tree::nav::Item>,
) -> Vec<crate::effect::Effect> {
    state.sidebar.moves += 1;
    state.sidebar.due = Some(row);
    vec![crate::effect::Effect::PreviewSoon(state.sidebar.moves)]
}

/// Show the row the cursor rests on, if it is not shown yet.
pub(crate) fn preview_due(state: &mut crate::state::ViewState) -> Vec<crate::effect::Effect> {
    match state.sidebar.due.take() {
        Some(Some(row)) => crate::content::preview_row(state, &row),
        _ => Vec::new(),
    }
}

/// Whether `msg` leaves the row the cursor came to waiting to be shown:
/// anything else the user does acts on what the cursor is on, so it is shown
/// first.
pub(crate) fn passes_rows(msg: &crate::msg::Msg) -> bool {
    use crate::actions::Action;
    use crate::msg::Msg;
    use tree::Key;
    matches!(
        msg,
        Msg::PreviewDue(_)
            | Msg::TerminalSignal { .. }
            | Msg::Host { .. }
            | Msg::Key { .. }
            | Msg::BoardClock(_)
            | Msg::TreeKey(Key::Down | Key::Up | Key::First | Key::Last)
            | Msg::Perform {
                action: Action::CursorDown
                    | Action::CursorUp
                    | Action::CursorFirst
                    | Action::CursorLast
                    | Action::FilerDown
                    | Action::FilerUp,
                ..
            }
    )
}

pub(crate) fn toggle(view: &mut Sidebar, key: NodeKey) {
    if view.rows.iter().any(|r| r.key == key && r.children > 0) && !view.collapsed.remove(&key) {
        view.collapsed.insert(key);
    }
}

/// [`tree::fold_top`] on the headings, for the cursor on the row at `at`.
fn fold_headings(view: &mut Sidebar, at: usize, sweep: Sweep) {
    let under = view.rows.get(at).and_then(|row| {
        view.rows[..=at]
            .iter()
            .rev()
            .find(|r| r.heading.is_some() && r.key.environment == row.key.environment)
            .map(|r| r.key.clone())
    });
    for row in view.rows.iter().filter(|r| r.heading.is_some()) {
        let open = match sweep {
            Sweep::Others => under.as_ref() == Some(&row.key),
            Sweep::All => false,
            Sweep::Unfold => true,
        };
        if open {
            view.collapsed.remove(&row.key);
        } else {
            view.collapsed.insert(row.key.clone());
        }
    }
    if sweep == Sweep::All && under.is_some() {
        view.selected = under;
    }
}

mod projects;

#[cfg(test)]
mod tests;
