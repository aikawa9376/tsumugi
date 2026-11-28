//! Building the rows the tree shows, and where each sits among them.

use std::collections::{BTreeMap, BTreeSet};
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
    items_organized(
        environment,
        tree,
        folds,
        read,
        github,
        issues,
        pages,
        &BTreeSet::new(),
        &[],
    )
}

/// The same tree without the rows of the worktrees `hidden` names: what runs
/// in them is still listed under their workspace's headings. The `projects`
/// not archived come first, each with its tasks and what they run; a task's
/// folder is then not listed again as a directory of its own.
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
    let mut out = project_rows(environment, tree, folds, projects, issues);
    let tasks: Vec<&tsumugi_model::LocalIssue> = issues
        .iter()
        .filter(|issue| {
            issue.project.as_ref().is_some_and(|p| {
                projects
                    .iter()
                    .any(|project| &project.id == p && !project.archived)
            })
        })
        .collect();
    for ws in tree
        .workspaces
        .iter()
        .filter(|ws| !tasks.iter().any(|task| ws.root.starts_with(&task.dir)))
    {
        let local = issues_in(tree, &ws.root, issues);
        let wi = Item::Workspace(environment.clone(), ws.root.clone());
        let ws_open = folds.is_open(&wi);
        out.push(wi);
        if !ws_open {
            continue;
        }
        if ws.flat() {
            for w in &ws.worktrees {
                out.extend(headed(environment, w, folds, read, pages));
            }
            if ws.git || !local.is_empty() {
                out.extend(on_github(environment, &ws.root, github, folds, &local));
            }
            continue;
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
            let open = folds.is_open(&hi);
            out.push(hi);
            if open {
                out.extend(rows);
            }
        }
        out.extend(on_github(environment, &ws.root, github, folds, &local));
        for w in ws
            .worktrees
            .iter()
            .filter(|w| !hidden.contains(&w.worktree.path))
        {
            let ti = Item::Worktree(environment.clone(), w.worktree.path.clone());
            let t_open = folds.is_open(&ti);
            out.push(ti);
            if t_open {
                out.extend(headed(environment, w, folds, read, pages));
            }
        }
    }
    out
}

/// The rows of every project not archived: its repositories, folded until
/// opened, and its tasks, each with the sessions that run in its folder and
/// the worktrees made there.
fn project_rows(
    environment: &EnvironmentId,
    tree: &Tree,
    folds: &Folds,
    projects: &[tsumugi_model::project::Project],
    issues: &[tsumugi_model::LocalIssue],
) -> Vec<Item> {
    let mut out = Vec::new();
    for project in projects.iter().filter(|p| !p.archived) {
        let row = Item::Project(environment.clone(), project.id.clone());
        let open = folds.is_open(&row);
        out.push(row);
        if !open {
            continue;
        }
        let repositories = Item::ProjectPart(
            environment.clone(),
            project.id.clone(),
            ProjectPart::Repositories,
        );
        let open = folds.is_open(&repositories);
        out.push(repositories);
        if open {
            out.extend(
                project.repositories.iter().map(|m| {
                    Item::Member(environment.clone(), project.id.clone(), m.alias.clone())
                }),
            );
        }
        let tasks = Item::ProjectPart(environment.clone(), project.id.clone(), ProjectPart::Tasks);
        let open = folds.is_open(&tasks);
        out.push(tasks);
        if !open {
            continue;
        }
        for task in issues
            .iter()
            .filter(|i| i.project.as_deref() == Some(project.id.as_str()))
        {
            let row = Item::Task(environment.clone(), task.id.clone());
            let open = folds.is_open(&row);
            out.push(row);
            if open {
                out.extend(task_rows(environment, tree, task));
            }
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
    folds: &Folds,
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
        let open = folds.is_open(&heading);
        out.push(heading);
        if !open {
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
    folds: &Folds,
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
        let open = folds.is_open(&hi);
        out.push(hi);
        if !open {
            continue;
        }
        match heading {
            Heading::Files => {
                let root = &w.worktree.path;
                files_in(environment, root, root, folds, read, &mut out);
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
    folds: &Folds,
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
        let open = folds.is_open(&item);
        out.push(item);
        if open {
            files_in(environment, worktree, &entry.path, folds, read, out);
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
        Item::Project(..) => 0,
        Item::ProjectPart(..) => 1,
        Item::Member(..) | Item::Task(..) => 2,
        Item::InTask(..) => 3,
        Item::Environment(_) | Item::Workspace(_, _) | Item::Waiting(_, _) => 0,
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
