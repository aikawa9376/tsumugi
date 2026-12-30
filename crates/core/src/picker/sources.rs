//! What the picker lists beside sessions and directories: the worktrees the
//! tree lists, the resources projects keep, the files of the project shown
//! and the actions Tsumugi runs. Each source ranks its own rows by the fuzzy
//! match and cuts them at the cap it is given.

use std::path::{Path, PathBuf};

use tsumugi_model::{EnvironmentId, Resource, Tree};

use super::Choice;
use super::fuzzy::{Query, best};
use crate::actions::{ACTIONS, Action};
use crate::host::Hosts;
use crate::tree::{self, Place};

/// A worktree to go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeOffer {
    pub environment: EnvironmentId,
    pub path: PathBuf,
    /// Its branch, else the name of its directory.
    pub name: String,
    /// The workspace it belongs to.
    pub place: String,
}

/// A resource to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceOffer {
    pub environment: EnvironmentId,
    pub resource: Resource,
}

/// A bot of a project, whose Home Chat, soul or memory to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotOffer {
    pub environment: EnvironmentId,
    /// The name of its project.
    pub project: String,
    pub bot: tsumugi_model::bot::Bot,
    /// The file of it to open; its Home Chat when none.
    pub file: Option<BotFile>,
}

/// A file of a bot's home.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotFile {
    Soul,
    Memory,
}

impl BotOffer {
    /// The file's name, none for the Home Chat.
    pub fn file_name(&self) -> Option<&'static str> {
        self.file.map(|file| match file {
            BotFile::Soul => "SOUL.md",
            BotFile::Memory => "MEMORY.md",
        })
    }

    /// The path of the file it opens, none for the Home Chat.
    pub fn path(&self) -> Option<PathBuf> {
        self.file.map(|file| match file {
            BotFile::Soul => self.bot.soul(),
            BotFile::Memory => self.bot.memory(),
        })
    }
}

/// The bots of the projects this computer's host keeps, not archived: each
/// one's Home Chat, and once something is typed its soul and memory too,
/// ranked by the bot's and its project's names.
pub(super) fn bots(
    hosts: &Hosts,
    limit: Option<&super::go::CurrentProject>,
    query: &str,
    cap: usize,
) -> Vec<Choice> {
    let environment = &hosts.environment;
    let projects = tree::listed_projects(hosts.own().work.as_ref());
    let offers = projects
        .iter()
        .filter(|p| !p.archived && limit.is_none_or(|c| c.id.as_ref() == Some(&p.id)))
        .flat_map(|p| p.bots.iter().map(move |bot| (p, bot)))
        .flat_map(|(project, bot)| {
            [None, Some(BotFile::Soul), Some(BotFile::Memory)].map(|file| BotOffer {
                environment: environment.clone(),
                project: project.name.clone(),
                bot: bot.clone(),
                file,
            })
        });
    let query = Query::new(query);
    if query.is_empty() {
        return offers
            .filter(|o| o.file.is_none())
            .take(cap)
            .map(Choice::Bot)
            .collect();
    }
    best(
        offers.filter_map(|o| {
            let text = format!(
                "{} {} {}",
                o.bot.name,
                o.file_name().unwrap_or_default(),
                o.project
            );
            query
                .rank_named(&text, &o.bot.name)
                .map(|rank| (rank, Choice::Bot(o)))
        }),
        cap,
    )
}

/// A file of a worktree to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileOffer {
    pub environment: EnvironmentId,
    pub worktree: PathBuf,
    /// Its path from the root of the worktree.
    pub path: String,
    /// The worktree's [`Searched::within`].
    pub within: String,
}

impl FileOffer {
    /// The file's path as listed: from the directory searched, through the
    /// worktree it is in.
    pub fn shown(&self) -> String {
        match self.within.as_str() {
            "" => self.path.clone(),
            within => format!("{within}/{}", self.path),
        }
    }

    /// The file's name, and the directory it is in as listed.
    pub fn parts(&self) -> (String, String) {
        let shown = self.shown();
        match shown.rsplit_once('/') {
            Some((dir, name)) => (name.to_string(), dir.to_string()),
            None => (shown, String::new()),
        }
    }

