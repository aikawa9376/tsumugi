//! The tree as the window holds it: the rows built from what each
//! environment's work host lists, which nodes are folded, the row selected,
//! the filter narrowing the rows, and what of the tree each host is asked to
//! keep read.

mod active;
pub mod nav;
mod organize;
mod place;

pub(crate) use organize::{
    Filter, go_round, hide as hide_worktrees, pin, reveal_current, sort as sort_worktrees,
};
pub use organize::{Hide, Organize, Sort};
pub use place::*;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use tsumugi_model::files::Entry;
use tsumugi_model::github::{LinkedPull, Listing, Repository};
use tsumugi_model::{EnvironmentId, InboxItem, State, TerminalSession, Tree, WorkspaceNode, inbox};
use tsumugi_protocol::{Request, TreeSight, TreeWork, WorkSnapshot};

use crate::attention::Changes;
use crate::chrome::status_line::{self, StatusLine};
use crate::completion::{MachineCompletions, Viewed};
use crate::content::{BrowserId, Showing, Tab};
use crate::effect::Effect;
use crate::host::Hosts;
use nav::{Folds, Heading, Item};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TreeView {
    pub selected: Option<Item>,
    pub folds: Folds,
    /// What the rows are narrowed to.
    pub filter: String,
    /// Whether the filter's field has the keys.
    pub filtering: bool,
    /// Whether every worktree git knows of is listed, those where nothing
    /// runs too.
    pub every_worktree: bool,
    /// Whether the files whose names start with `.` are left out; they are
    /// listed until hidden.
    pub hide_dotfiles: bool,
    /// How the user arranged the rows: pins, order and what is left out.
    pub organize: Organize,
    /// The sessions finished that the user has seen since.
    pub completions: MachineCompletions,
    /// When the window saw each session's state last change.
    pub changes: Changes,
    /// The session going round the sessions last reached, with what it
    /// needed of the user then.
    pub(crate) round: Option<(EnvironmentId, String, nav::Need)>,
    /// The worktrees being made, each with a row under its workspace.
    pub making: Vec<crate::worktree::Pending>,
    /// The number the next worktree being made takes.
    pub(crate) making_next: u64,
    /// How the whole tree is folded while only active work is listed, or
    /// how that listing was folded while the whole tree is.
    other_folds: Folds,
    /// The row the cursor was last taken to, listed among the active work
    /// while the user is on it.
    revealed: Option<Item>,
    built: Built,
    /// The rows the selection was last kept among.
    kept_among: u64,
    /// The tab the selection last followed.
    followed: Option<Tab>,
    /// What was made, selected once it is listed unless the selection has
    /// moved off the row it was on when it was made.
    landing: Option<(Option<Item>, Item)>,
    /// The row gone into, whose first row is selected once it is listed,
    /// as a directory's are once the host has read it.
    into: Option<Item>,
    /// The browser pages whose rows' way was unfolded once, as they opened.
    pages_seen: BTreeSet<BrowserId>,
    /// The error the status line was last told the sessions cannot be
    /// listed for.
    failing: Option<String>,
}

/// What [`build`] makes of the trees the hosts listed and of what the user
/// set. Only `build` writes it, so it is never out of step with what it was
/// built from.
#[derive(Debug, Clone, Default, PartialEq)]
struct Built {
    /// Each environment's tree narrowed to what the filter holds.
    narrowed: BTreeMap<EnvironmentId, Tree>,
    /// The sessions waiting on the user, of every environment's whole tree.
    waiting: Vec<(EnvironmentId, InboxItem)>,
    /// The sessions waiting on the user that the filter keeps.
    narrowed_waiting: Vec<(EnvironmentId, InboxItem)>,
    /// Every row, top to bottom, the sessions waiting on the user last.
    rows: Vec<Item>,
    /// How deep each row sits.
    levels: std::collections::HashMap<Item, usize>,
    /// The environment whose work host keeps the projects.
    keeper: EnvironmentId,
    /// Whether the rows are those of the active work alone.
    active: bool,
    /// The headings of projects that hold nothing.
    empty: std::collections::HashSet<Item>,
    /// The tasks the rows list, each by its id, its project's and its
    /// folder: what runs in the folder is listed under the task alone.
    tasks: Vec<(String, String, PathBuf)>,
    /// The worktrees whose files the rows list, by their environment.
    marked: BTreeSet<(EnvironmentId, PathBuf)>,
    /// The directories whose entries the rows list, by their environment.
    listed: BTreeSet<(EnvironmentId, PathBuf)>,
    /// The listings on GitHub the rows hold open, by their environment.
    github: BTreeSet<(EnvironmentId, PathBuf, Listing)>,
    /// What the rows were last built from.
    from: Option<BuiltFrom>,
    /// Counts the times the rows were built anew.
    times: u64,
}

/// What the rows are built from: each environment by the patch its work is
/// at, the filter, the folds, whether hidden files are listed, and the
/// browser pages with the worktrees listed for them alone.
type BuiltFrom = (
    Vec<(EnvironmentId, Option<crate::host::Revision>)>,
    String,
    Folds,
    bool,
    Vec<(EnvironmentId, nav::Page)>,
    Vec<(EnvironmentId, WorkspaceNode)>,
    Vec<Item>,
    Organize,
    // What keeps a row listed, while only active work is.
    Option<(Option<Item>, Option<Tab>)>,
);

/// What is done to every top-level row at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sweep {
    /// Fold all but the one the cursor is under.
    Others,
    All,
    Unfold,
}

/// A key on the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Down,
    Up,
    First,
    Last,
    /// Fold the row selected when it is open, or else the row it sits under,
    /// going there.
    Fold,
    /// Unfold the row selected and go to the first row under it, once it is
    /// listed, as fern's `l` does on a directory.
    Into,
    /// Show or hide the files whose names start with `.`.
    Hidden,
}

impl TreeView {
    pub fn full_folds(&self) -> &Folds {
        if self.active_only() {
            &self.other_folds
        } else {
            &self.folds
        }
    }
    /// The tree of `environment` narrowed to what the filter holds, empty for
    /// an environment the rows hold nothing of.
    pub fn narrowed(&self, environment: &EnvironmentId) -> &Tree {
        static NONE: std::sync::LazyLock<Tree> = std::sync::LazyLock::new(Tree::default);
        self.built.narrowed.get(environment).unwrap_or(&NONE)
    }

    /// The environment whose work host keeps the projects.
    pub fn keeper(&self) -> EnvironmentId {
        self.built.keeper.clone()
    }

    /// Every row, top to bottom, the sessions waiting on the user last.
    pub fn rows(&self) -> &[Item] {
        &self.built.rows
    }

    /// Whether only the work that runs, waits or failed is listed.
    pub fn active_only(&self) -> bool {
        self.organize.active_only
    }

    /// Whether `item` is a heading of a project that holds nothing.
    pub fn is_empty_heading(&self, item: &Item) -> bool {
        self.built.empty.contains(item)
    }

    /// Whether `item` shows rows under it.
    pub fn is_open(&self, item: &Item) -> bool {
        !self.is_empty_heading(item) && self.folds.is_open(item)
    }

    /// The sessions waiting on the user, of every environment's whole tree.
    pub fn waiting(&self) -> &[(EnvironmentId, InboxItem)] {
        &self.built.waiting
    }

    /// The sessions waiting on the user that the filter keeps.
    pub fn narrowed_waiting(&self) -> &[(EnvironmentId, InboxItem)] {
        &self.built.narrowed_waiting
    }

