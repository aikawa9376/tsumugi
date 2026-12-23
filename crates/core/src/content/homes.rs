//! What browser pages hang under: where a page opened now goes, what is
//! kept of a worktree so its pages stay listed while nothing runs in it, and
//! closing them once the directory is gone.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tsumugi_model::{EnvironmentId, Tree, WorkspaceNode, Worktree, WorktreeNode};

use super::{ContentView, Tab, close_showing};
use crate::chrome::status_line;
use crate::effect::Effect;
use crate::host::Hosts;
use crate::state::ViewState;
use crate::tree::nav::{self, Item};
use crate::tree::{self, Place};

/// How long the work host is left alone between looks for a directory it no
/// longer lists: a session ends before its worktree is deleted, and a
/// worktree where nothing runs can be deleted at any time.
const LOOK_AGAIN: Duration = Duration::from_secs(15);

/// The directories pages hang under, by their environment.
pub(crate) type Homes = BTreeMap<(EnvironmentId, PathBuf), Home>;

/// What is known of a directory pages hang under.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Home {
    /// Its workspace as last listed, holding it alone and nothing running.
    workspace: Option<WorkspaceNode>,
    /// It was listed, or the work host found it: only then can it go.
    seen: bool,
    look: Look,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Look {
    /// Not looked for since it was last listed.
    #[default]
    Due,
    /// The work host was asked, or will be.
    Asked,
    /// The work host answered since it was last listed.
    Answered,
}

/// The workspace of `tree` holding the worktree at `path`, with that worktree
/// alone and nothing running in it.
fn alone(tree: &Tree, path: &Path) -> Option<WorkspaceNode> {
    tree.workspaces.iter().find_map(|ws| {
        let w = ws.worktrees.iter().find(|w| w.worktree.path == path)?;
        Some(WorkspaceNode {
            root: ws.root.clone(),
            name: ws.name.clone(),
            git: ws.git,
            scratch: ws.scratch,
            branch: ws.branch.clone(),
            worktrees: vec![WorktreeNode {
                worktree: w.worktree.clone(),
                sessions: Vec::new(),
                terminals: Vec::new(),
            }],
        })
    })
}

/// Whether the project or the bot kept at `path` lists its pages itself,
/// whatever runs there.
fn kept_by_project(hosts: &Hosts, environment: &EnvironmentId, path: &Path) -> bool {
    *environment == hosts.environment
        && tree::listed_projects(hosts.work(environment))
            .iter()
            .filter(|p| !p.archived)
            .any(|p| p.folder == path || p.bots.iter().any(|bot| bot.is_home(path)))
}

/// What pages hang under is followed through each listing: one no longer
/// listed is looked for, as a listing leaves out a worktree where nothing
/// runs as it does one deleted.
pub(crate) fn follow_homes(state: &mut ViewState) -> Vec<Effect> {
    let pages = state.content.pages();
    let homes = &mut state.content.homes;
    if pages.is_empty() && homes.is_empty() {
        return Vec::new();
    }
    let open: Vec<(EnvironmentId, PathBuf)> = pages
        .into_iter()
        .map(|(e, page)| (e, page.worktree))
        .collect();
    homes.retain(|key, _| open.contains(key));
    for key in open {
        homes.entry(key).or_default();
    }
    let mut effects = Vec::new();
    for ((environment, path), home) in homes {
        let listed = state
            .hosts
            .work(environment)
            .and_then(|work| work.tree.listed.as_deref());
        let Some(listed) = listed else {
            continue;
        };
        if let Some(workspace) = alone(&listed.tree, path) {
            home.workspace = Some(workspace);
            home.seen = true;
            if home.look == Look::Answered {
                home.look = Look::Due;
            }
            continue;
        }
        if home.look == Look::Asked || kept_by_project(&state.hosts, environment, path) {
            continue;
        }
        effects.push(Effect::LookForPageHome {
            environment: environment.clone(),
            path: path.clone(),
            after: match home.look {
                Look::Answered => LOOK_AGAIN,
                _ => Duration::ZERO,
            },
        });
        home.look = Look::Asked;
    }
    effects
}

/// The work host was asked for the directory at `path`: whether it is there,
/// or none when that could not be told. The pages of one that is gone close,
/// unless it is listed again.
pub(crate) fn home_looked_for(
    state: &mut ViewState,
    environment: &EnvironmentId,
    path: &Path,
    there: Option<bool>,
) -> Vec<Effect> {
    let key = (environment.clone(), path.to_path_buf());
    let Some(home) = state.content.homes.get_mut(&key) else {
        return Vec::new();
    };
    home.look = Look::Answered;
    if there == Some(true) {
        home.seen = true;
    }
    let work = state.hosts.work(environment);
    let listed = tree::listed(work)
        .worktrees()
        .any(|w| w.worktree.path == path);
    if there != Some(false)
        || !home.seen
        || listed
        || kept_by_project(&state.hosts, environment, path)
    {
        return Vec::new();
    }
    let name = tree::task_named(path, tree::listed_issues(work)).unwrap_or_else(|| named(path));
    close_pages_in(&mut state.content, environment, path);
    status_line::notice(
        &mut state.chrome.status,
        format!("{name} is gone; closed its browser pages"),
    )
}