    pub fn absolute(&self) -> PathBuf {
        self.worktree.join(&self.path)
    }
}

/// A worktree to make, as typed, in the project of the worktree shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWorktreeOffer {
    pub environment: EnvironmentId,
    /// A worktree of the project it is made in.
    pub from: PathBuf,
    /// The project's name.
    pub project: String,
    pub name: String,
}

/// A branch of the repository of the project shown, to go to or switch to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchOffer {
    pub environment: EnvironmentId,
    /// The worktree shown, which a switch changes and whose repository it is
    /// of.
    pub worktree: PathBuf,
    pub point: tsumugi_model::StartPoint,
    /// Its last commit's subject.
    pub subject: String,
    /// The worktree it is checked out in, if any.
    pub checked_out: Option<PathBuf>,
}

impl BranchOffer {
    /// The name of the local branch it is, or is checked out as.
    pub fn local(&self) -> String {
        match &self.point {
            tsumugi_model::StartPoint::Remote { branch, .. } => branch.clone(),
            other => other.name(),
        }
    }
}

/// A conversation an agent kept, found holding the words typed, to show or
/// resume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationOffer {
    pub environment: EnvironmentId,
    pub found: tsumugi_model::Found,
    /// The session of this instance that holds it, if one does.
    pub session: Option<String>,
}

/// What the host is asked to search the conversations for, for `query`:
/// none while nothing is typed.
pub fn conversation_words(query: &str) -> Option<String> {
    Some(query.trim().to_string()).filter(|q| !q.is_empty())
}

/// The conversations the host of `environment` found holding what `query`
/// asks for, in the order it found them, at most `cap`; none until it has
/// searched for it.
pub fn conversations(
    hosts: &Hosts,
    environment: &EnvironmentId,
    query: &str,
    cap: usize,
) -> Vec<Choice> {
    let Some(work) = hosts.work(environment) else {
        return Vec::new();
    };
    let Some(found) = conversation_words(query).and_then(|w| work.pick.conversations.get(&w))
    else {
        return Vec::new();
    };
    let sessions = work.tree.sessions();
    found
        .iter()
        .take(cap)
        .map(|f| {
            let session = sessions
                .iter()
                .find(|s| s.agent == f.past.agent && s.session_id == f.past.id)
                .map(|s| s.id.clone());
            Choice::Conversation(ConversationOffer {
                environment: environment.clone(),
                found: f.clone(),
                session,
            })
        })
        .collect()
}

/// An action to run, as the keys and menus name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionOffer {
    /// The name the file of bindings calls it.
    pub name: &'static str,
    /// What the menu bar, a menu or the keys help calls it.
    pub label: String,
}

impl ActionOffer {
    /// The action itself.
    pub fn action(&self) -> Option<Action> {
        self.name.parse().ok()
    }
}