    /// How deep `item` sits among the rows: the projects and the sessions
    /// waiting on the user at the top, the rest under its project. The rows
    /// are of the narrowed trees, where a workspace can be flat that is not
    /// in full.
    pub fn depth(&self, item: &Item) -> usize {
        match item {
            Item::Waiting(..) => 0,
            _ => self
                .built
                .levels
                .get(item)
                .copied()
                .unwrap_or_else(|| nav::listed_depth(self.narrowed(item.environment()), item)),
        }
    }

    /// The named project the selected row is listed under; none on a
    /// project of its own or on nothing.
    pub fn named_project(&self) -> Option<String> {
        match self.project_of(self.selected.as_ref()?)? {
            Item::Project(_, id) => Some(id.clone()),
            _ => None,
        }
    }

    /// The row at the top of the tree `row` is listed under: its project's,
    /// or the workspace that is a project of its own.
    pub fn top_of(&self, row: &Item) -> Option<&Item> {
        let rows = &self.built.rows;
        let at = rows
            .iter()
            .position(|r| r == row)
            .or_else(|| rows.iter().position(|r| r.own() == row))?;
        rows[..=at].iter().rev().find(|r| self.depth(r) == 0)
    }

    /// The project `row` is listed under, by its own row; a row listed only
    /// as a second row of it, as a session gathered under its repository,
    /// is under the project of the first such.
    pub fn project_of(&self, row: &Item) -> Option<&Item> {
        self.top_of(row).filter(|r| matches!(r, Item::Project(..)))
    }

    /// How many sessions of `environment` wait on the user, whatever the
    /// filter keeps.
    pub fn waiting_in(&self, environment: &EnvironmentId) -> usize {
        self.built
            .waiting
            .iter()
            .filter(|(e, _)| e == environment)
            .count()
    }

    /// The environment the tree is at: the selected row's, or else `shown`,
    /// the one the window shows.
    pub fn environment_at(&self, shown: &EnvironmentId) -> EnvironmentId {
        self.selected
            .as_ref()
            .map_or(shown, Item::environment)
            .clone()
    }

    /// The row `item` sits under among the rows.
    pub fn parent(&self, item: &Item) -> Option<Item> {
        nav::parent(&self.built.rows, |i| self.depth(i), item)
    }
}

/// Where the content's focused window is, as the header writes it: its
/// workspace, by name and whether it is a scratch one, its worktree, and
/// what the window shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Crumbs {
    pub workspace: Option<(String, bool)>,
    pub worktree: PathBuf,
    /// How the worktree is named instead of its path: a bot's name in its
    /// home, a task's title in its folder.
    pub named: Option<String>,
    /// Whether the worktree is a bot's home.
    pub bot: bool,
    pub target: String,
}

/// What the tree's facts are while the host has told none.
fn facts(work: Option<&WorkSnapshot>) -> &TreeWork {
    static NONE: std::sync::LazyLock<TreeWork> = std::sync::LazyLock::new(TreeWork::default);
    work.map_or(&NONE, |w| &w.tree)
}

/// The local issues, tasks among them.
pub fn listed_issues(work: Option<&WorkSnapshot>) -> &[tsumugi_model::LocalIssue] {
    &facts(work).local_issues
}

pub fn issue_pulls<'a>(work: Option<&'a WorkSnapshot>, issue: &str) -> &'a [LinkedPull] {
    facts(work)
        .linked_pulls
        .get(issue)
        .map_or(&[], Vec::as_slice)
}

/// Find a main checkout for the GitHub tab even after a task's worktree goes.
pub fn linked_pull_tab(
    work: Option<&WorkSnapshot>,
    environment: &EnvironmentId,
    pull: &LinkedPull,
) -> Option<Tab> {
    let (repository, _) = facts(work)
        .github
        .iter()
        .find(|(_, repo)| repo.slug.eq_ignore_ascii_case(&pull.key.repository))?;
    Some(Tab::GitHub {
        environment: environment.clone(),
        repository: repository.clone(),
        listing: Listing::Pulls,
        number: pull.key.number,
    })
}

/// The links a tree row shows. A task's worktree shows the links for its
/// own repository.
pub fn row_pulls<'a>(work: Option<&'a WorkSnapshot>, row: &Item) -> Vec<&'a LinkedPull> {
    match row {
        Item::InTask(id, row) => {
            let Item::Worktree(_, path) = row.own() else {
                return Vec::new();
            };
            let pulls = issue_pulls(work, id);
            if pulls.is_empty()
                || !listed_issues(work).iter().any(|issue| {
                    issue.id == *id && issue.members.iter().any(|member| member.path == *path)
                })
            {
                return Vec::new();
            }
            let slug = listed(work)
                .worktrees()
                .find(|node| node.worktree.path == *path)
                .and_then(|node| github(work, &node.worktree.repo))
                .map(|repo| repo.slug.as_str());
            pulls
                .iter()
                .filter(|pull| {
                    slug.is_some_and(|slug| slug.eq_ignore_ascii_case(&pull.key.repository))
                })
                .collect()
        }
        _ => match row.own() {
            Item::Task(_, id) | Item::LocalIssue(_, _, id) => {
                issue_pulls(work, id).iter().collect()
            }
            _ => Vec::new(),
        },
    }
}

/// The resources every project and repository keeps.
pub fn listed_resources(work: Option<&WorkSnapshot>) -> &[tsumugi_model::Resource] {
    &facts(work).resources
}

/// The main checkouts kept at a task's worktrees.
pub fn listed_syncs(work: Option<&WorkSnapshot>) -> &[tsumugi_model::project::Sync] {
    &facts(work).syncs
}

/// The projects the user named, archived ones too, as last listed.
pub fn listed_projects(work: Option<&WorkSnapshot>) -> &[tsumugi_model::project::Project] {
    &facts(work).projects
}

/// The Home Chat `item` stands for when it is a bot's row and the bot has
/// just one: its session's row, which the actions on a session act on.
pub fn folded_chat(hosts: &crate::host::Hosts, item: &Item) -> Option<Item> {
    let Item::Bot(environment, project, id) = item.own() else {
        return None;
    };
    let work = hosts.work(environment);
    let bot = listed_bot(work, project, id)?;
    nav::sole_home_chat(listed(work), bot).map(|chat| Item::Session(environment.clone(), chat))
}

/// Closing a bot row acts only on its lone live chat.
pub(crate) fn close_target(state: &crate::state::ViewState) -> Option<Item> {
    let row = crate::sidebar::selected(state)?;
    let Item::Bot(environment, project, id) = row.own() else {
        return Some(row);
    };
    let work = state.hosts.work(environment);
    let bot = listed_bot(work, project, id)?;
    if !running_home_chat(work, bot) {
        return None;
    }
    folded_chat(&state.hosts, &row)
}

/// A resting Home Chat can be resumed but has no process to end.
pub fn running_home_chat(work: Option<&WorkSnapshot>, bot: &tsumugi_model::bot::Bot) -> bool {
    listed(work)
        .worktrees()
        .filter(|w| bot.is_home(&w.worktree.path))
        .flat_map(|w| &w.sessions)
        .any(|s| s.rest.is_none())
}

/// The bot of `id` of the project of `project`, as last listed.
pub fn listed_bot<'a>(
    work: Option<&'a WorkSnapshot>,
    project: &str,
    id: &str,
) -> Option<&'a tsumugi_model::bot::Bot> {
    listed_projects(work)
        .iter()
        .find(|p| p.id == project)?
        .bots
        .iter()
        .find(|b| b.id == id)
}

