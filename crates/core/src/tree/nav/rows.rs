//! Building the rows the tree shows, and where each sits among them.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use tsumugi_model::files::Entry;
use tsumugi_model::github::{Listing, Repository};
use tsumugi_model::{EnvironmentId, TerminalProgram, TerminalSession, Tree, WorktreeNode};

use super::{Folds, Heading, Item, ProjectPart};
use crate::content::BrowserId;

/// A page of the browser of an environment, as the tree lists it: under the
/// Browser heading of the worktree it was opened in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub worktree: PathBuf,
    pub id: BrowserId,
}

/// Every item the tree of `environment` shows, top to bottom. Children of a
/// folded node are left out, `read` lists a directory's entries once it is
/// open, and `github` holds what is open on GitHub of each repository on it,
/// by its root. The sessions waiting on the user are not among them: the
/// tree view lists those of every environment after all the rest.
pub fn items(
    environment: &EnvironmentId,
    tree: &Tree,
    folds: &Folds,
    read: &dyn Fn(&Path) -> Vec<Entry>,
    github: &BTreeMap<PathBuf, Repository>,
) -> Vec<Item> {
    items_with_issues(environment, tree, folds, read, github, &[], &[])
}

/// The same tree with local issues alongside the repository's GitHub issues.
pub fn items_with_issues(
    environment: &EnvironmentId,
    tree: &Tree,
    folds: &Folds,
    read: &dyn Fn(&Path) -> Vec<Entry>,
    github: &BTreeMap<PathBuf, Repository>,
    issues: &[tsumugi_model::LocalIssue],
    pages: &[Page],
) -> Vec<Item> {
    let open = |item: &Item| folds.is_open(item);
    tree.workspaces
        .iter()
        .flat_map(|ws| {
            workspace_rows(
                environment,
                tree,
                ws,
                &open,
                read,
                github,
                issues,
                pages,
                &BTreeSet::new(),
            )
        })
        .collect()
}

/// Every row of `environment`'s tree under the projects that list it: each
/// project not archived of `projects`, with its tasks and its repositories,
/// then Personal with what none of them lists. A repository a project lists
/// after another is listed there again in [`Item::InProject`], folded apart.
/// The rows of the worktrees `hidden` names are left out: what runs in them
/// is still listed under their workspace's headings.
#[allow(clippy::too_many_arguments)]
pub fn items_organized(
    environment: &EnvironmentId,
    tree: &Tree,
    folds: &Folds,
    read: &dyn Fn(&Path) -> Vec<Entry>,
    github: &BTreeMap<PathBuf, Repository>,
    issues: &[tsumugi_model::LocalIssue],
    pages: &[Page],
    hidden: &BTreeSet<PathBuf>,
    projects: &[tsumugi_model::project::Project],
) -> Vec<Item> {
    let listed = |id: &str| projects.iter().any(|p| p.id == id && !p.archived);
    let tasks: Vec<&tsumugi_model::LocalIssue> = issues
        .iter()
        .filter(|issue| issue.project.as_deref().is_some_and(listed))
        .collect();
    let dirs: Vec<PathBuf> = tasks.iter().map(|task| task.dir.clone()).collect();
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for filed in tsumugi_model::project::file(tree, projects, &dirs) {
        let row = Item::Project(environment.clone(), filed.project.clone());
        let open = folds.is_open(&row);
        out.push(row);
        if !open {
            continue;
        }
        let mut shown = true;
        if filed.project != tsumugi_model::project::PERSONAL {
            out.extend(task_heading(
                environment,
                tree,
                folds,
                &filed.project,
                &tasks,
            ));
            let heading = Item::ProjectPart(
                environment.clone(),
                filed.project.clone(),
                ProjectPart::Repositories,
            );
            shown = folds.is_open(&heading);
            out.push(heading);
        }
        for root in &filed.roots {
            let Some(ws) = tree.workspaces.iter().find(|ws| &ws.root == root) else {
                continue;
            };
            // Kept as seen while folded, so the repository's row in a later
            // project stays the one folded apart from it.
            let first = seen.insert(root.clone());
            if !shown {
                continue;
            }
            let rows = if first {
                let open = |item: &Item| folds.is_open(item);
                workspace_rows(
                    environment,
                    tree,
                    ws,
                    &open,
                    read,
                    github,
                    issues,
                    pages,
                    hidden,
                )
            } else {
                let again = |item: Item| Item::InProject(filed.project.clone(), Box::new(item));
                let open = |item: &Item| folds.is_open(&again(item.clone()));
                workspace_rows(
                    environment,
                    tree,
                    ws,
                    &open,
                    read,
                    github,
                    issues,
                    pages,
                    hidden,
                )
                .into_iter()
                .map(again)
                .collect()
            };
            out.extend(rows);
        }
    }
    out
}