/// Every worktree of every environment `hosts` holds, in the tree's order
/// with nothing typed, else the best `cap` for what is typed against
/// `workspace/worktree`.
pub(super) fn worktrees(
    hosts: &Hosts,
    limit: Option<&super::go::CurrentProject>,
    focus: Option<&Place>,
    query: &str,
    cap: usize,
) -> Vec<Choice> {
    let typed = query.trim();
    let query = Query::new(query);
    let offers = hosts.each().flat_map(|(environment, host)| {
        let tree: &Tree = tree::listed(host.work.as_ref());
        tree.workspaces
            .iter()
            .filter(move |ws| limit.is_none_or(|c| c.contains(environment, &ws.root)))
            .flat_map(move |ws| {
                ws.worktrees.iter().map(move |w| WorktreeOffer {
                    environment: environment.clone(),
                    path: w.worktree.path.clone(),
                    name: w.worktree.branch.clone().unwrap_or_else(|| {
                        w.worktree
                            .path
                            .file_name()
                            .map(|f| f.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    }),
                    place: ws.name.clone(),
                })
            })
    });
    if query.is_empty() {
        return offers.take(cap).map(Choice::Worktree).collect();
    }
    let offers: Vec<WorktreeOffer> = offers.collect();
    let named = offers.iter().any(|o| o.name.eq_ignore_ascii_case(typed));
    let mut rows = best(
        offers.into_iter().filter_map(|o| {
            let text = format!("{}/{}", o.place, o.name);
            query
                .rank_named(&text, &o.name)
                .map(|rank| (rank, Choice::Worktree(o)))
        }),
        cap,
    );
    // What matches no worktree's name is a worktree to make, last so that
    // choosing the first row still goes to one that exists.
    if !named
        && limit.is_none()
        && let Some(focus) = focus
        && let Some(ws) = hosts
            .work(&focus.environment)
            .and_then(|w| w.tree.tree().workspace_of(&focus.worktree))
    {
        rows.push(Choice::NewWorktree(NewWorktreeOffer {
            environment: focus.environment.clone(),
            from: focus.worktree.clone(),
            project: ws.name.clone(),
            name: typed.into(),
        }));
    }
    rows
}

/// The branches of the repository of `focus`, the worktree shown, as the
/// host listed them, newest first with nothing typed, else the best `cap`
/// for what is typed against the name and the last commit's subject. A
/// remote's branch is left out where a local branch has its name, as both
/// come to the same.
pub fn branches(hosts: &Hosts, focus: Option<&Place>, query: &str, cap: usize) -> Vec<Choice> {
    use tsumugi_model::StartPoint;
    let Some(focus) = focus else {
        return Vec::new();
    };
    let Some(listed) = hosts
        .work(&focus.environment)
        .and_then(|w| w.pick.branches.get(&focus.worktree))
    else {
        return Vec::new();
    };
    let local = |name: &str| {
        listed
            .iter()
            .any(|c| matches!(&c.point, StartPoint::Local { branch } if branch == name))
    };
    let offers = listed
        .iter()
        .filter(|c| match &c.point {
            StartPoint::Local { .. } => true,
            StartPoint::Remote { branch, .. } => !local(branch),
            StartPoint::Head | StartPoint::Rev { .. } => false,
        })
        .map(|c| BranchOffer {
            environment: focus.environment.clone(),
            worktree: focus.worktree.clone(),
            point: c.point.clone(),
            subject: c.subject.clone(),
            checked_out: c.checked_out.clone(),
        });
    let query = Query::new(query);
    if query.is_empty() {
        return offers.take(cap).map(Choice::Branch).collect();
    }
    best(
        offers.filter_map(|o| {
            let name = o.point.name();
            query
                .rank_named(&format!("{name} {}", o.subject), &name)
                .map(|rank| (rank, Choice::Branch(o)))
        }),
        cap,
    )
}

/// The resources the projects of `hosts` keep, those of the project of
/// `focus` before the others, each group ranked among its own.
pub(super) fn resources(
    hosts: &Hosts,
    limit: Option<&super::go::CurrentProject>,
    focus: Option<&Place>,
    query: &str,
    cap: usize,
) -> Vec<Choice> {
    let query = Query::new(query);
    let mut here = Vec::new();
    let mut elsewhere = Vec::new();
    for (environment, host) in hosts.each() {
        let Some(work) = host.work.as_ref() else {
            continue;
        };
        let project = focus
            .filter(|p| p.environment == *environment)
            .map(|p| crate::resources::owner(work, &p.worktree));
        for resource in &work.tree.resources {
            if let Some(c) = limit
                && !c.contains(environment, &resource.project)
                && !c.folder.as_ref().is_some_and(|p| {
                    p.environment == *environment && p.worktree == resource.project
                })
            {
                continue;
            }
            let offer = ResourceOffer {
                environment: environment.clone(),
                resource: resource.clone(),
            };
            let group = match Some(&resource.project) == project.as_ref() {
                true => &mut here,
                false => &mut elsewhere,
            };
            group.push(offer);
        }
    }
    let ranked = |offers: Vec<ResourceOffer>| {
        if query.is_empty() {
            return offers.into_iter().map(Choice::Resource).collect();
        }
        best(
            offers.into_iter().filter_map(|o| {
                let title = o.resource.title();
                let text = format!(
                    "{title} {} {}",
                    o.resource.target,
                    o.resource.note.as_deref().unwrap_or_default()
                );
                query
                    .rank_named(&text, &title)
                    .map(|rank| (rank, Choice::Resource(o)))
            }),
            usize::MAX,
        )
    };
    ranked(here)
        .into_iter()
        .chain(ranked(elsewhere))
        .take(cap)
        .collect()
}

/// A worktree whose files the picker searches, and the way to it from the
/// directory the picker was opened on, empty for that directory itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Searched {
    pub place: Place,
    pub within: String,
}