/// The tree as last listed.
pub fn listed(work: Option<&WorkSnapshot>) -> &Tree {
    facts(work).tree()
}

/// Among the sessions whose turn ended, those that wait for the user's reply,
/// as the host last judged them; none from a host that does not judge.
pub fn replies(work: Option<&WorkSnapshot>) -> Option<&BTreeSet<String>> {
    facts(work).replies.as_ref()
}

/// The terminals as last listed.
pub fn terminals(work: Option<&WorkSnapshot>) -> &[TerminalSession] {
    facts(work).terminals()
}

/// What the terminal host took with it, waiting to be brought back, as
/// last listed.
pub fn interrupted(work: Option<&WorkSnapshot>) -> &[tsumugi_model::Interrupted] {
    facts(work).interrupted()
}

/// The repository at `root` as last read of GitHub, if it is on GitHub.
pub fn github<'a>(work: Option<&'a WorkSnapshot>, root: &Path) -> Option<&'a Repository> {
    facts(work).github.get(root)
}

/// The page on GitHub of the item numbered `number` of `listing` in the
/// repository at `root`, as last read.
pub fn github_page(
    work: Option<&WorkSnapshot>,
    root: &Path,
    listing: Listing,
    number: u64,
) -> Option<String> {
    github(work, root)?
        .item(listing, number)
        .map(|i| i.url.clone())
}

pub(crate) fn select(view: &mut TreeView, row: Option<Item>) -> Vec<Effect> {
    view.selected = row;
    Vec::new()
}

/// Reveal a session's own row under its worktree, rather than its second
/// row gathered under the repository or in the inbox.
pub(crate) fn reveal_session(
    view: &mut TreeView,
    environment: &EnvironmentId,
    tree: &Tree,
    projects: &[tsumugi_model::project::Project],
    id: &str,
) -> bool {
    let Some((workspace, worktree, _)) = tree.find(id) else {
        return false;
    };
    let path = worktree.worktree.path.clone();
    let keeper = view.built.keeper.clone();
    let row = Item::Session(environment.clone(), id.to_owned());
    // A bot's Home Chat is listed under its bot alone.
    if *environment == keeper
        && let Some(bot) = projects
            .iter()
            .filter(|p| !p.archived)
            .flat_map(|p| &p.bots)
            .find(|bot| bot.is_home(&path))
    {
        for container in [
            Item::Project(keeper.clone(), bot.project.clone()),
            Item::ProjectPart(keeper.clone(), bot.project.clone(), nav::ProjectPart::Bots),
            Item::Bot(keeper.clone(), bot.project.clone(), bot.id.clone()),
        ] {
            view.folds.set(&container, true);
        }
        view.filter.clear();
        // A lone Home Chat has no row of its own: its bot's row stands for it.
        view.selected = Some(if nav::sole_home_chat(tree, bot).is_some() {
            Item::Bot(keeper.clone(), bot.project.clone(), bot.id.clone())
        } else {
            row
        });
        view.revealed = view.selected.clone();
        return true;
    }
    reveal(
        view,
        environment,
        projects,
        (&workspace.root, workspace.git),
        &path,
        Heading::Sessions,
        row,
    );
    true
}

fn bot_terminal_holders(
    keeper: &EnvironmentId,
    environment: &EnvironmentId,
    projects: &[tsumugi_model::project::Project],
    path: &Path,
    terminal: &TerminalSession,
) -> Option<[Item; 4]> {
    if environment != keeper {
        return None;
    }
    let bot = projects
        .iter()
        .filter(|p| !p.archived)
        .flat_map(|p| &p.bots)
        .find(|bot| !bot.home.as_os_str().is_empty() && path.starts_with(&bot.home))?;
    // File editors have no Files row to stand for them here.
    let heading = nav::listed_under(terminal).unwrap_or(Heading::Neovim);
    Some([
        Item::Project(keeper.clone(), bot.project.clone()),
        Item::ProjectPart(keeper.clone(), bot.project.clone(), nav::ProjectPart::Bots),
        Item::Bot(keeper.clone(), bot.project.clone(), bot.id.clone()),
        Item::Heading(keeper.clone(), bot.home.clone(), heading),
    ])
}

/// Reveal a terminal's row under its worktree, as [`reveal_session`] does a
/// session's.
pub(crate) fn reveal_terminal(
    view: &mut TreeView,
    environment: &EnvironmentId,
    tree: &Tree,
    projects: &[tsumugi_model::project::Project],
    id: u128,
) -> bool {
    let Some((workspace, worktree, terminal)) = tree.terminal(id) else {
        return false;
    };
    let path = worktree.worktree.path.clone();
    if let Some(holders) =
        bot_terminal_holders(&view.built.keeper, environment, projects, &path, terminal)
    {
        for row in holders {
            view.folds.set(&row, true);
        }
        view.filter.clear();
        view.selected = Some(Item::Terminal(environment.clone(), id));
        view.revealed = view.selected.clone();
        return true;
    }
    reveal(
        view,
        environment,
        projects,
        (&workspace.root, workspace.git),
        &path,
        nav::listed_under(terminal).unwrap_or(Heading::Terminals),
        Item::Terminal(environment.clone(), id),
    );
    true
}

/// Unfold the way to `row` as [`unfold_way`] does, its worktree's own row
/// too, and select it.
fn reveal(
    view: &mut TreeView,
    environment: &EnvironmentId,
    projects: &[tsumugi_model::project::Project],
    workspace: (&Path, bool),
    path: &Path,
    heading: Heading,
    row: Item,
) {
    let row = unfold_way(view, environment, projects, workspace, path, heading, row);
    view.filter.clear();
    view.revealed = Some(row.clone());
    view.selected = Some(row);
}

/// Unfold the way to `row`, under `heading` of the worktree at `path` of the
/// workspace at `root`, and tell the row as it is listed there: under its
/// task when `path` is in a task's folder, else under the project the cursor
/// is in when that one lists the workspace, or else under the first that
/// does.
fn unfold_way(
    view: &mut TreeView,
    environment: &EnvironmentId,
    projects: &[tsumugi_model::project::Project],
    (root, git): (&Path, bool),
    path: &Path,
    heading: Heading,
    row: Item,
) -> Item {
    let keeper = view.built.keeper.clone();
    let task = view
        .built
        .tasks
        .iter()
        .find(|(_, _, dir)| *environment == keeper && path.starts_with(dir))
        .cloned();
    if let Some((task, project, dir)) = task {
        for container in [
            Item::Project(keeper.clone(), project.clone()),
            Item::ProjectPart(keeper.clone(), project, nav::ProjectPart::Tasks),
            Item::Task(keeper.clone(), task.clone()),
        ] {
            view.folds.set(&container, true);
        }
        if git {
            view.folds.set(
                &Item::Worktree(environment.clone(), path.to_path_buf()),
                true,
            );
        }
        let heading_path = if git { path.to_path_buf() } else { dir };
        view.folds.set(
            &Item::Heading(environment.clone(), heading_path, heading),
            true,
        );
        return Item::InTask(task, Box::new(row));
    }
    let listing: Vec<&str> = projects
        .iter()
        .filter(|p| {
            !p.archived
                && p.repositories
                    .iter()
                    .any(|m| m.path == root && m.is_in(environment, &keeper))
        })
        .map(|p| p.id.as_str())
        .collect();
    let cursor = view
        .selected
        .as_ref()
        .and_then(|row| view.project_of(row))
        .and_then(|row| match row {
            Item::Project(_, id) => Some(id.clone()),
            _ => None,
        });
    let (project, again) = match (listing.first(), cursor) {
        (None, _) => (None, false),
        (Some(first), Some(here)) if listing.contains(&here.as_str()) => {
            let again = here != *first;
            (Some(here), again)
        }
        (Some(first), _) => (Some((*first).to_owned()), false),
    };
    let wrap = |item: Item| match &project {
        Some(project) if again => Item::InProject(project.clone(), Box::new(item)),
        _ => item,
    };
    if let Some(project) = &project {
        view.folds
            .set(&Item::Project(keeper.clone(), project.clone()), true);
        view.folds.set(
            &Item::ProjectPart(
                keeper.clone(),
                project.clone(),
                nav::ProjectPart::Repositories,
            ),
            true,
        );
    }
    // A worktree a project lists beside its repository is a workspace row
    // of its own.
    for container in [
        Item::Workspace(environment.clone(), root.to_path_buf()),
        Item::Workspace(environment.clone(), path.to_path_buf()),
        Item::Worktree(environment.clone(), path.to_path_buf()),
        Item::Heading(environment.clone(), path.to_path_buf(), heading),
    ] {
        view.folds.set(&wrap(container), true);
    }
    wrap(row)
}

