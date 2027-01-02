//! What a right click on a sidebar row, a tab, a row of the details panel or
//! a diff offers: the actions its keys would run there.

use tsumugi_model::{EnvironmentId, Session};

use crate::actions::{Action, Group};
use crate::content::Tab;
use crate::tree::nav::{Heading, Item, ProjectPart};

/// What a menu was opened on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Agent(EnvironmentId, String),
    /// A project's heading in Agents, by the row of that project in the
    /// tree.
    Heading(Item),
    Row(Item),
    /// The `+` of a row: what starts work where the row is, and nothing
    /// else its menu offers.
    Start(Item),
    Tab(Tab),
    /// Row `at` of the overview's links, and whether it is a file.
    Link {
        at: usize,
        file: bool,
    },
    /// Row `at` of the details panel's pinned resources, and whether it is a
    /// path.
    Pinned {
        at: usize,
        file: bool,
    },
    /// Row `at` of the details panel's list, a commit of the log.
    Commit {
        at: usize,
    },
    /// Row `at` of the details panel's list, a file of a change.
    Change {
        at: usize,
    },
    /// The details panel's Resources where no row is.
    Panel,
    /// The details panel where no row is, on a tab that shows a
    /// repository's changes or log.
    Code,
    /// The lines of a diff tab, where its cursor is.
    Lines(Tab),
    /// The `+` of what is written: what it takes attached.
    Attach(crate::attach::Input),
}

/// Where the environment of a menu's heading works, as far as its menu
/// goes: the window knows how its connection stands, the rules do not.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reach {
    /// On this computer, with no work machine to reach.
    #[default]
    Here,
    /// On a work machine; `retryable` while the window waits to try it
    /// again.
    Machine { retryable: bool },
}

impl Target {
    pub(crate) fn in_details(&self) -> bool {
        matches!(
            self,
            Self::Link { .. }
                | Self::Pinned { .. }
                | Self::Commit { .. }
                | Self::Change { .. }
                | Self::Panel
                | Self::Code
        )
    }
}

/// `action` as a right-click menu offers it, by what its row in the table
/// of actions calls it there.
fn offer(action: Action) -> (Action, &'static str) {
    let label = action.spec().row.map_or(action.spec().name, |r| r.label);
    (action, label)
}

/// Whether `action` is about the panes of a split tab and idle in any other.
pub(super) fn needs_split(action: &Action) -> bool {
    matches!(
        action,
        Action::WindowLayoutTall
            | Action::WindowLayoutFat
            | Action::TabRename
            | Action::WindowLayoutGrid
            | Action::ConsoleBroadcastToggle
    )
}