/// The rows of one workspace: its own, then, while `open` says it is,
/// what runs in it, what is open on GitHub of it and its worktrees.
#[allow(clippy::too_many_arguments)]
fn workspace_rows(
    environment: &EnvironmentId,
    tree: &Tree,
    ws: &tsumugi_model::WorkspaceNode,
    open: &dyn Fn(&Item) -> bool,
    read: &dyn Fn(&Path) -> Vec<Entry>,
    github: &BTreeMap<PathBuf, Repository>,
    issues: &[tsumugi_model::LocalIssue],
    pages: &[Page],
    hidden: &BTreeSet<PathBuf>,
) -> Vec<Item> {
    let mut out = Vec::new();
    let local = issues_in(tree, &ws.root, issues);
    let wi = Item::Workspace(environment.clone(), ws.root.clone());
    let ws_open = open(&wi);
    out.push(wi);
    if !ws_open {
        return out;
    }
    if ws.flat() {
        for w in &ws.worktrees {
            out.extend(headed(environment, w, open, read, pages));
        }
        if ws.git || !local.is_empty() {
            out.extend(on_github(environment, &ws.root, github, open, &local));
        }
        return out;
    }
    for heading in [
        Heading::Sessions,
        Heading::Terminals,
        Heading::Neovim,
        Heading::Browser,
    ] {
        let rows: Vec<Item> = ws
            .worktrees
            .iter()
            .flat_map(|w| under(environment, w, heading, pages))
            .map(|row| Item::Gathered(Box::new(row)))
            .collect();
        if rows.is_empty() {
            continue;
        }
        let hi = Item::Across(environment.clone(), ws.root.clone(), heading);
        let shown = open(&hi);
        out.push(hi);
        if shown {
            out.extend(rows);
        }
    }
    out.extend(on_github(environment, &ws.root, github, open, &local));
    for w in ws
        .worktrees
        .iter()
        .filter(|w| !hidden.contains(&w.worktree.path))
    {
        let ti = Item::Worktree(environment.clone(), w.worktree.path.clone());
        let t_open = open(&ti);
        out.push(ti);
        if t_open {
            out.extend(headed(environment, w, open, read, pages));
        }
    }
    out
}

/// A named project's Tasks heading, then each of its `tasks` with what it
/// runs while it is unfolded.
fn task_heading(
    environment: &EnvironmentId,
    tree: &Tree,
    folds: &Folds,
    project: &str,
    tasks: &[&tsumugi_model::LocalIssue],
) -> Vec<Item> {
    let heading = Item::ProjectPart(environment.clone(), project.to_owned(), ProjectPart::Tasks);
    let open = folds.is_open(&heading);
    let mut out = vec![heading];
    if !open {
        return out;
    }
    for task in tasks
        .iter()
        .filter(|i| i.project.as_deref() == Some(project))
    {
        let row = Item::Task(environment.clone(), task.id.clone());
        let open = folds.is_open(&row);
        out.push(row);
        if open {
            out.extend(task_rows(environment, tree, task));
        }
    }
    out
}

/// What runs for `task`: the sessions of its folder, then each worktree made
/// in it followed by the sessions that run there.
fn task_rows(
    environment: &EnvironmentId,
    tree: &Tree,
    task: &tsumugi_model::LocalIssue,
) -> Vec<Item> {
    let wrap = |item: Item| Item::InTask(task.id.clone(), Box::new(item));
    let mut out = Vec::new();
    let mut worktrees = Vec::new();
    for ws in &tree.workspaces {
        for w in ws
            .worktrees
            .iter()
            .filter(|w| w.worktree.path.starts_with(&task.dir))
        {
            let sessions = w
                .sessions
                .iter()
                .map(|s| wrap(Item::Session(environment.clone(), s.id.clone())));
            if ws.git {
                worktrees.push(wrap(Item::Worktree(
                    environment.clone(),
                    w.worktree.path.clone(),
                )));
                worktrees.extend(sessions);
            } else {
                out.extend(sessions);
            }
        }
    }
    out.extend(worktrees);
    out
}

/// `rows`, with a row for each worktree being made under the row of the
/// workspace it is made in, first, while that workspace is unfolded.
pub fn with_making(
    rows: Vec<Item>,
    making: &[crate::worktree::Pending],
    folds: &Folds,
) -> Vec<Item> {
    if making.is_empty() {
        return rows;
    }
    let mut out = Vec::with_capacity(rows.len() + making.len());
    for row in rows {
        let open = matches!(&row, Item::Workspace(..)) && folds.is_open(&row);
        let under = match &row {
            Item::Workspace(environment, root) if open => making
                .iter()
                .filter(|p| p.environment == *environment && p.root == *root)
                .map(crate::worktree::Pending::row)
                .collect(),
            _ => Vec::new(),
        };
        out.push(row);
        out.extend(under);
    }
    out
}