/// Unfold the way to the row of `page`, which hangs under a bot's home, a
/// project's folder, or a worktree of what is listed or of `unlisted`, and
/// tell that row.
fn unfold_to_page(
    view: &mut TreeView,
    environment: &EnvironmentId,
    hosts: &Hosts,
    unlisted: &[(EnvironmentId, WorkspaceNode)],
    page: &nav::Page,
) -> Item {
    let row = Item::Browser(environment.clone(), page.worktree.clone(), page.id);
    let work = hosts.work(environment);
    let held = page_holders(&view.built.keeper, work, environment, &page.worktree);
    if !held.is_empty() {
        let heading = Item::Heading(environment.clone(), page.worktree.clone(), Heading::Browser);
        for container in held.iter().chain([&heading]) {
            view.folds.set(container, true);
        }
        return row;
    }
    let workspace = listed(work).workspace_of(&page.worktree).or_else(|| {
        unlisted
            .iter()
            .filter(|(e, _)| e == environment)
            .map(|(_, ws)| ws)
            .find(|ws| {
                ws.worktrees
                    .iter()
                    .any(|w| w.worktree.path == page.worktree)
            })
    });
    let (root, git) = workspace.map_or((page.worktree.clone(), false), |ws| {
        (ws.root.clone(), ws.git)
    });
    let across = Item::Across(environment.clone(), root.clone(), Heading::Browser);
    view.folds.set(&across, true);
    let own = Item::Worktree(environment.clone(), page.worktree.clone());
    let open = view.folds.is_open(&own);
    let row = unfold_way(
        view,
        environment,
        listed_projects(hosts.own().work.as_ref()),
        (&root, git),
        &page.worktree,
        Heading::Browser,
        row,
    );
    // The repository's own heading lists it already, so its worktree's row,
    // which would list it again, is left as it was.
    if !matches!(row, Item::InTask(..)) {
        view.folds.set(&own, open);
    }
    row
}

/// The rows a bot's home or a project's own folder at `path` lists its pages
/// under, the outermost first; none for any other directory.
fn page_holders(
    keeper: &EnvironmentId,
    work: Option<&WorkSnapshot>,
    environment: &EnvironmentId,
    path: &Path,
) -> Vec<Item> {
    if environment != keeper {
        return Vec::new();
    }
    let mut projects = listed_projects(work).iter().filter(|p| !p.archived);
    projects
        .find_map(|p| {
            let project = Item::Project(keeper.clone(), p.id.clone());
            if p.folder == path && !path.as_os_str().is_empty() {
                return Some(vec![project]);
            }
            let bot = p.bots.iter().find(|bot| bot.is_home(path))?;
            Some(vec![
                project,
                Item::ProjectPart(keeper.clone(), p.id.clone(), nav::ProjectPart::Bots),
                Item::Bot(keeper.clone(), p.id.clone(), bot.id.clone()),
            ])
        })
        .unwrap_or_default()
}

/// Unfold the way to each page of `pages` that opened since the rows were
/// last built, so that it is seen where it hangs; whether there was one. The
/// cursor stays, and a page's row folded away since stays folded.
pub(crate) fn unfold_new_pages(
    view: &mut TreeView,
    hosts: &Hosts,
    pages: &[(EnvironmentId, nav::Page)],
    unlisted: &[(EnvironmentId, WorkspaceNode)],
) -> bool {
    let seen = std::mem::take(&mut view.pages_seen);
    view.pages_seen = pages.iter().map(|(_, page)| page.id).collect();
    let new: Vec<_> = pages
        .iter()
        .filter(|(_, page)| !seen.contains(&page.id))
        .collect();
    for (environment, page) in &new {
        unfold_to_page(view, environment, hosts, unlisted, page);
    }
    !new.is_empty()
}

/// What the window arranged before it closed comes back.
pub(crate) fn restore_organize(view: &mut TreeView, kept: Organize) -> Vec<Effect> {
    organize::restore(view, kept);
    Vec::new()
}

/// Only the active work listed, or the whole tree again, each folded as it
/// was left; the choice is kept.
pub(crate) fn active_only(view: &mut TreeView) -> Vec<Effect> {
    view.organize.active_only = !view.organize.active_only;
    std::mem::swap(&mut view.folds, &mut view.other_folds);
    view.revealed = None;
    vec![Effect::KeepOrganize(view.organize.clone())]
}

pub(crate) fn fold(view: &mut TreeView, row: &Item, open: bool) -> Vec<Effect> {
    view.folds.set(row, open);
    Vec::new()
}

pub(crate) fn toggle(view: &mut TreeView, row: &Item) -> Vec<Effect> {
    view.folds.toggle(row);
    Vec::new()
}

/// A row waiting on the user is a top-level row of its own with nothing to
/// fold, so the cursor on one is under none.
pub(crate) fn fold_top(view: &mut TreeView, sweep: Sweep) -> Vec<Effect> {
    let foldable = |row: &Item| !matches!(row, Item::Waiting(..));
    let under = view
        .selected
        .as_ref()
        .and_then(|row| view.top_of(row))
        .filter(|top| foldable(top))
        .cloned();
    let tops: Vec<Item> = view
        .rows()
        .iter()
        .filter(|row| foldable(row) && view.depth(row) == 0)
        .cloned()
        .collect();
    for row in &tops {
        let open = match sweep {
            Sweep::Others => under.as_ref() == Some(row),
            Sweep::All => false,
            Sweep::Unfold => true,
        };
        view.folds.set(row, open);
    }
    if sweep == Sweep::All && under.is_some() {
        view.selected = under;
    }
    Vec::new()
}

pub(crate) fn filter(view: &mut TreeView, text: String) -> Vec<Effect> {
    view.filter = text;
    Vec::new()
}

pub(crate) fn filtering(view: &mut TreeView, on: bool) -> Vec<Effect> {
    view.filtering = on;
    Vec::new()
}

/// Every worktree listed, or only those where something runs, looked at
/// afresh.
pub(crate) fn every_worktree(view: &mut TreeView, hosts: &crate::host::Hosts) -> Vec<Effect> {
    view.every_worktree = !view.every_worktree;
    let told = if view.every_worktree {
        "Every worktree is listed, those without sessions too"
    } else {
        "Only the worktrees with sessions are listed"
    };
    let mut effects = hosts.ask_each(Request::Relist);
    effects.push(Effect::Notice(told.into()));
    effects
}

