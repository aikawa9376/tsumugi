//! The tree as one column of items: the projects, each with its tasks and
//! its workspaces, each worktree's headings and what they hold, then the
//! sessions waiting on the user.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use tsumugi_model::github::Listing;
use tsumugi_model::{EnvironmentId, Tree};

mod cycle;
mod keep;
mod opens;
mod query;
mod rows;
#[cfg(test)]
mod tests;

pub use cycle::*;
pub use keep::*;
pub use opens::*;
pub use query::*;
pub(crate) use rows::listed_under;
pub use rows::*;

/// A row of the tree, by the environment it belongs to and its own identity
/// there.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Item {
    /// A session waiting on the user, listed in the inbox.
    Waiting(EnvironmentId, String),
    /// A workspace, by the repository or directory it is.
    Workspace(EnvironmentId, PathBuf),
    Worktree(EnvironmentId, PathBuf),
    /// A heading of a repository, by its root, holding the rows of one kind
    /// from every worktree of it.
    Across(EnvironmentId, PathBuf, Heading),
    /// A row of what runs, listed again under its repository's heading.
    /// Boxed rather than flattened so that every row stands for what its own
    /// row does through [`Item::own`].
    Gathered(Box<Item>),
    /// A heading of a worktree, holding the rows of one kind.
    Heading(EnvironmentId, PathBuf, Heading),
    Session(EnvironmentId, String),
    /// A shell or a Neovim tsumugi runs, by the daemon's id.
    Terminal(EnvironmentId, u128),
    /// A page of the browser, under the Browser heading of the worktree it
    /// was opened in.
    Browser(EnvironmentId, PathBuf, crate::content::BrowserId),
    /// A file or a directory of a worktree, under its Files heading.
    File {
        environment: EnvironmentId,
        worktree: PathBuf,
        path: PathBuf,
        dir: bool,
    },
    /// What is open on GitHub of a repository, by its root.
    GitHub(EnvironmentId, PathBuf, Listing),
    /// A pull request or an issue open on GitHub, by its number.
    GitHubItem(EnvironmentId, PathBuf, Listing, u64),
    /// A local issue, by its working directory and identity.
    LocalIssue(EnvironmentId, PathBuf, String),
    /// Why what is open on GitHub could not be read.
    GitHubFailed(EnvironmentId, PathBuf, Listing),
    /// A worktree being made, by the root of the workspace it is made in and
    /// its number.
    Pending(EnvironmentId, PathBuf, u64),
    /// A project the user named, by the environment whose work host keeps
    /// it and its id.
    Project(EnvironmentId, String),
    /// A heading of a project, by the project's id.
    ProjectPart(EnvironmentId, String, ProjectPart),
    /// A resource of a project, by the project's id and the resource's.
    Resource(EnvironmentId, String, String),
    /// A task of a project: a local issue of it, by the issue's id.
    Task(EnvironmentId, String),
    /// A bot of a project, by the project's id and the bot's; its Home Chats,
    /// when it has several, and its browser pages are listed under it.
    Bot(EnvironmentId, String, String),
    /// A row of what a task's work runs, listed again under the task, by
    /// the task's id.
    InTask(String, Box<Item>),
    /// A row of a repository listed again under another project it belongs
    /// to, by that project's id: its first project lists it as its own.
    InProject(String, Box<Item>),
}

/// What a project's heading holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProjectPart {
    Tasks,
    Bots,
    Repositories,
    Resources,
    Issues,
}

impl ProjectPart {
    pub fn name(self) -> &'static str {
        match self {
            ProjectPart::Tasks => "Tasks",
            ProjectPart::Bots => "Bots",
            ProjectPart::Repositories => "Repositories",
            ProjectPart::Resources => "Resources",
            ProjectPart::Issues => "Issues",
        }
    }
}

/// What a worktree's heading holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Heading {
    Files,
    Sessions,
    Terminals,
    Neovim,
    Browser,
}

impl Heading {
    pub const ALL: [Heading; 5] = [
        Heading::Files,
        Heading::Sessions,
        Heading::Terminals,
        Heading::Neovim,
        Heading::Browser,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Heading::Files => "Files",
            Heading::Sessions => "Sessions",
            Heading::Terminals => "Terminals",
            Heading::Neovim => "Neovim",
            Heading::Browser => "Browser",
        }
    }
}

impl Item {
    pub fn environment(&self) -> &EnvironmentId {
        match self {
            Item::Waiting(environment, _)
            | Item::Workspace(environment, _)
            | Item::Worktree(environment, _)
            | Item::Across(environment, ..)
            | Item::Heading(environment, ..)
            | Item::Session(environment, _)
            | Item::Terminal(environment, _)
            | Item::Browser(environment, ..)
            | Item::File { environment, .. }
            | Item::GitHub(environment, ..)
            | Item::GitHubItem(environment, ..)
            | Item::LocalIssue(environment, ..)
            | Item::GitHubFailed(environment, ..)
            | Item::Pending(environment, ..)
            | Item::Project(environment, _)
            | Item::ProjectPart(environment, ..)
            | Item::Resource(environment, ..)
            | Item::Bot(environment, ..)
            | Item::Task(environment, _) => environment,
            Item::Gathered(own) | Item::InTask(_, own) | Item::InProject(_, own) => {
                own.environment()
            }
        }
    }