/// Local issues belong to the workspace with the nearest containing checkout.
pub fn issues_in<'a>(
    tree: &Tree,
    root: &Path,
    issues: &'a [tsumugi_model::LocalIssue],
) -> Vec<&'a tsumugi_model::LocalIssue> {
    issues
        .iter()
        .filter(|issue| {
            tree.workspaces
                .iter()
                .flat_map(|workspace| {
                    workspace
                        .worktrees
                        .iter()
                        .map(move |w| (&workspace.root, &w.worktree.path))
                })
                .filter(|(_, path)| issue.dir.starts_with(path))
                .max_by_key(|(_, path)| path.components().count())
                .is_some_and(|(owner, _)| owner == root)
        })
        .collect()
}

/// GitHub listings and local issues share the workspace's issue heading.
fn on_github(
    environment: &EnvironmentId,
    root: &Path,
    github: &BTreeMap<PathBuf, Repository>,
    open: &dyn Fn(&Item) -> bool,
    local: &[&tsumugi_model::LocalIssue],
) -> Vec<Item> {
    let repository = github.get(root);
    let mut out = Vec::new();
    for listing in Listing::ALL {
        let local_here = listing == Listing::Issues && !local.is_empty();
        if !local_here && repository.is_none_or(|repository| empty(repository, listing)) {
            continue;
        }
        let heading = Item::GitHub(environment.clone(), root.to_path_buf(), listing);
        let shown = open(&heading);
        out.push(heading);
        if !shown {
            continue;
        }
        let root = root.to_path_buf();
        if listing == Listing::Issues {
            out.extend(local.iter().map(|issue| {
                Item::LocalIssue(environment.clone(), issue.dir.clone(), issue.id.clone())
            }));
        }
        match repository.and_then(|repository| repository.read(listing)) {
            None => {}
            Some(Ok(items)) => {
                out.extend(items.iter().map(|i| {
                    Item::GitHubItem(environment.clone(), root.clone(), listing, i.number)
                }))
            }
            Some(Err(_)) => out.push(Item::GitHubFailed(environment.clone(), root, listing)),
        }
    }
    out
}

/// Whether GitHub counts none of `listing` open and nothing read says
/// otherwise. A heading whose count is not known yet stays, so that `gh`
/// failing still has a row to say so; the count is read whether the heading
/// is listed or not, so one opened later brings it back.
fn empty(repository: &Repository, listing: Listing) -> bool {
    let read_none = match repository.read(listing) {
        None => true,
        Some(Ok(items)) => items.is_empty(),
        Some(Err(_)) => false,
    };
    read_none && repository.count(listing) == Some(0)
}

/// A worktree's headings, each followed by its rows while it is open. A
/// heading of what runs is left out while nothing runs under it: what the
/// `+` of its worktree starts brings it back.
fn headed(
    environment: &EnvironmentId,
    w: &WorktreeNode,
    open: &dyn Fn(&Item) -> bool,
    read: &dyn Fn(&Path) -> Vec<Entry>,
    pages: &[Page],
) -> Vec<Item> {
    let mut out = Vec::new();
    for heading in Heading::ALL {
        let rows = under(environment, w, heading, pages);
        if heading != Heading::Files && rows.is_empty() {
            continue;
        }
        let hi = Item::Heading(environment.clone(), w.worktree.path.clone(), heading);
        let shown = open(&hi);
        out.push(hi);
        if !shown {
            continue;
        }
        match heading {
            Heading::Files => {
                let root = &w.worktree.path;
                files_in(environment, root, root, open, read, &mut out);
            }
            _ => out.extend(rows),
        }
    }
    out
}

/// The entries of `dir` in `worktree`, each open directory followed by its
/// own.
fn files_in(
    environment: &EnvironmentId,
    worktree: &Path,
    dir: &Path,
    open: &dyn Fn(&Item) -> bool,
    read: &dyn Fn(&Path) -> Vec<Entry>,
    out: &mut Vec<Item>,
) {
    for entry in read(dir) {
        let item = Item::File {
            environment: environment.clone(),
            worktree: worktree.to_path_buf(),
            path: entry.path.clone(),
            dir: entry.dir,
        };
        let shown = open(&item);
        out.push(item);
        if shown {
            files_in(environment, worktree, &entry.path, open, read, out);
        }
    }
}

/// The heading `terminal` is listed under. A Neovim started on a file is
/// represented by that file's own row instead.
pub(super) fn listed_under(terminal: &TerminalSession) -> Option<Heading> {
    match terminal.program {
        TerminalProgram::Neovim if terminal.file.is_some() => None,
        TerminalProgram::Neovim => Some(Heading::Neovim),
        TerminalProgram::Shell | TerminalProgram::Command => Some(Heading::Terminals),
    }
}

