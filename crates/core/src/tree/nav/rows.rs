//! Building the rows the tree shows, and where each sits among them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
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
    let hidden = BTreeSet::new();
    let source = Source {
        environment,
        tree,
        read,
        github,
        issues,
        pages,
        hidden: &hidden,
    };
    tree.workspaces
        .iter()
        .flat_map(|ws| workspace_rows(&source, ws, &open))
        .collect()
}

/// What one environment's tree is listed from: its narrowed tree, the
/// entries of its directories as `read` lists them, what is open on GitHub of
/// its repositories, its local issues and browser pages, and the worktrees
/// whose rows are left out.
pub struct Source<'a> {
    pub environment: &'a EnvironmentId,
    pub tree: &'a Tree,
    pub read: &'a dyn Fn(&Path) -> Vec<Entry>,
    pub github: &'a BTreeMap<PathBuf, Repository>,
    pub issues: &'a [tsumugi_model::LocalIssue],
    pub pages: &'a [Page],
    pub hidden: &'a BTreeSet<PathBuf>,
}

/// The rows of every environment's tree, top to bottom, with how deep each
/// sits.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Organized {
    pub rows: Vec<Item>,
    pub levels: HashMap<Item, usize>,
    /// The headings of projects that hold nothing.
    pub empty: std::collections::HashSet<Item>,
}

impl Organized {
    /// Note `heading` as holding nothing when `nothing`.
    fn note_empty(&mut self, heading: &Item, nothing: bool) {
        if nothing {
            self.empty.insert(heading.clone());
        }
    }

    pub(crate) fn push(&mut self, item: Item, level: usize) {
        self.levels.insert(item.clone(), level);
        self.rows.push(item);
    }
}