/// The worktrees whose files are searched from `at`: `at` alone in git;
/// outside it, as in a task's folder, `at` and every git worktree `tree`
/// lists inside it, since git lists no files of `at` itself.
pub fn searched_in(tree: &Tree, at: &Place) -> Vec<Searched> {
    let in_git = tree
        .workspaces
        .iter()
        .filter(|ws| ws.git)
        .flat_map(|ws| &ws.worktrees)
        .any(|w| w.worktree.path == at.worktree);
    let inside = tree
        .workspaces
        .iter()
        .filter(|ws| ws.git && !in_git)
        .flat_map(|ws| &ws.worktrees)
        .filter_map(|w| {
            let within = w.worktree.path.strip_prefix(&at.worktree).ok()?;
            (!within.as_os_str().is_empty()).then(|| Searched {
                place: Place::at(&at.environment, w.worktree.path.clone()),
                within: within.to_string_lossy().replace('\\', "/"),
            })
        });
    std::iter::once(Searched {
        place: at.clone(),
        within: String::new(),
    })
    .chain(inside)
    .collect()
}

/// The files of the worktrees `searched`, as their hosts listed them: the
/// best `cap` for what is typed against their path as listed, in the order
/// listed with nothing typed.
pub fn files(hosts: &Hosts, searched: &[Searched], query: &str, cap: usize) -> Vec<Choice> {
    let listed = searched.iter().flat_map(|s| {
        let files = hosts
            .work(&s.place.environment)
            .and_then(|w| w.pick.files.get(&s.place.worktree));
        files.into_iter().flatten().map(move |path| FileOffer {
            environment: s.place.environment.clone(),
            worktree: s.place.worktree.clone(),
            path: path.clone(),
            within: s.within.clone(),
        })
    });
    let query = Query::new(query);
    if query.is_empty() {
        return listed.take(cap).map(Choice::File).collect();
    }
    best(
        listed.filter_map(|offer| {
            query
                .rank_path(Path::new(&offer.shown()))
                .map(|rank| (rank, Choice::File(offer)))
        }),
        cap,
    )
}

/// What an action is called where it is listed: the menu bar's name, else
/// the keys help's, else a right-click menu's, else the name bindings use.
fn label(spec: &crate::actions::ActionSpec) -> String {
    spec.bar
        .or(spec.says)
        .or(spec.row.map(|r| r.label))
        .unwrap_or(spec.name)
        .to_string()
}

/// The actions a binding can name alone, in the order of the key reference,
/// or the best `cap` for what is typed against their label and name.
pub fn actions(query: &str, cap: usize, running_chat: bool) -> Vec<Choice> {
    let query = Query::new(query);
    let named: Vec<&crate::actions::ActionSpec> = ACTIONS
        .iter()
        .filter(|s| running_chat || s.action != Action::BotTidyEnd)
        .filter(|s| s.action != Action::None && s.action.number().is_none())
        .collect();
    let offer = |s: &crate::actions::ActionSpec| ActionOffer {
        name: s.name,
        label: label(s),
    };
    if query.is_empty() {
        return named
            .into_iter()
            .take(cap)
            .map(|s| Choice::Action(offer(s)))
            .collect();
    }
    best(
        named.into_iter().filter_map(|s| {
            let o = offer(s);
            let text = format!("{} {}", o.label, o.name);
            query
                .rank_named(&text, &o.label)
                .map(|rank| (rank, Choice::Action(o)))
        }),
        cap,
    )
}