/// What runs in a worktree of `environment`, under one of its headings, and
/// the `pages` opened in it; Files holds no such rows.
pub fn under(
    environment: &EnvironmentId,
    w: &WorktreeNode,
    heading: Heading,
    pages: &[Page],
) -> Vec<Item> {
    match heading {
        Heading::Sessions => w
            .sessions
            .iter()
            .map(|s| Item::Session(environment.clone(), s.id.clone()))
            .collect(),
        Heading::Terminals | Heading::Neovim => w
            .terminals
            .iter()
            .filter(|t| listed_under(t) == Some(heading))
            .map(|t| Item::Terminal(environment.clone(), t.id))
            .collect(),
        Heading::Browser => pages
            .iter()
            .filter(|p| p.worktree == w.worktree.path)
            .map(|p| Item::Browser(environment.clone(), p.worktree.clone(), p.id))
            .collect(),
        Heading::Files => Vec::new(),
    }
}

/// How deep `item` sits in `tree`, counted from its workspace's row: a
/// flat workspace holds its checkout's headings straight under it.
pub fn depth(tree: &Tree, item: &Item) -> usize {
    let heading_at = |worktree: &Path| {
        let flat = tree.workspace_of(worktree).is_none_or(|ws| ws.flat());
        if flat { 1 } else { 2 }
    };
    match item {
        Item::Project(..) | Item::ProjectPart(..) => 0,
        Item::Task(..) => 1,
        Item::InTask(..) => 2,
        Item::InProject(_, own) => depth(tree, own),
        Item::Workspace(_, _) | Item::Waiting(_, _) => 0,
        Item::Worktree(_, _) | Item::Across(..) | Item::GitHub(..) | Item::Pending(..) => 1,
        Item::GitHubItem(..) | Item::LocalIssue(..) | Item::GitHubFailed(..) => 2,
        Item::Gathered(_) => 2,
        Item::Heading(_, path, _) => heading_at(path),
        Item::Session(_, id) => tree
            .find(id)
            .map_or(0, |(_, w, _)| heading_at(&w.worktree.path) + 1),
        Item::Terminal(_, id) => tree
            .terminal(*id)
            .map_or(0, |(_, w, _)| heading_at(&w.worktree.path) + 1),
        Item::Browser(_, worktree, _) => heading_at(worktree) + 1,
        Item::File { worktree, path, .. } => {
            let below = path
                .strip_prefix(worktree)
                .map_or(1, |p| p.components().count());
            heading_at(worktree) + below
        }
    }
}

/// How deep `item` sits among the rows of its environment: a project and
/// the sessions waiting on the user at the top, and everything else under
/// its project.
pub fn listed_depth(tree: &Tree, item: &Item) -> usize {
    match item {
        Item::Project(..) | Item::Waiting(..) => 0,
        _ => depth(tree, item) + 1,
    }
}

/// The rows of `rows` listed under a named project's Repositories heading,
/// which sit a level deeper than the same rows listed under Personal.
pub fn under_repositories(rows: &[Item]) -> HashSet<Item> {
    let mut under = false;
    let mut out = HashSet::new();
    for row in rows {
        match row {
            Item::ProjectPart(_, _, ProjectPart::Repositories) => under = true,
            Item::Project(..) | Item::ProjectPart(..) | Item::Waiting(..) => under = false,
            _ if under => {
                out.insert(row.clone());
            }
            _ => {}
        }
    }
    out
}

/// How deep `item` sits among the rows of its environment, a level deeper
/// when it is one of the rows `deeper` holds.
pub fn filed_depth(tree: &Tree, deeper: &HashSet<Item>, item: &Item) -> usize {
    listed_depth(tree, item) + usize::from(deeper.contains(item))
}

/// The row `item` sits under in `list`: the nearest above it one level up,
/// each row as deep as `depth` says. The sessions waiting on the user sit
/// under none.
pub fn parent(list: &[Item], depth: impl Fn(&Item) -> usize, item: &Item) -> Option<Item> {
    let at = list.iter().position(|i| i == item)?;
    let level = depth(item);
    if level == 0 {
        return None;
    }
    list[..at]
        .iter()
        .rev()
        .find(|i| !matches!(i, Item::Waiting(_, _)) && depth(i) < level)
        .cloned()
}

/// The row above `item` in `list`, which stands where it stood once it is
/// gone: a shell's is always of its own worktree. `None` for the first row
/// and for one not listed.
pub fn row_above(list: &[Item], item: &Item) -> Option<Item> {
    let at = list.iter().position(|i| i == item)?;
    at.checked_sub(1).map(|i| list[i].clone())
}