/// Every row of `sources` as projects list it: each project of `projects`
/// not archived, kept by the work host of `keeper`, with the browser pages of
/// its folder, its Tasks, Bots, Repositories, Resources of `resources` and
/// Issues; then each workspace of every source no such project names, as a
/// project of its own, the scratch ones last. A
/// repository a project lists after another is listed there again in
/// [`Item::InProject`], folded apart. The rows of the worktrees a source's
/// `hidden` names are left out: what runs in them is still listed under
/// their workspace's headings.
pub fn organized(
    sources: &[Source],
    keeper: &EnvironmentId,
    projects: &[tsumugi_model::project::Project],
    resources: &[tsumugi_model::Resource],
    folds: &Folds,
) -> Organized {
    let mut out = Organized::default();
    let own = sources.iter().find(|p| p.environment == keeper);
    let listed: Vec<&tsumugi_model::project::Project> =
        projects.iter().filter(|p| !p.archived).collect();
    let tasks = own.map_or_else(Vec::new, |own| listed_tasks(own.issues, projects));
    let mut seen = BTreeSet::new();
    for project in &listed {
        let row = Item::Project(keeper.clone(), project.id.clone());
        let open = folds.is_open(&row);
        out.push(row, 0);
        if !open {
            continue;
        }
        if let Some(own) = own {
            // A folder something runs in is listed with its pages itself.
            let listed = |dir: &Path| own.tree.worktrees().any(|w| w.worktree.path == dir);
            if !project.folder.as_os_str().is_empty() && !listed(&project.folder) {
                pages_of(&mut out, own, &project.folder, folds, 1);
            }
        }
        let part = |part| Item::ProjectPart(keeper.clone(), project.id.clone(), part);
        let heading = part(ProjectPart::Tasks);
        out.note_empty(
            &heading,
            !tasks
                .iter()
                .any(|t| t.project.as_deref() == Some(project.id.as_str())),
        );
        let shown = folds.is_open(&heading);
        out.push(heading, 1);
        if shown {
            for task in tasks
                .iter()
                .filter(|t| t.project.as_deref() == Some(project.id.as_str()))
            {
                let row = Item::Task(keeper.clone(), task.id.clone());
                let open = folds.is_open(&row);
                out.push(row, 2);
                if open && let Some(own) = own {
                    let open = |item: &Item| folds.is_open(item);
                    for (item, level) in task_rows(own, task, &open) {
                        out.push(item, 3 + level);
                    }
                }
            }
        }
        let heading = part(ProjectPart::Bots);
        out.note_empty(&heading, project.bots.is_empty());
        let shown = folds.is_open(&heading);
        out.push(heading, 1);
        if shown {
            for bot in &project.bots {
                let row = Item::Bot(keeper.clone(), project.id.clone(), bot.id.clone());
                let open = folds.is_open(&row);
                out.push(row, 2);
                if open && let Some(own) = own {
                    for id in chats_under_bot(own.tree, bot) {
                        out.push(Item::Session(keeper.clone(), id), 3);
                    }
                    if !bot.home.as_os_str().is_empty() {
                        bot_terminal_rows(&mut out, own, &bot.home, folds);
                        pages_of(&mut out, own, &bot.home, folds, 3);
                    }
                }
            }
        }
        let heading = part(ProjectPart::Repositories);
        let shown = folds.is_open(&heading);
        if !project.repositories.is_empty() {
            out.push(heading, 1);
        }
        for member in &project.repositories {
            let Some(source) = sources.iter().find(|p| member.is_in(p.environment, keeper)) else {
                continue;
            };
            let Some(ws) = source
                .tree
                .workspaces
                .iter()
                .find(|ws| ws.root == member.path)
            else {
                continue;
            };
            // The repository's other worktrees, a task's aside, are listed
            // beside it, each as a workspace of its own.
            let beside = source.tree.workspaces.iter().filter(|w| {
                taken_apart(w)
                    && w.worktrees[0].worktree.repo == member.path
                    && !tasks.iter().any(|t| w.root.starts_with(&t.dir))
            });
            for ws in std::iter::once(ws).chain(beside) {
                // Kept as seen while folded, so the repository's row in a
                // later project stays the one folded apart from it.
                let first = seen.insert((source.environment.clone(), ws.root.clone()));
                if !shown {
                    continue;
                }
                let rows = if first {
                    let open = |item: &Item| folds.is_open(item);
                    workspace_rows(source, ws, &open)
                } else {
                    let again = |item: Item| Item::InProject(project.id.clone(), Box::new(item));
                    let open = |item: &Item| folds.is_open(&again(item.clone()));
                    workspace_rows(source, ws, &open)
                        .into_iter()
                        .map(again)
                        .collect()
                };
                for item in rows {
                    let level = depth(source.tree, &item) + 2;
                    out.push(item, level);
                }
            }
        }
        let heading = part(ProjectPart::Resources);
        out.note_empty(
            &heading,
            !resources
                .iter()
                .any(|r| !project.folder.as_os_str().is_empty() && r.project == project.folder),
        );
        let shown = folds.is_open(&heading);
        out.push(heading, 1);
        if shown {
            for resource in resources
                .iter()
                .filter(|r| !project.folder.as_os_str().is_empty() && r.project == project.folder)
            {
                let row = Item::Resource(keeper.clone(), project.id.clone(), resource.id.clone());
                out.push(row, 2);
            }
        }
        let heading = part(ProjectPart::Issues);
        out.note_empty(
            &heading,
            !own.is_some_and(|source| {
                source.issues.iter().any(|t| {
                    t.project.as_deref() == Some(project.id.as_str())
                        && !t.hidden
                        && !t.was_started()
                })
            }),
        );
        let shown = folds.is_open(&heading);
        out.push(heading, 1);
        if shown {
            for task in own
                .into_iter()
                .flat_map(|source| source.issues)
                .filter(|task| {
                    task.project.as_deref() == Some(project.id.as_str())
                        && !task.hidden
                        && !task.was_started()
                })
            {
                out.push(
                    Item::LocalIssue(keeper.clone(), task.dir.clone(), task.id.clone()),
                    2,
                );
            }
        }
    }
    // A bot's home is listed under its bot alone, as a task's folder is.
    let dirs: Vec<PathBuf> = tasks
        .iter()
        .map(|task| task.dir.clone())
        .chain(projects.iter().flat_map(bot_homes))
        .collect();
    let mut unnamed: Vec<(&Source, &tsumugi_model::WorkspaceNode)> = Vec::new();
    for source in sources {
        let none: &[PathBuf] = &[];
        let in_tasks = if source.environment == keeper {
            &dirs[..]
        } else {
            none
        };
        for root in tsumugi_model::project::unnamed(
            source.tree,
            source.environment,
            keeper,
            projects,
            in_tasks,
        ) {
            if let Some(ws) = source
                .tree
                .workspaces
                .iter()
                .find(|ws| ws.root == root && !taken_apart(ws))
            {
                unnamed.push((source, ws));
            }
        }
    }
    unnamed.sort_by_key(|(_, ws)| ws.scratch);
    for (source, ws) in unnamed {
        let open = |item: &Item| folds.is_open(item);
        for item in workspace_rows(source, ws, &open) {
            let level = depth(source.tree, &item);
            out.push(item, level);
        }
    }
    out
}