    /// The row this one is a second row of, or else itself.
    pub fn own(&self) -> &Item {
        match self {
            Item::Gathered(own) | Item::InTask(_, own) | Item::InProject(_, own) => own.own(),
            _ => self,
        }
    }

    /// The key used to remember whether a node is folded.
    pub fn fold_key(&self) -> Option<String> {
        let key = match self {
            Item::InProject(project, own) => {
                return own.fold_key().map(|key| format!("{project}/{key}"));
            }
            // A task's worktree is listed under its task alone, so its rows
            // fold as they would anywhere.
            Item::InTask(_, own) => return own.fold_key(),
            Item::Workspace(_, root) => format!("ws:{}", root.display()),
            Item::Worktree(_, path) => format!("wt:{}", path.display()),
            Item::Across(_, root, heading) => format!("across-{heading:?}:{}", root.display()),
            Item::Heading(_, path, heading) => format!("{heading:?}:{}", path.display()),
            Item::GitHub(_, root, listing) => format!("github-{listing:?}:{}", root.display()),
            Item::Project(_, id) => format!("project:{id}"),
            Item::ProjectPart(_, id, part) => format!("project-{part:?}:{id}"),
            Item::Task(_, id) => format!("task:{id}"),
            Item::Bot(_, _, id) => format!("bot:{id}"),
            Item::File {
                worktree,
                path,
                dir: true,
                ..
            } => format!("dir:{}:{}", worktree.display(), path.display()),
            _ => return None,
        };
        Some(format!("{}@{key}", self.environment()))
    }

    /// Whether the node shows the rows under it before it is unfolded: a
    /// worktree's files and what is open on GitHub are read only once asked
    /// for, and a worktree of a repository would repeat the rows its
    /// repository's headings list.
    fn starts_open(&self) -> bool {
        if let Item::InProject(_, own) | Item::InTask(_, own) = self {
            return own.starts_open();
        }
        !matches!(
            self,
            Item::Worktree(..)
                | Item::Heading(_, _, Heading::Files)
                | Item::File { .. }
                | Item::GitHub(..)
        )
    }
}

/// Which nodes of the tree are folded: those the user folded or unfolded,
/// each as they left it, and the rest as they start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folds {
    /// Whether each node the user folded or unfolded is open. Kept as the
    /// user left it rather than against how the node starts, since a
    /// workspace starts otherwise once something runs in it or stops.
    chosen: HashMap<String, bool>,
    /// The workspaces where nothing runs, which start folded.
    resting: HashSet<(EnvironmentId, PathBuf)>,
    /// Every node open but those read only once asked for.
    everything: bool,
}

impl Folds {
    pub fn choices(&self) -> &HashMap<String, bool> {
        &self.chosen
    }

    pub fn restore_choices(&mut self, choices: HashMap<String, bool>) {
        self.chosen = choices;
    }
    /// Whether `item` shows the rows under it. A row that does not fold has
    /// none to show.
    pub fn is_open(&self, item: &Item) -> bool {
        if self.everything {
            return item.fold_key().is_some()
                && !matches!(
                    item.own(),
                    Item::Heading(_, _, Heading::Files) | Item::File { .. } | Item::GitHub(..)
                );
        }
        item.fold_key().is_some_and(|k| {
            self.chosen
                .get(&k)
                .copied()
                .unwrap_or_else(|| item.starts_open() && !self.rests(item))
        })
    }

    fn rests(&self, item: &Item) -> bool {
        match item {
            Item::InProject(_, own) => self.rests(own),
            Item::Workspace(environment, root) => self
                .resting
                .iter()
                .any(|(e, r)| e == environment && r == root),
            _ => false,
        }
    }

    /// Folds that list every session, task and bot there is, whatever the
    /// user folded, reading no directory and nothing on GitHub.
    pub(crate) fn everything() -> Self {
        Self {
            everything: true,
            ..Self::default()
        }
    }

    pub fn set(&mut self, item: &Item, open: bool) {
        if let Some(key) = item.fold_key() {
            self.chosen.insert(key, open);
        }
    }

    /// Notes which workspaces of `environment`'s `tree` hold no session and
    /// no terminal, so that they start folded.
    pub fn rest(&mut self, environment: &EnvironmentId, tree: &Tree) {
        self.resting.retain(|(e, _)| e != environment);
        self.resting.extend(
            tree.workspaces
                .iter()
                .filter(|ws| {
                    ws.worktrees
                        .iter()
                        .all(|w| w.sessions.is_empty() && w.terminals.is_empty())
                })
                .map(|ws| (environment.clone(), ws.root.clone())),
        );
    }

    pub fn toggle(&mut self, item: &Item) {
        let open = self.is_open(item);
        self.set(item, !open);
    }
}