pub(crate) fn move_cursor(state: &mut crate::state::ViewState, key: Key) -> Vec<Effect> {
    let before = state.tree.selected.clone();
    let mut effects = press(&mut state.tree, key);
    if key == Key::Into {
        let pages = state.content.pages();
        let unlisted = state.content.homes_unlisted(&state.hosts);
        let shown = state.content.active().cloned();
        build(
            &mut state.tree,
            &state.hosts,
            &pages,
            &unlisted,
            shown.as_ref(),
        );
        go_into(&mut state.tree);
    }
    if state.tree.selected != before
        && state.content.focus == crate::content::Area::Sidebar
        && let Some(row) = state.tree.selected.clone()
    {
        effects.extend(match key {
            Key::Down | Key::Up | Key::First | Key::Last => {
                crate::sidebar::preview_soon(state, Some(row))
            }
            Key::Fold | Key::Into | Key::Hidden => crate::content::preview_row(state, &row),
        });
    }
    effects
}

fn press(view: &mut TreeView, key: Key) -> Vec<Effect> {
    let rows = &view.built.rows;
    let current = view.selected.as_ref();
    let next = match key {
        Key::Down => nav::step(rows, current, 1),
        Key::Up => nav::step(rows, current, -1),
        Key::First => rows.first().cloned(),
        Key::Last => rows.last().cloned(),
        Key::Fold => {
            let Some(row) = current.cloned() else {
                return Vec::new();
            };
            if view.is_open(&row) && nav::holds(&row) {
                view.folds.set(&row, false);
                return Vec::new();
            }
            match view.parent(&row) {
                Some(up) => {
                    view.folds.set(&up, false);
                    Some(up)
                }
                None => return Vec::new(),
            }
        }
        Key::Hidden => {
            view.hide_dotfiles = !view.hide_dotfiles;
            return Vec::new();
        }
        Key::Into => {
            if let Some(row) = current.filter(|r| nav::holds(r)) {
                let row = row.clone();
                view.folds.set(&row, true);
                view.into = Some(row);
            }
            return Vec::new();
        }
    };
    view.selected = next;
    Vec::new()
}

/// How the rows read the entries of a directory of one environment.
type Read<'a> = dyn Fn(&Path) -> Vec<Entry> + 'a;

/// The rows built anew from the trees the host of each environment listed,
/// when one of them, the filter or the folds changed since they were last
/// built: each environment's projects, then
/// the sessions waiting on the user in all of them. A directory's entries
/// come from what its environment's host listed of it. The worktrees of
/// `unlisted`, which `pages` hang under and no host lists, are listed too.
pub(crate) fn build(
    view: &mut TreeView,
    hosts: &Hosts,
    pages: &[(EnvironmentId, nav::Page)],
    unlisted: &[(EnvironmentId, WorkspaceNode)],
    shown: Option<&Tab>,
) {
    let keeper = &hosts.environment;
    let own = facts(hosts.own().work.as_ref());
    let task_dirs: Vec<PathBuf> = nav::listed_tasks(&own.local_issues, &own.projects)
        .into_iter()
        .map(|task| task.dir.clone())
        .collect();
    // A task's worktrees are listed under its task alone; they are the
    // keeper's, as the tasks are. A project's repository stands for its
    // main checkout, its other worktrees listed beside it.
    let apart = |environment: &EnvironmentId, tree: &Tree| {
        let none: &[PathBuf] = &[];
        let dirs = if environment == keeper {
            &task_dirs[..]
        } else {
            none
        };
        let repositories: Vec<PathBuf> = own
            .projects
            .iter()
            .filter(|p| !p.archived)
            .flat_map(|p| p.repositories.iter())
            .filter(|m| m.is_in(environment, keeper))
            .map(|m| m.path.clone())
            .collect();
        nav::apart(tree, dirs, &repositories)
    };
    for (environment, host) in hosts.each() {
        view.folds.rest(
            environment,
            &apart(environment, facts(host.work.as_ref()).tree()),
        );
    }
    let from = (
        hosts
            .each()
            .map(|(e, h)| (e.clone(), h.versioned_work().map(|(revision, _)| revision)))
            .collect(),
        view.filter.clone(),
        view.folds.clone(),
        view.hide_dotfiles,
        pages.to_vec(),
        unlisted.to_vec(),
        view.making.iter().map(|p| p.row()).collect::<Vec<_>>(),
        view.organize.clone(),
        view.organize
            .active_only
            .then(|| (view.selected.clone(), shown.cloned())),
    );
    if view.built.from.as_ref() == Some(&from) {
        return;
    }
    view.built.from = Some(from);
    view.built.narrowed.clear();
    view.built.waiting.clear();
    view.built.narrowed_waiting.clear();
    let asked = RefCell::new(BTreeSet::new());
    view.built.keeper = keeper.clone();
    view.built.tasks = nav::listed_tasks(&own.local_issues, &own.projects)
        .into_iter()
        .filter_map(|t| Some((t.id.clone(), t.project.clone()?, t.dir.clone())))
        .collect();
    let projects = &facts(hosts.own().work.as_ref()).projects;
    let mut hidden = BTreeMap::new();
    for (environment, host) in hosts.each() {
        let facts = facts(host.work.as_ref());
        let mut whole = facts.tree().clone();
        for (_, workspace) in unlisted.iter().filter(|(e, _)| e == environment) {
            nav::list_beside(&mut whole, workspace);
        }
        let mut narrowed = nav::narrowed_with_projects(
            &apart(environment, &whole),
            &view.filter,
            &facts.checkpoints,
            projects,
            environment,
            keeper,
        );
        view.organize.order(environment, &mut narrowed);
        hidden.insert(
            environment.clone(),
            view.organize.hidden(environment, &narrowed),
        );
        let replies = replies(host.work.as_ref());
        let of = |tree: &Tree| {
            inbox(tree, replies)
                .into_iter()
                .map(|i| (environment.clone(), i))
        };
        view.built.waiting.extend(of(facts.tree()));
        view.built.narrowed_waiting.extend(of(&narrowed));
        view.built.narrowed.insert(environment.clone(), narrowed);
    }
    let reads: Vec<Box<Read<'_>>> = hosts
        .each()
        .map(|(environment, host)| {
            let facts = facts(host.work.as_ref());
            let asked = &asked;
            let hide = view.hide_dotfiles;
            Box::new(move |dir: &Path| {
                asked
                    .borrow_mut()
                    .insert((environment.clone(), dir.to_path_buf()));
                let mut entries = facts.entries.get(dir).cloned().unwrap_or_default();
                if hide {
                    entries.retain(|e| !tsumugi_model::files::is_hidden(&e.path));
                }
                entries
            }) as Box<Read<'_>>
        })
        .collect();
    let own_pages: Vec<Vec<nav::Page>> = hosts
        .each()
        .map(|(environment, _)| {
            pages
                .iter()
                .filter(|(e, _)| e == environment)
                .map(|(_, page)| page.clone())
                .collect()
        })
        .collect();
    let sources: Vec<nav::Source> = hosts
        .each()
        .zip(&reads)
        .zip(&own_pages)
        .map(|(((environment, host), read), pages)| {
            let facts = facts(host.work.as_ref());
            nav::Source {
                environment,
                tree: &view.built.narrowed[environment],
                read: read.as_ref(),
                github: &facts.github,
                issues: &facts.local_issues,
                pages,
                hidden: &hidden[environment],
            }
        })
        .collect();
    let resources = &facts(hosts.own().work.as_ref()).resources;
    let active = view.organize.active_only;
    let every = Folds::everything();
    let folds = if active { &every } else { &view.folds };
    let mut organized = nav::organized(&sources, keeper, projects, resources, folds);
    drop(sources);
    drop(reads);
    view.built.empty = std::mem::take(&mut organized.empty);
    if active {
        // The focused terminal stays even when switching to Active.
        let before: HashSet<&Item> = if view.built.active {
            view.built.rows.iter().collect()
        } else {
            HashSet::new()
        };
        let selected = view.selected.as_ref();
        organized = active::narrowed(
            &organized,
            |row| {
                let mut facts = row_facts(hosts, row);
                let focused = shows(shown, row, &facts);
                facts.held = (before.contains(row)
                    || view.revealed.as_ref() == Some(row)
                    || matches!(row.own(), Item::Terminal(..)) && focused)
                    && (selected == Some(row) || focused);
                facts
            },
            &view.folds,
        );
    }
    let mut levels = organized.levels;
    let mut rows = if active {
        organized.rows
    } else {
        nav::with_making(organized.rows, &view.making, &view.folds)
    };
    for row in &rows {
        if let Item::Pending(environment, root, _) = row {
            let at = levels
                .get(&Item::Workspace(environment.clone(), root.clone()))
                .copied()
                .unwrap_or(0);
            levels.insert(row.clone(), at + 1);
        }
    }
    rows.extend(
        view.built
            .narrowed_waiting
            .iter()
            .map(|(environment, i)| Item::Waiting(environment.clone(), i.session.id.clone())),
    );
    view.built.marked = rows
        .iter()
        .filter_map(|row| match row.own() {
            Item::Heading(environment, path, Heading::Files) if view.folds.is_open(row) => {
                Some((environment.clone(), path.clone()))
            }
            _ => None,
        })
        .collect();
    view.built.listed = asked.into_inner();
    view.built.github = rows
        .iter()
        .filter_map(|row| match row.own() {
            Item::GitHub(environment, root, listing) if view.folds.is_open(row) => {
                Some((environment.clone(), root.clone(), *listing))
            }
            _ => None,
        })
        .collect();
    if view.built.rows != rows {
        let next = active::cursor(
            &view.built.rows,
            &view.built.levels,
            &rows,
            view.selected.as_ref(),
        );
        if next != view.selected {
            // Closing this row can also switch tabs in the same update.
            view.selected = next;
            view.followed = shown.cloned();
        }
    }
    view.built.active = active;
    view.revealed = view.revealed.take().filter(|row| rows.contains(row));
    if view.built.rows != rows || view.built.levels != levels {
        view.built.levels = levels;
        view.built.rows = rows;
        view.built.times += 1;
    }
}