/// The pages of `source` that hang under `dir`, a bot's home or a project's
/// folder, below a Browser heading at `level`; nothing while there are none.
fn pages_of(out: &mut Organized, source: &Source, dir: &Path, folds: &Folds, level: usize) {
    let mut pages = source.pages.iter().filter(|p| p.worktree == dir).peekable();
    if pages.peek().is_none() {
        return;
    }
    let environment = source.environment;
    let heading = Item::Heading(environment.clone(), dir.to_path_buf(), Heading::Browser);
    let shown = folds.is_open(&heading);
    out.push(heading, level);
    if shown {
        for page in pages {
            let row = Item::Browser(environment.clone(), dir.to_path_buf(), page.id);
            out.push(row, level + 1);
        }
    }
}

/// `workspace` listed in `tree`: its worktrees are added to the workspace
/// `tree` holds of the same root, or else it is added whole, each in the
/// place a listing gives it.
pub(crate) fn list_beside(tree: &mut Tree, workspace: &tsumugi_model::WorkspaceNode) {
    match tree
        .workspaces
        .iter_mut()
        .find(|ws| ws.root == workspace.root)
    {
        Some(ws) => {
            ws.worktrees.extend(workspace.worktrees.iter().cloned());
            ws.worktrees.sort_by(|a, b| {
                (!a.worktree.is_main(), &a.worktree.path)
                    .cmp(&(!b.worktree.is_main(), &b.worktree.path))
            });
        }
        None => {
            tree.workspaces.push(workspace.clone());
            tree.workspaces
                .sort_by_key(|ws| (ws.scratch, ws.name.to_lowercase(), ws.root.clone()));
        }
    }
}

/// The homes of `project`'s bots that the work host named.
fn bot_homes(project: &tsumugi_model::project::Project) -> impl Iterator<Item = PathBuf> + '_ {
    project
        .bots
        .iter()
        .filter(|bot| !bot.home.as_os_str().is_empty())
        .map(|bot| bot.home.clone())
}