/// Close the pages hanging under `path` of `environment` or below it, which
/// is gone; whether there were any.
pub(crate) fn close_pages_in(
    view: &mut ContentView,
    environment: &EnvironmentId,
    path: &Path,
) -> bool {
    let gone = |tab: &Tab| {
        matches!(tab, Tab::Browser { environment: e, worktree, .. }
            if e == environment && worktree.starts_with(path))
    };
    let any = view.shown_in_layouts().into_iter().any(gone);
    if any {
        close_showing(view, gone, None);
    }
    any
}

fn named(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

impl ContentView {
    /// The workspaces of the worktrees pages hang under that `hosts` do not
    /// list, each holding that worktree alone, for the tree to list beside
    /// what they do.
    pub(crate) fn homes_unlisted(&self, hosts: &Hosts) -> Vec<(EnvironmentId, WorkspaceNode)> {
        self.homes
            .iter()
            .filter(|((environment, path), _)| {
                !tree::listed(hosts.work(environment))
                    .worktrees()
                    .any(|w| w.worktree.path == *path)
                    && !kept_by_project(hosts, environment, path)
            })
            .map(|((environment, path), home)| {
                let workspace = home.workspace.clone().unwrap_or_else(|| {
                    let scratch = *environment == hosts.environment && *path == self.scratch;
                    WorkspaceNode {
                        root: path.clone(),
                        name: if scratch {
                            "Scratch".into()
                        } else {
                            named(path)
                        },
                        git: false,
                        scratch,
                        branch: None,
                        worktrees: vec![WorktreeNode {
                            worktree: Worktree::plain(path),
                            sessions: Vec::new(),
                            terminals: Vec::new(),
                        }],
                    }
                });
                (environment.clone(), workspace)
            })
            .collect()
    }
}

/// What a page opened now for `environment` hangs under: the worktree, the
/// task's folder, the bot's home or the project's folder the keys are in, or
/// else the scratch folder. Never a worktree the keys have nothing to do
/// with, where the page would not be looked for.
pub(crate) fn browser_worktree(
    state: &ViewState,
    environment: &EnvironmentId,
    on_list: bool,
) -> PathBuf {
    let work = state.hosts.work(environment);
    let tree = tree::listed(work);
    let project = |id: &str| tree::listed_projects(work).iter().find(|p| p.id == id);
    // A project a work host keeps no folder for stands by its repository.
    let of_project = |id: &str| {
        let project = project(id)?;
        if !project.folder.as_os_str().is_empty() {
            return Some(project.folder.clone());
        }
        project
            .repositories
            .iter()
            .find(|m| m.is_in(environment, &state.hosts.environment))
            .map(|m| m.path.clone())
    };
    let of_bot = |project: &str, id: &str| {
        tree::listed_bot(work, project, id)
            .map(|bot| bot.home.clone())
            .filter(|home| !home.as_os_str().is_empty())
            .or_else(|| of_project(project))
    };
    let at_place = |place: Option<Place>| {
        place
            .filter(|p| p.environment == *environment)
            .map(|p| p.worktree)
    };
    let row = crate::sidebar::selected(state).filter(|_| on_list);
    let here = match (row.as_ref().map(Item::own), state.content.active()) {
        (
            Some(Item::Project(_, id) | Item::ProjectPart(_, id, _) | Item::Resource(_, id, _)),
            _,
        ) => of_project(id),
        (Some(Item::Bot(_, project, id)), _) => of_bot(project, id),
        (Some(Item::Task(_, id)), _) => tree::listed_issues(work)
            .iter()
            .find(|issue| issue.id == *id)
            .map(|issue| issue.dir.clone()),
        (Some(row), _) => at_place(nav::place_of(tree, row)),
        (
            None,
            Some(Tab::Browser {
                environment: e,
                worktree,
                ..
            }),
        ) if e == environment => return worktree.clone(),
        (None, Some(Tab::BotHome { project, bot, .. })) => of_bot(project, bot),
        (None, _) => at_place(state.content.place.clone()),
    };
    let keeps = *environment == state.hosts.environment;
    let projects = tree::listed_projects(work);
    let tasks = nav::listed_tasks(tree::listed_issues(work), projects);
    let kept: Vec<&PathBuf> = projects
        .iter()
        .filter(|p| keeps && !p.archived)
        .flat_map(|p| std::iter::once(&p.folder).chain(p.bots.iter().map(|b| &b.home)))
        .chain(tasks.iter().filter(|_| keeps).map(|t| &t.dir))
        .filter(|dir| !dir.as_os_str().is_empty())
        .collect();
    let homes = state
        .content
        .homes
        .keys()
        .filter(|(e, _)| e == environment)
        .map(|(_, path)| path);
    let holds = tree
        .worktrees()
        .map(|w| &w.worktree.path)
        .chain(kept)
        .chain(homes);
    here.filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| {
            tsumugi_model::innermost(holds, &dir)
                .cloned()
                .unwrap_or(dir)
        })
        .or_else(|| {
            let scratch = &state.content.scratch;
            (keeps && !scratch.as_os_str().is_empty()).then(|| scratch.clone())
        })
        .or_else(|| {
            tree.workspaces
                .iter()
                .find(|ws| ws.scratch)
                .map(|ws| ws.root.clone())
        })
        // A machine with nothing listed still has its root to list it under.
        .unwrap_or_else(|| PathBuf::from("/"))
}

#[cfg(test)]
mod tests;