/// Whether the focused window shows what `row` stands for.
fn shows(shown: Option<&Tab>, row: &Item, facts: &active::Facts) -> bool {
    match shown {
        Some(Tab::Session(environment, id)) => facts
            .session
            .as_ref()
            .is_some_and(|(e, s)| e == environment && s == id),
        Some(Tab::BotHome { bot, .. }) => matches!(row.own(), Item::Bot(_, _, b) if b == bot),
        Some(Tab::Terminal(environment, id)) => {
            matches!(row.own(), Item::Terminal(e, t) if e == environment && t == id)
        }
        _ => false,
    }
}

/// What the list of active work knows of `row`: its session, who started
/// that, and whether it or its task runs, waits or failed.
fn row_facts(hosts: &Hosts, row: &Item) -> active::Facts {
    let own = row.own();
    if let Item::Task(_, id) = own {
        let work = hosts.own().work.as_ref();
        let status = facts(work)
            .local_issues
            .iter()
            .find(|issue| &issue.id == id)
            .map(|issue| crate::tone::issue_status(issue, work).state);
        return active::Facts {
            active: status.is_some_and(crate::tone::issue_needs_watching),
            ..Default::default()
        };
    }
    let chat = folded_chat(hosts, own);
    let Item::Session(environment, id) = chat.as_ref().unwrap_or(own) else {
        return active::Facts::default();
    };
    let work = hosts.work(environment);
    let tree = listed(work);
    let Some((_, session)) = nav::find(tree, id) else {
        return active::Facts::default();
    };
    let starter = match &session.requester {
        Some(requester) => requester.holder,
        None => session.parent,
    };
    let starter = starter.and_then(|by| {
        tree.sessions()
            .find(|(_, s)| s.delegation == Some(by))
            .map(|(_, s)| (environment.clone(), s.id.clone()))
    });
    active::Facts {
        session: Some((environment.clone(), id.clone())),
        starter,
        active: crate::standing::of(session, replies(work)).needs_watching(),
        held: false,
    }
}

/// The row gone into gives the selection to the first row under it once
/// that is listed, unless the selection has moved off it meanwhile.
pub(crate) fn go_into(view: &mut TreeView) {
    let Some(row) = view.into.clone() else {
        return;
    };
    if view.selected.as_ref() != Some(&row) {
        view.into = None;
        return;
    }
    let rows = &view.built.rows;
    let first = rows
        .iter()
        .position(|r| *r == row)
        .and_then(|at| rows.get(at + 1))
        .filter(|next| view.parent(next).as_ref() == Some(&row));
    if let Some(first) = first {
        view.selected = Some(first.clone());
        view.into = None;
    }
}

/// `path` was made in `worktree` of `environment`: the directories down to
/// it open, and it is selected once listed.
pub(crate) fn made(
    view: &mut TreeView,
    environment: &EnvironmentId,
    worktree: &Path,
    path: &Path,
    dir: bool,
) -> Vec<Effect> {
    let file = |path: &Path, dir: bool| Item::File {
        environment: environment.clone(),
        worktree: worktree.to_path_buf(),
        path: path.to_path_buf(),
        dir,
    };
    view.folds.set(
        &Item::Heading(environment.clone(), worktree.to_path_buf(), Heading::Files),
        true,
    );
    for up in path
        .ancestors()
        .skip(1)
        .take_while(|up| up.starts_with(worktree) && *up != worktree)
    {
        view.folds.set(&file(up, true), true);
    }
    view.landing = Some((view.selected.clone(), file(path, dir)));
    Vec::new()
}

/// What was made is selected once it is listed, unless the selection has
/// moved meanwhile.
pub(crate) fn land(view: &mut TreeView) {
    let Some((from, to)) = view.landing.take() else {
        return;
    };
    if view.selected != from {
        return;
    }
    if view.built.rows.contains(&to) {
        view.selected = Some(to);
    } else {
        view.landing = Some((from, to));
    }
}

/// A selected row that leaves the rows, as a waiting one does once its
/// session stops waiting, gives way to another rather than to nothing.
/// Only rows built anew are looked at: a row selected ahead of being
/// listed, as a session just started is, stays selected until it is.
pub(crate) fn keep_selection(view: &mut TreeView, showing: &Showing, work: Option<&WorkSnapshot>) {
    if view.kept_among == view.built.times {
        return;
    }
    view.kept_among = view.built.times;
    let shown = showing.tab.as_ref();
    let Some(place) = showing.place.clone().or_else(|| shown.and_then(page_place)) else {
        return;
    };
    let rows = &view.built.rows;
    let row =
        nav::row_kept(rows, listed(work), view.selected.as_ref(), shown, &place).or_else(|| {
            let gone = view.selected.as_ref().filter(|row| !rows.contains(row))?;
            matches!(gone.own(), Item::Browser(..) | Item::Terminal(..))
                .then(|| standing_row(view, work, shown?))
                .flatten()
                .filter(|row| rows.contains(row))
        });
    if row.is_some() {
        view.selected = row;
    }
}