/// The bot's terminal groups, including file editors without a Files row.
pub fn bot_terminals<'a>(tree: &'a Tree, home: &Path) -> [(Heading, Vec<&'a TerminalSession>); 2] {
    let mut shells = Vec::new();
    let mut editors = Vec::new();
    for terminal in tree
        .worktrees()
        .filter(|w| !home.as_os_str().is_empty() && w.worktree.path.starts_with(home))
        .flat_map(|w| &w.terminals)
    {
        if terminal.program == TerminalProgram::Neovim {
            editors.push(terminal);
        } else {
            shells.push(terminal);
        }
    }
    [(Heading::Terminals, shells), (Heading::Neovim, editors)]
}

fn bot_terminal_rows(out: &mut Organized, source: &Source, home: &Path, folds: &Folds) {
    for (kind, terminals) in bot_terminals(source.tree, home) {
        if terminals.is_empty() {
            continue;
        }
        let heading = Item::Heading(source.environment.clone(), home.to_owned(), kind);
        let open = folds.is_open(&heading);
        out.push(heading, 3);
        if open {
            for terminal in terminals {
                out.push(Item::Terminal(source.environment.clone(), terminal.id), 4);
            }
        }
    }
}

/// The sessions of `tree` that run in `bot`'s home: its Home Chat.
pub fn home_chats(tree: &Tree, bot: &tsumugi_model::bot::Bot) -> Vec<String> {
    tree.worktrees()
        .filter(|w| bot.is_home(&w.worktree.path))
        .flat_map(|w| w.sessions.iter().map(|s| s.id.clone()))
        .collect()
}

/// A lone Home Chat is the bot's row itself, so only several need rows beneath it.
pub(crate) fn chats_under_bot(tree: &Tree, bot: &tsumugi_model::bot::Bot) -> Vec<String> {
    let chats = home_chats(tree, bot);
    if chats.len() > 1 { chats } else { Vec::new() }
}

/// The Home Chat of `bot` while it is the only session running in its home:
/// the one its row stands for.
pub fn sole_home_chat(tree: &Tree, bot: &tsumugi_model::bot::Bot) -> Option<String> {
    let mut chats = home_chats(tree, bot);
    (chats.len() == 1).then(|| chats.remove(0))
}

/// The rows of one workspace: its own, then, while `open` says it is,
/// what runs in it, what is open on GitHub of it and its worktrees.
fn workspace_rows(
    source: &Source,
    ws: &tsumugi_model::WorkspaceNode,
    open: &dyn Fn(&Item) -> bool,
) -> Vec<Item> {
    let (environment, tree, read) = (source.environment, source.tree, source.read);
    let (github, issues, pages) = (source.github, source.issues, source.pages);
    let hidden = source.hidden;
    let mut out = Vec::new();
    let wi = Item::Workspace(environment.clone(), ws.root.clone());
    let ws_open = open(&wi);
    out.push(wi);
    if !ws_open {
        return out;
    }
    let local = issues_in(tree, &ws.root, issues);
    if ws.flat() {
        for w in &ws.worktrees {
            out.extend(headed(environment, w, open, read, pages));
        }
        // What is open on GitHub is the repository's, listed under its own
        // row rather than its worktrees'.
        if (ws.git && !taken_apart(ws)) || !local.is_empty() {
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

/// What runs for `task`: what runs in its folder, then each worktree made
/// in it followed by what runs there and its Files heading, each with how
/// much deeper than the task's first rows it sits. Its worktrees are listed
/// nowhere else ([`apart`]), so their shells, Neovims, pages and
/// files are here too.
fn task_rows(
    source: &Source,
    task: &tsumugi_model::LocalIssue,
    open: &dyn Fn(&Item) -> bool,
) -> Vec<(Item, usize)> {
    let environment = source.environment;
    let wrap = |item: Item| Item::InTask(task.id.clone(), Box::new(item));
    let mut out = Vec::new();
    let mut worktrees = Vec::new();
    let mut folder = Vec::new();
    for ws in &source.tree.workspaces {
        for w in ws
            .worktrees
            .iter()
            .filter(|w| w.worktree.path.starts_with(&task.dir))
        {
            if !ws.git {
                folder.push(w);
                continue;
            }
            let row = wrap(Item::Worktree(environment.clone(), w.worktree.path.clone()));
            let unfolded = open(&row);
            worktrees.push((row, 0));
            if !unfolded {
                continue;
            }
            let root = &w.worktree.path;
            let is_open = |item: &Item| open(&wrap(item.clone()));
            worktrees.extend(
                headed(environment, w, &is_open, source.read, source.pages)
                    .into_iter()
                    .map(|item| {
                        let level = match &item {
                            Item::Heading(..) => 1,
                            Item::File { path, .. } => {
                                1 + path
                                    .strip_prefix(root)
                                    .map_or(1, |rest| rest.components().count())
                            }
                            _ => 2,
                        };
                        (wrap(item), level)
                    }),
            );
        }
    }
    for heading in [
        Heading::Sessions,
        Heading::Terminals,
        Heading::Neovim,
        Heading::Browser,
    ] {
        let rows: Vec<_> = folder
            .iter()
            .flat_map(|w| under(environment, w, heading, source.pages))
            .collect();
        if rows.is_empty() {
            continue;
        }
        let row = wrap(Item::Heading(
            environment.clone(),
            task.dir.clone(),
            heading,
        ));
        let shown = open(&row);
        out.push((row, 0));
        if shown {
            out.extend(rows.into_iter().map(|item| (wrap(item), 1)));
        }
    }
    out.extend(worktrees);
    out
}

/// The tasks eligible for a row under Tasks, regardless of folds.
pub fn listed_tasks<'a>(
    issues: &'a [tsumugi_model::LocalIssue],
    projects: &[tsumugi_model::project::Project],
) -> Vec<&'a tsumugi_model::LocalIssue> {
    issues
        .iter()
        .filter(|i| !i.hidden && i.was_started())
        .filter(|i| {
            i.project
                .as_deref()
                .is_some_and(|id| projects.iter().any(|p| !p.archived && p.id == id))
        })
        .collect()
}

/// `tree` with worktrees taken out of their repository's workspace, each to
/// stand as a workspace of its own at its path: every worktree made in one
/// of the folders `tasks` stand for, which only its task lists, and every
/// worktree but the main checkout of the repositories at `repositories`,
/// which a project lists beside its repository. Such a repository's
/// workspace then holds its main checkout alone, one with nothing running
/// in it where nothing does, so it still shows that checkout's branch and
/// files.
///
/// The worktree is moved rather than dropped so that what is looked up of a
/// session, a terminal or a worktree by its path still finds it.
pub fn apart(tree: &Tree, tasks: &[PathBuf], repositories: &[PathBuf]) -> Tree {
    let in_task = |path: &Path| tasks.iter().any(|dir| path.starts_with(dir));
    let mut out = tree.clone();
    let mut apart = Vec::new();
    for ws in out
        .workspaces
        .iter_mut()
        .filter(|ws| ws.git && !ws.scratch && !in_task(&ws.root))
    {
        let named = repositories.contains(&ws.root);
        let (taken, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut ws.worktrees)
            .into_iter()
            .partition(|w| in_task(&w.worktree.path) || (named && !w.worktree.is_main()));
        if taken.is_empty() {
            ws.worktrees = kept;
            continue;
        }
        ws.worktrees = if kept.is_empty() {
            vec![WorktreeNode {
                worktree: tsumugi_model::Worktree {
                    path: ws.root.clone(),
                    repo: ws.root.clone(),
                    branch: ws.branch.clone(),
                },
                sessions: Vec::new(),
                terminals: Vec::new(),
            }]
        } else {
            kept
        };
        apart.extend(taken.into_iter().map(|w| tsumugi_model::WorkspaceNode {
            root: w.worktree.path.clone(),
            name: ws.name.clone(),
            git: true,
            scratch: false,
            branch: w.worktree.branch.clone(),
            worktrees: vec![w],
        }));
    }
    out.workspaces.extend(apart);
    out
}

/// Whether `ws` is a worktree [`apart`] took out of its repository's
/// workspace, and so is listed by its task or beside its repository rather
/// than as a project of its own.
pub fn taken_apart(ws: &tsumugi_model::WorkspaceNode) -> bool {
    matches!(ws.worktrees.as_slice(), [only] if !only.worktree.is_main() && only.worktree.path == ws.root)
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

/// The workspace of each checkout, by the checkout's directory.
struct Checkouts<'a>(HashMap<&'a Path, &'a Path>);

impl<'a> Checkouts<'a> {
    fn of(tree: &'a Tree) -> Self {
        let worktrees = tree
            .workspaces
            .iter()
            .flat_map(|workspace| workspace.worktrees.iter().map(move |w| (workspace, w)));
        Self(
            worktrees
                .map(|(workspace, w)| (w.worktree.path.as_path(), workspace.root.as_path()))
                .collect(),
        )
    }

    /// The workspace with the nearest checkout containing `dir`. Looked up
    /// from `dir` upwards: comparing hundreds of issues with every checkout
    /// took most of the time a rebuild of the rows took.
    fn nearest(&self, dir: &Path) -> Option<&'a Path> {
        dir.ancestors().find_map(|at| self.0.get(at).copied())
    }
}

/// The workspace with the nearest checkout containing a local issue.
pub fn issue_workspace<'a>(tree: &'a Tree, dir: &Path) -> Option<&'a Path> {
    Checkouts::of(tree).nearest(dir)
}

/// Local issues belong to the workspace with the nearest containing checkout.
pub fn issues_in<'a>(
    tree: &Tree,
    root: &Path,
    issues: &'a [tsumugi_model::LocalIssue],
) -> Vec<&'a tsumugi_model::LocalIssue> {
    let checkouts = Checkouts::of(tree);
    let mut here: Vec<_> = issues
        .iter()
        .filter(|issue| !issue.hidden)
        .filter(|issue| checkouts.nearest(&issue.dir) == Some(root))
        .collect();
    // Higher priorities first; the sort keeps the order of saving within one.
    here.sort_by_key(|issue| issue.priority);
    here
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
pub(crate) fn listed_under(terminal: &TerminalSession) -> Option<Heading> {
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
        Item::Project(..) | Item::ProjectPart(..) | Item::Resource(..) => 0,
        Item::Task(..) | Item::Bot(..) => 1,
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