/// The actions offered on `target`, each with what the menu calls it.
/// `session` is the session the row or tab is for, when it is for one;
/// `reach` says where the machine of a workspace or a worktree is.
pub fn entries(
    target: &Target,
    session: Option<&Session>,
    reach: Reach,
) -> Vec<(Action, &'static str)> {
    let here = [
        Action::SessionNew,
        Action::ShellOpen,
        Action::NeovimOpen,
        Action::BrowserOpen,
        Action::LocalIssues,
    ]
    .map(offer);
    let ending = session.map(|_| offer(Action::SessionStop));
    let rename = session.map(|_| offer(Action::SessionRename));
    let unread = session.map(|_| offer(Action::SessionMarkUnread));
    let restart = session
        .filter(|s| s.rest.is_some())
        .map(|_| offer(Action::SessionRestart));
    let mute = offer(Action::NotificationsMute);
    let machine: Vec<_> = match reach {
        Reach::Here => Vec::new(),
        Reach::Machine { retryable } => retryable
            .then(|| offer(Action::MachineRetry))
            .into_iter()
            .chain([offer(Action::MachinePair), offer(Action::MachineEditor)])
            .collect(),
    };
    // The key says where a row opens, as in fern.
    let opens = [
        Action::CursorGo,
        Action::CursorSplit,
        Action::CursorVsplit,
        Action::CursorTab,
    ]
    .map(offer);
    // What is copied, and what going to a row that folds does, depend on
    // the row, so they are named here rather than in the table.
    let copy_path = (Action::CursorCopy, "Copy path");
    let copy_name = (Action::CursorCopy, "Copy name");
    let fold = (Action::CursorGo, "Fold or unfold");
    let close = offer(Action::CursorClose);
    let makes = [Action::FileNew, Action::DirectoryNew].map(offer);
    let close_tab = offer(Action::TabClose);
    let stop_terminal = offer(Action::TerminalStop);
    // A diff is opened where the cursor is, as `details.neovim` finds it.
    let diffs = [Action::DetailsNeovim, Action::DetailsOpenDiff].map(offer);
    let resources = [
        Action::ResourceAdd,
        Action::MemoAdd,
        Action::ResourceCapture,
        Action::ResourceCaptureLater,
        Action::ResourceRecordClip,
    ]
    .map(offer);
    match target {
        Target::Agent(environment, id) => {
            let mut entries = entries(
                &Target::Row(Item::Session(environment.clone(), id.clone())),
                session,
                reach,
            );
            entries.insert(opens.len(), offer(Action::AgentsReveal));
            entries
        }
        // Folding is the tree's row's own; a heading folds by its keys.
        Target::Heading(row) => entries(&Target::Row(row.clone()), session, reach)
            .into_iter()
            .filter(|(action, _)| *action != Action::CursorGo)
            .collect(),
        Target::Row(Item::ProjectPart(_, _, ProjectPart::Tasks)) => vec![
            fold,
            (Action::SessionNew, "New task…"),
            offer(Action::ProjectOpen),
        ],
        Target::Row(Item::ProjectPart(_, _, ProjectPart::Bots)) => {
            vec![fold, offer(Action::BotAdd), offer(Action::ProjectOpen)]
        }
        // With one Home Chat, the bot's row is its session's too.
        Target::Row(Item::Bot(..)) => [(Action::CursorGo, "Open Home Chat")]
            .into_iter()
            .chain(restart)
            .chain(unread)
            .chain([
                offer(Action::BotEdit),
                offer(Action::BotReset),
                offer(Action::BotTidy),
            ])
            .chain(
                session
                    .filter(|s| s.rest.is_none())
                    .map(|_| offer(Action::BotTidyEnd)),
            )
            .chain([offer(Action::BotDelete)])
            .chain(ending)
            .collect(),
        Target::Row(Item::ProjectPart(_, _, ProjectPart::Repositories)) => vec![
            fold,
            offer(Action::WorkspaceAdd),
            offer(Action::ProjectOpen),
        ],
        Target::Row(Item::ProjectPart(_, _, ProjectPart::Resources)) => {
            vec![
                fold,
                offer(Action::ResourceAdd),
                offer(Action::MemoAdd),
                offer(Action::ProjectOpen),
            ]
        }
        Target::Row(Item::Resource(..)) => {
            vec![(Action::CursorGo, "Open"), offer(Action::ResourceRemove)]
        }
        Target::Row(Item::ProjectPart(_, _, ProjectPart::Issues)) => vec![
            fold,
            (Action::SessionNew, "New issue…"),
            offer(Action::ProjectOpen),
        ],
        Target::Row(Item::Task(..)) => vec![
            fold,
            offer(Action::TaskStart),
            offer(Action::TaskSync),
            offer(Action::WorktreeMerge),
            offer(Action::TaskStop),
            offer(Action::TaskHide),
            offer(Action::ProjectOpen),
        ],
        Target::Row(Item::Gathered(row) | Item::InTask(_, row) | Item::InProject(_, row)) => {
            entries(&Target::Row((**row).clone()), session, reach)
        }
        Target::Row(Item::Session(_, _) | Item::Waiting(_, _)) => opens
            .into_iter()
            .chain(restart)
            .chain(rename)
            .chain(unread)
            .chain([mute, copy_name])
            .chain(here)
            .chain([close])
            .chain(ending)
            .collect(),
        Target::Row(Item::Terminal(_, _)) => opens
            .into_iter()
            .chain([offer(Action::TerminalRename), copy_name])
            .chain(here)
            .chain([close, stop_terminal])
            .collect(),
        Target::Row(Item::File { dir: false, .. }) => opens
            .into_iter()
            .chain([copy_path])
            .chain(here)
            .chain(makes)
            .chain([close])
            .collect(),
        Target::Row(Item::Worktree(_, _)) => opens
            .into_iter()
            .chain([copy_path, mute])
            .chain(here)
            .chain([
                offer(Action::WorkspacePin),
                offer(Action::WorktreeNew),
                offer(Action::WorktreeStatusTodo),
                offer(Action::WorktreeStatusInProgress),
                offer(Action::WorktreeStatusInReview),
                offer(Action::WorktreeStatusCompleted),
                offer(Action::WorktreeStatusClear),
                offer(Action::WorktreeDiff),
                offer(Action::WorktreeBranch),
                offer(Action::WorktreeReview),
                offer(Action::WorktreeExplain),
                offer(Action::WorktreeNotes),
                offer(Action::WorktreeMerge),
                offer(Action::WorktreeClose),
                offer(Action::WorktreeDelete),
                offer(Action::WorktreeCleanup),
                offer(Action::WorktreeSleep),
                offer(Action::WorktreeWake),
            ])
            .chain(machine)
            .collect(),
        Target::Row(Item::Workspace(_, _)) => [fold, copy_path, mute]
            .into_iter()
            .chain(here)
            .chain([
                offer(Action::WorkspacePin),
                offer(Action::WorktreeNew),
                offer(Action::WorktreeDiff),
                offer(Action::WorktreeBranch),
                offer(Action::WorktreeReview),
                offer(Action::WorktreeExplain),
                offer(Action::WorktreeNotes),
                offer(Action::WorktreeCleanup),
                offer(Action::ProjectOpen),
                offer(Action::WorkspaceRemove),
            ])
            .chain(machine)
            .collect(),
        Target::Row(Item::Pending(..)) => Vec::new(),
        Target::Row(Item::File { dir: true, .. }) => [fold, copy_path]
            .into_iter()
            .chain(here)
            .chain(makes)
            .collect(),
        Target::Row(Item::Browser(..)) => opens.into_iter().chain(here).chain([close]).collect(),
        Target::Row(Item::Heading(_, _, Heading::Files)) => {
            [fold].into_iter().chain(here).chain(makes).collect()
        }
        Target::Row(Item::Across(..) | Item::Heading(..) | Item::GitHub(..)) => {
            [fold].into_iter().chain(here).collect()
        }
        Target::Row(Item::GitHubItem(..)) => {
            [(Action::CursorGo, "Show"), offer(Action::CursorBrowse)]
                .into_iter()
                .chain(here)
                .collect()
        }
        Target::Row(Item::LocalIssue(..)) => vec![
            (Action::CursorGo, "Open"),
            offer(Action::IssueEdit),
            offer(Action::IssueDone),
            offer(Action::IssueClose),
            offer(Action::IssueReopen),
            (Action::TaskHide, "Hide issue"),
        ],
        Target::Row(Item::GitHubFailed(..)) => here.into_iter().collect(),
        Target::Row(Item::Project(..)) => here
            .into_iter()
            .chain([
                offer(Action::WorkspaceAdd),
                offer(Action::BotAdd),
                offer(Action::ProjectOpen),
                mute,
                fold,
            ])
            .collect(),
        Target::Start(Item::Project(..)) => here
            .into_iter()
            .chain([offer(Action::WorkspaceAdd)])
            .collect(),
        Target::Start(Item::Workspace(..) | Item::Worktree(..)) => here
            .into_iter()
            .chain([offer(Action::WorktreeNew)])
            .collect(),
        Target::Start(_) => here.into_iter().collect(),
        Target::Tab(tab) => {
            let mut items = vec![offer(Action::ShellVsplit), offer(Action::ShellSplit)];
            items.extend(
                [
                    Action::WindowLayoutTall,
                    Action::WindowLayoutFat,
                    Action::WindowLayoutGrid,
                    Action::TabRename,
                ]
                .map(offer),
            );
            match tab {
                Tab::Session(..) => {
                    items.extend([close_tab].into_iter().chain(rename).chain(ending))
                }
                Tab::Terminal(..) => items.extend([
                    offer(Action::ConsoleBroadcastToggle),
                    offer(Action::TerminalRename),
                    close_tab,
                    stop_terminal,
                ]),
                Tab::Draft { .. } => {}
                _ => items.push(close_tab),
            }
            items
        }
        Target::Link { file, .. } => [Action::CursorGo, Action::CursorCopy]
            .map(offer)
            .into_iter()
            .chain(file.then(|| offer(Action::CursorReveal)))
            .chain([offer(Action::ResourceKeep)])
            .collect(),
        Target::Pinned { file, .. } => opens
            .into_iter()
            .chain([offer(Action::CursorCopy)])
            .chain(file.then(|| offer(Action::CursorReveal)))
            .chain([offer(Action::ResourceEdit), offer(Action::ResourceRemove)])
            .collect(),
        Target::Commit { .. } => diffs
            .into_iter()
            .chain(
                [
                    Action::LogOpenRemote,
                    Action::LogCopyHash,
                    Action::LogExplain,
                    Action::LogBranch,
                    Action::LogWorktree,
                    Action::LogCherryPick,
                    Action::LogRevert,
                ]
                .map(offer),
            )
            .collect(),
        Target::Change { .. } => diffs.to_vec(),
        Target::Panel => resources.to_vec(),
        Target::Code => diffs.into_iter().chain(resources).collect(),
        Target::Lines(_) => vec![offer(Action::DiffNeovim)],
        Target::Attach(_) => [
            Action::AttachScreenshot,
            Action::AttachScreenshotLater,
            Action::AttachScreenClip,
            Action::AttachFile,
            Action::AttachBrowse,
            Action::AttachLink,
            Action::AttachIssue,
        ]
        .map(offer)
        .to_vec(),
    }
}

/// [`entries`] in the groups the menu draws apart, each entry in the group
/// its row in the table of actions puts it in.
pub fn groups(
    target: &Target,
    session: Option<&Session>,
    reach: Reach,
    dismiss: bool,
) -> Vec<Vec<(Action, &'static str)>> {
    let group = |a: &Action| a.spec().row.map_or(Group::Go, |r| r.group);
    let mut out: Vec<Vec<(Action, &'static str)>> = Vec::new();
    let mut actions = entries(target, session, reach);
    if dismiss
        && let Some(at) = actions.iter().position(|(a, _)| {
            *a == Action::SessionMarkUnread
                || (matches!(target, Target::Tab(Tab::Session(..))) && *a == Action::SessionRename)
        })
    {
        actions.insert(at + 1, offer(Action::SessionDismissReplyWait));
    }
    for entry in actions {
        match out.last_mut() {
            Some(g) if g.last().is_some_and(|(a, _)| group(a) == group(&entry.0)) => g.push(entry),
            _ => out.push(vec![entry]),
        }
    }
    out
}

#[cfg(test)]
mod tests;