/// A sidebar cursor chose this tab; following it back would move the
/// other section's cursor or choose another occurrence of the same row.
pub(crate) fn keep_cursor(view: &mut TreeView, tab: Tab) {
    view.followed = Some(tab);
}

/// The selection follows the focused window to what it now shows, however
/// it came to show it, unless the selection was moved elsewhere by hand.
pub(crate) fn follow_switch(
    view: &mut TreeView,
    showing: &Showing,
    work: Option<&WorkSnapshot>,
    sidebar: bool,
) {
    let now = showing.tab.clone();
    if now == view.followed {
        return;
    }
    let before = std::mem::replace(&mut view.followed, now.clone());
    if sidebar && view.selected.is_some() {
        return;
    }
    let Some(now) = now else {
        return;
    };
    let tree = listed(work);
    // The worktree the window is in follows what it shows.
    let place = place_of_tab(tree, terminals(work), &now)
        .or_else(|| page_place(&now))
        .or_else(|| showing.place.clone());
    let Some(place) = place else {
        return;
    };
    let row = nav::row_after_switch_with(
        &view.built.rows,
        tree,
        view.selected.as_ref(),
        (
            before.as_ref(),
            before
                .as_ref()
                .and_then(|tab| standing_row(view, work, tab)),
        ),
        (&now, standing_row(view, work, &now)),
        &place,
    );
    if let Some(row) = row.filter(|row| view.selected.as_ref() != Some(row)) {
        view.selected = Some(row);
    }
}

/// The bot's row that stands for what `tab` shows: its start screen, or its
/// Home Chat while that is the bot's only one. A bot with several Home Chats
/// lists each under its row, and any other tab has no bot's row.
pub(crate) fn bot_row_of(
    keeper: &EnvironmentId,
    work: Option<&WorkSnapshot>,
    tab: &Tab,
) -> Option<Item> {
    if tab.environment() != keeper {
        return None;
    }
    match tab {
        Tab::BotHome {
            environment,
            project,
            bot,
        } => Some(Item::Bot(environment.clone(), project.clone(), bot.clone())),
        Tab::Session(environment, id) => {
            let tree = listed(work);
            let (_, worktree, _) = tree.find(id)?;
            let bot = listed_projects(work)
                .iter()
                .filter(|p| !p.archived)
                .flat_map(|p| &p.bots)
                .find(|bot| bot.is_home(&worktree.worktree.path))?;
            (nav::sole_home_chat(tree, bot).as_deref() == Some(id.as_str()))
                .then(|| Item::Bot(environment.clone(), bot.project.clone(), bot.id.clone()))
        }
        _ => None,
    }
}

/// The row that stands for what `tab` shows while it has none of its own: as
/// [`bot_row_of`] says, and for a page or terminal folded under a bot or project,
/// the innermost row listed that it is under.
fn standing_row(view: &TreeView, work: Option<&WorkSnapshot>, tab: &Tab) -> Option<Item> {
    if let Tab::Terminal(environment, id) = tab {
        let (_, w, terminal) = listed(work).terminal(*id)?;
        let holders = bot_terminal_holders(
            &view.built.keeper,
            environment,
            listed_projects(work),
            &w.worktree.path,
            terminal,
        )?;
        return holders
            .into_iter()
            .chain([Item::Terminal(environment.clone(), *id)])
            .rev()
            .find(|row| view.built.rows.contains(row));
    }
    let Tab::Browser {
        environment,
        worktree,
        id,
    } = tab
    else {
        return bot_row_of(&view.built.keeper, work, tab);
    };
    let rows = &view.built.rows;
    let page = Item::Browser(environment.clone(), worktree.clone(), *id);
    let heading = Item::Heading(environment.clone(), worktree.clone(), Heading::Browser);
    if rows.contains(&page) {
        return Some(page);
    }
    page_holders(&view.built.keeper, work, environment, worktree)
        .into_iter()
        .chain([heading])
        .rev()
        .find(|row| rows.contains(row))
}

/// Where the page `tab` shows hangs. A page is of no worktree in the middle,
/// but its row is under one.
fn page_place(tab: &Tab) -> Option<Place> {
    match tab {
        Tab::Browser {
            environment,
            worktree,
            ..
        } => Some(Place::at(environment, worktree.clone())),
        _ => None,
    }
}

/// The keys have come into the tree: its cursor goes to the row of what the
/// focused window shows, unfolding the way to it. Under a filter the row is
/// selected only where the filter leaves it listed.
pub(crate) fn follow_shown(state: &mut crate::state::ViewState) {
    let Some(tab) = state.content.active().cloned() else {
        return;
    };
    let environment = tab.environment().clone();
    let work = state.hosts.work(&environment);
    if state.tree.filter.is_empty() {
        let tree = listed(work).clone();
        let projects = listed_projects(work).to_vec();
        match &tab {
            Tab::Session(_, id) => {
                reveal_session(&mut state.tree, &environment, &tree, &projects, id);
            }
            Tab::BotHome { project, bot, .. } => {
                for container in [
                    Item::Project(environment.clone(), project.clone()),
                    Item::ProjectPart(environment.clone(), project.clone(), nav::ProjectPart::Bots),
                ] {
                    state.tree.folds.set(&container, true);
                }
                state.tree.selected = Some(Item::Bot(environment, project.clone(), bot.clone()));
            }
            Tab::Terminal(_, id) => {
                reveal_terminal(&mut state.tree, &environment, &tree, &projects, *id);
            }
            Tab::Browser { worktree, id, .. } => {
                let unlisted = state.content.homes_unlisted(&state.hosts);
                let page = nav::Page {
                    worktree: worktree.clone(),
                    id: *id,
                };
                let row = unfold_to_page(
                    &mut state.tree,
                    &environment,
                    &state.hosts,
                    &unlisted,
                    &page,
                );
                state.tree.selected = Some(row);
            }
            _ => {}
        }
        return;
    }
    let place = place_of_tab(listed(work), terminals(work), &tab).or_else(|| page_place(&tab));
    let Some(place) = place else {
        return;
    };
    let view = &mut state.tree;
    let standing = standing_row(view, work, &tab);
    if let Some(row) = nav::row_of_with(
        &view.built.rows,
        listed(work),
        &environment,
        Some(&tab),
        &place,
        standing,
    ) {
        view.selected = Some(row);
    }
}

/// The status line says why the sessions cannot be listed while they
/// cannot, and takes it back once they can.
pub(crate) fn tell_failing(
    view: &mut TreeView,
    status: &mut StatusLine,
    work: Option<&WorkSnapshot>,
) -> Vec<Effect> {
    let now = facts(work).failing.clone();
    if now == view.failing {
        return Vec::new();
    }
    let last = std::mem::replace(&mut view.failing, now.clone());
    status_line::failing(status, last.as_deref(), now.as_deref())
}

/// Typing into the filter stops once the keys leave the sidebar or a menu
/// is opened, so the keys a menu names run what they name; what it narrowed
/// to stays.
pub(crate) fn leave_filter(view: &mut TreeView, left: bool) -> Vec<Effect> {
    if !(left && view.filtering) {
        return Vec::new();
    }
    view.filtering = false;
    vec![Effect::FilterFocus(false)]
}

/// A finished session or terminal is seen once the focused window shows it
/// while the user is in the window.
pub(crate) fn see_completions(
    view: &mut TreeView,
    environment: &EnvironmentId,
    shown: Option<&Tab>,
    focused: bool,
    work: Option<&WorkSnapshot>,
) {
    let shown = match (shown, focused) {
        (Some(Tab::Session(e, id)), true) if e == environment => Some(Viewed::Session(id.as_str())),
        (Some(Tab::Terminal(e, id)), true) if e == environment => Some(Viewed::Terminal(*id)),
        _ => None,
    };
    let next = view
        .completions
        .on(environment)
        .updated_judging(listed(work), replies(work), shown);
    view.completions.set(environment, next);
}

/// What the host of `environment` keeps read for the tree.
pub(crate) fn sight(view: &TreeView, environment: &EnvironmentId) -> TreeSight {
    let of = |paths: &BTreeSet<(EnvironmentId, PathBuf)>| {
        paths
            .iter()
            .filter(|(e, _)| e == environment)
            .map(|(_, path)| path.clone())
            .collect()
    };
    TreeSight {
        every_worktree: view.every_worktree,
        marked: of(&view.built.marked),
        listed: of(&view.built.listed),
        github: view
            .built
            .github
            .iter()
            .filter(|(e, ..)| e == environment)
            .map(|(_, root, listing)| (root.clone(), *listing))
            .collect(),
    }
}

/// The worktree `tab`'s thing is in, as the tree lists it.
pub fn place_of_tab(tree: &Tree, terminals: &[TerminalSession], tab: &Tab) -> Option<Place> {
    let at = |worktree: &std::path::Path| Place::at(tab.environment(), worktree);
    match tab {
        Tab::Browser { .. } => None,
        Tab::Session(_, id) => nav::find(tree, id).map(|(p, _)| at(p)),
        Tab::Terminal(_, id) => terminals.iter().find(|s| s.id == *id).map(|s| at(&s.cwd)),
        Tab::Draft { worktree, .. } => Some(at(worktree)),
        Tab::Viewer(_, path) => {
            tsumugi_model::innermost(tree.worktrees().map(|w| &w.worktree.path), path)
                .map(|w| at(w))
        }
        Tab::Drawn { session, .. } => nav::find(tree, session).map(|(p, _)| at(p)),
        Tab::GitHub { repository, .. } | Tab::CheckLog { repository, .. } => Some(at(repository)),
        Tab::Board(_) | Tab::BotHome { .. } => None,
        Tab::Diff { worktree, .. } => Some(at(worktree)),
    }
}

/// The title of the pull request or issue `tab` shows, as last listed.
pub fn github_title(work: Option<&WorkSnapshot>, tab: &Tab) -> Option<String> {
    match tab {
        Tab::GitHub {
            repository,
            listing,
            number,
            ..
        } => {
            let repo = github(work, repository)?;
            repo.item(*listing, *number)
                .map(|i| i.title.clone())
                .or_else(|| {
                    if *listing != Listing::Pulls {
                        return None;
                    }
                    facts(work)
                        .linked_pulls
                        .values()
                        .flatten()
                        .find(|pull| {
                            pull.key.number == *number
                                && pull.key.repository.eq_ignore_ascii_case(&repo.slug)
                        })
                        .map(|pull| pull.title.clone())
                })
        }
        _ => None,
    }
}

/// The title of the local issue the session `tab` shows was started for, so
/// its tab is named by what it works on rather than by the label made of it.
pub fn issue_title(issues: &[tsumugi_model::LocalIssue], tab: &Tab) -> Option<String> {
    let Tab::Session(_, id) = tab else {
        return None;
    };
    issues
        .iter()
        .find(|issue| issue.session.as_deref() == Some(id.as_str()))
        .map(|issue| issue.title.clone())
}

/// How `path` is named to the user when it is in the folder of one of
/// `tasks`: by the task's title, then the rest of the path below its
/// folder. The folder itself is named by the task's id, which says nothing
/// of the task at a glance.
pub fn task_named(path: &Path, tasks: &[tsumugi_model::LocalIssue]) -> Option<String> {
    let task = tasks
        .iter()
        .filter(|t| !t.dir.as_os_str().is_empty() && path.starts_with(&t.dir))
        .max_by_key(|t| t.dir.components().count())?;
    let rest = path.strip_prefix(&task.dir).ok()?;
    Some(if rest.as_os_str().is_empty() {
        task.title.clone()
    } else {
        format!("{}/{}", task.title, rest.display())
    })
}

/// Where the focused window is, while it shows something, a task's folder
/// named by the task of `tasks`.
pub fn crumbs(
    signals: &crate::content::TerminalSignals,
    showing: &Showing,
    work: Option<&WorkSnapshot>,
    tasks: &[tsumugi_model::LocalIssue],
) -> Option<Crumbs> {
    let tab = showing.tab.as_ref()?;
    let place = showing.place.as_ref()?;
    let tree = listed(work);
    let projects = &facts(work).projects;
    let project_named = |id: &str| {
        projects
            .iter()
            .find(|p| p.id == id)
            .map(|p| (p.name.clone(), false))
    };
    // A bot's home and a project task's folder are named by their project,
    // then by the bot or the task: their folders are named by ids.
    let bot = projects
        .iter()
        .flat_map(|p| p.bots.iter())
        .filter(|b| !b.home.as_os_str().is_empty() && place.worktree.starts_with(&b.home))
        .max_by_key(|b| b.home.components().count());
    let task = tasks
        .iter()
        .filter(|t| !t.dir.as_os_str().is_empty() && place.worktree.starts_with(&t.dir))
        .max_by_key(|t| t.dir.components().count());
    let (workspace, named) = if let Some(bot) = bot {
        let rest = place
            .worktree
            .strip_prefix(&bot.home)
            .unwrap_or(Path::new(""));
        let named = if rest.as_os_str().is_empty() {
            bot.name.clone()
        } else {
            format!("{}/{}", bot.name, rest.display())
        };
        (project_named(&bot.project), Some(named))
    } else if let Some(project) = task
        .and_then(|t| t.project.as_deref())
        .and_then(project_named)
    {
        (Some(project), task_named(&place.worktree, tasks))
    } else {
        let workspace = tree.workspace_of(&place.worktree).map(|w| {
            let name = task_named(&w.root, tasks).unwrap_or_else(|| w.name.clone());
            (name, w.scratch)
        });
        (workspace, task_named(&place.worktree, tasks))
    };
    let target = match tab {
        Tab::Browser { .. } => "Browser".into(),
        Tab::Session(_, id) => nav::find(tree, id)
            .map(|(_, s)| s.name.clone())
            .unwrap_or_else(|| id.clone()),
        Tab::Draft { .. } => "new session".into(),
        Tab::Terminal(..) | Tab::Diff { .. } => {
            crate::content::thing_name(signals, tree, terminals(work), tab)
        }
        Tab::Viewer(_, path) => path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        Tab::Drawn { width, height, .. } => format!("Image {width} × {height}"),
        Tab::GitHub { number, .. } => {
            github_title(work, tab).unwrap_or_else(|| format!("#{number}"))
        }
        Tab::CheckLog { job, .. } => format!("Log: {}", job.name),
        Tab::Board(_) => "Agents".into(),
        Tab::BotHome { .. } => "Home Chat".into(),
    };
    Some(Crumbs {
        workspace,
        worktree: place.worktree.clone(),
        named,
        bot: bot.is_some(),
        target,
    })
}

/// How many sessions work now.
pub fn working(work: Option<&WorkSnapshot>) -> usize {
    listed(work)
        .sessions()
        .filter(|(_, s)| s.state == State::Working)
        .count()
}

#[cfg(test)]
mod tests;
