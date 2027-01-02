//! The details panel as the window holds it: what it describes, which of its
//! tabs it shows and how far into it it has gone, the groups folded or shown
//! whole, and what the panel asks the work host to read.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use tsumugi_model::config::UsageSettings;
use tsumugi_model::github::Checks;
use tsumugi_model::links::{Kind as LinkKind, Link, Links};
use tsumugi_model::repository::{Branch, Change, Rev, Spot};
use tsumugi_model::{ConversationStats, EnvironmentId, Note, Process, Session, TerminalResourceId};
use tsumugi_protocol::{
    Account, AgentFacts, DetailsWork, GateStatus, ReadinessRead, RepositorySight, Seq, SessionRead,
    Sight, UnmergedWorktree, WorkSnapshot,
};

use super::{
    Below, BranchCard, Compared, Component, CutLine, DetailsLayout, DetailsTab, Drill, Entry, Fact,
    Gauge, Group, Listing, NodeCard, OperationCard, PastRow, Placed, Related, Shot, Source,
    StepLine, Subject, Surface, TaskDetail, TreeCard, View, about, below_entries, context_gauge,
    file_link, grouped, newest_first, node_by_key, related, running, say_behind, shown_gauges,
    task_detail, timeline_entries, tree_at,
};
use crate::content::{Opening, Showing, Tab};
use crate::effect::Effect;
use crate::host::Work;
use crate::settings::DetailsSettings;
use crate::tree::nav::Item;
use tsumugi_model::timeline::Timeline;
use tsumugi_model::usage::ShownLimits;

/// What the window shows that the details panel reads by.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    pub resource_context: Option<PathBuf>,
    pub project: Option<String>,
    pub bot: Option<(String, String)>,
    /// The environment of what is shown, which the session and the files
    /// the panel lists are of.
    pub environment: EnvironmentId,
    /// The session shown in the middle, by its id.
    pub session: Option<String>,
    /// The worktree shown.
    pub worktree: Option<PathBuf>,
    /// Whether the details panel is open.
    pub open: bool,
    /// The account whose usage the panel shows, when what is shown has one.
    pub usage: Option<Account>,
    /// Which of the account's usage limits the panel shows for the profile in
    /// sight.
    pub usage_limits: ShownLimits,
    /// The images the shown session's console drew.
    pub drawn: Vec<Shot>,
    pub settings: DetailsSettings,
    /// What the overview's About says of the session shown.
    pub about: Vec<Fact>,
    /// The row of the tree the panel describes in place of what is shown: an
    /// environment's heading, or a pull request's or an issue's row.
    pub selected: Option<Item>,
    /// What the panel is made of.
    pub layout: DetailsLayout,
    /// Components known to have nothing to show for this target.
    pub absent: std::collections::BTreeSet<Component>,
    /// Whether the middle is at a worktree or shows a session, which the
    /// window is described by; with neither, the environment is.
    pub described: bool,
}

mod absent;
pub(crate) use absent::settle_tabs;
use absent::{Inputs, TabId};
mod agents;
pub use agents::{IssueAgent, IssueAgents};

pub struct IssueOverview<'a> {
    pub record: &'a tsumugi_model::LocalIssue,
    pub bot: Option<&'a tsumugi_model::bot::Bot>,
    pub live: IssueAgents<'a>,
    pub after: Vec<&'a tsumugi_model::LocalIssue>,
}

impl Shown {
    pub fn issue_id(&self) -> Option<&str> {
        match self.selected.as_ref()?.own() {
            Item::LocalIssue(_, _, id) | Item::Task(_, id) => Some(id),
            _ => None,
        }
    }

    pub fn issue<'a>(&self, work: &'a WorkSnapshot) -> Option<IssueOverview<'a>> {
        let id = self.issue_id()?;
        let all = &work.tree.local_issues;
        let record = all.iter().find(|issue| issue.id == id)?;
        let bot = record
            .bot
            .as_ref()
            .and_then(|id| crate::tree::listed_bot(Some(work), record.project.as_deref()?, id));
        Some(IssueOverview {
            record,
            bot,
            live: IssueAgents::of(record, work),
            after: record.followed(all),
        })
    }

    /// The host and its readings for the rows drawn in Details.
    pub fn joined<'a>(
        &self,
        hosts: &'a crate::host::Hosts,
        readings: &'a crate::host::Readings,
    ) -> Option<Work<'a>> {
        hosts.joined(&self.environment, readings)
    }

    pub fn bot<'a>(&self, work: &'a WorkSnapshot) -> Option<&'a tsumugi_model::bot::Bot> {
        let (project, id) = self.bot.as_ref()?;
        crate::tree::listed_bot(Some(work), project, id)
    }
    pub fn project<'a>(&self, w: &'a WorkSnapshot) -> Option<&'a tsumugi_model::project::Project> {
        let id = self.project.as_ref()?;
        w.tree.projects.iter().find(|p| &p.id == id)
    }

    pub(crate) fn resource_dir(&self) -> Option<PathBuf> {
        self.resource_context
            .clone()
            .or_else(|| self.worktree.clone())
    }

    /// What the panel describes: the row selected, or else what the window
    /// shows, or else, with nothing of it to tell, the environment shown.
    pub fn subject(&self) -> Subject {
        match &self.selected {
            _ if self.issue_id().is_some() => Subject::LocalIssue,
            _ if self.bot.is_some() => Subject::Bot,
            _ if self.project.is_some() => Subject::Project,
            Some(Item::GitHubItem(..)) => Subject::Github,
            _ if !self.described => Subject::Environment,
            _ => Subject::Session,
        }
    }

    /// The tabs and the foot of what the panel describes.
    pub fn surface(&self) -> Surface {
        let mut base = self.base();
        if self.subject() != Subject::Environment {
            let mut status = self.layout.surface(Subject::Environment);
            if let Some(first) = status.tabs.first_mut() {
                first.title = "Status".into();
            }
            base.tabs.extend(status.tabs);
        }
        base
    }
    fn base(&self) -> Surface {
        let mut surface = self.arrangement(self.tab_key());
        let mut index = 0;
        surface.tabs.retain(|tab| {
            let keep = self.visible(index, tab);
            index += 1;
            keep
        });
        surface
    }

    fn visible(&self, index: usize, tab: &DetailsTab) -> bool {
        index == 0
            || tab.components.is_empty()
            || tab
                .components
                .iter()
                .any(|p| !self.absent.contains(&p.component))
    }

    fn arrangement(&self, (subject, checkout): (Subject, bool)) -> Surface {
        let mut surface = self.layout.surface(subject);
        if checkout {
            use Component as C;
            surface.tabs.retain_mut(|tab| {
                tab.components.retain_mut(|p| {
                    if p.component == C::Running {
                        p.folded = Some(false);
                    }
                    !matches!(
                        p.component,
                        C::Timeline
                            | C::About
                            | C::TurnSnapshots
                            | C::Prompts
                            | C::Messages
                            | C::Subagents
                            | C::Sessions
                            | C::History
                    )
                });
                !tab.components.is_empty()
            });
        }
        surface
    }

    fn checkout_row(&self) -> bool {
        self.subject() == Subject::Session
            && matches!(
                self.selected,
                Some(Item::Workspace(..) | Item::Worktree(..))
            )
    }

    fn tab_key(&self) -> (Subject, bool) {
        (
            self.subject(),
            self.checkout_row() && self.layout.session.is_none(),
        )
    }
}

/// What the window tells the details panel of what it shows, beyond the
/// session and the worktree the tree follows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Told {
    pub drawn: Vec<Shot>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Details {
    /// While following the sidebar, remember the content tab (if any) it left visible.
    pub(crate) sidebar_tab: Option<Option<crate::content::Tab>>,
    pub drill: Drill,
    /// The groups the user folded or unfolded against how they are placed.
    pub toggled: HashSet<Group>,
    /// The entries' groups shown whole, past their first few.
    pub opened: HashSet<Group>,
    /// The timeline's trees the user folded or unfolded against how they
    /// show at first, by the session and the tree.
    pub trees: HashSet<(String, String)>,
    /// The nodes of the timeline's rollup the user folded or unfolded against
    /// how they show at first, by the session and the node.
    pub nodes: HashSet<(String, String)>,
    pub shown: Shown,
    /// The tab last shown of each subject.
    tabs: HashMap<(Subject, bool), TabId>,
    tab_inputs: Option<Inputs>,
    /// The work and the spot the selection was last brought in line with.
    refreshed: Option<(Seq, Option<Spot>)>,
}

/// A key on the details panel's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Down,
    Up,
    First,
    Last,
    /// Go to, open or show the row selected, as `Enter` does.
    Open,
    /// Open the row selected as `how` says: an image goes where it says,
    /// and any other row opens as with [`Key::Open`] when `how` opens in
    /// place, and not at all otherwise.
    OpenIn(Opening),
    Fold,
    Copy,
    Reveal,
    /// Stage the change selected, or unstage it when only staged.
    Stage,
    /// Stage every change of the worktree.
    StageAll,
    /// Discard the change selected, once asked.
    Discard,
    /// Write a commit message in the prompt, and commit with it.
    Commit,
    /// As [`Key::Commit`], replacing the last commit, once asked.
    Amend,
    Pull,
    Push,
    /// Push over the remote's branch where nobody else changed it, once asked.
    ForcePush,
    /// Write a pull request in the prompt, and open it with what is sent.
    CreatePull,
    /// Ask the recipe's agent to write the pull request, which is put in the
    /// prompt to be read and sent.
    DraftPull,
    /// Ask the recipe's agent to write the commit message, which is put in the
    /// prompt to be read and sent.
    GenerateCommit,
    /// Open a draft in the worktree whose prompt asks the recipe's agent to fix
    /// what refused the last commit.
    FixCommit,
    /// Give up the merge, rebase, cherry-pick or revert in progress, once
    /// asked.
    Abort,
    /// Go on with the operation in progress once its conflicts are resolved.
    Resume,
    /// Write the base the branch is compared with in the prompt.
    Base,
    /// Open a draft in the worktree whose prompt asks the agent to resolve
    /// the conflicts.
    Resolve,
    /// Open the diff of the selected change in the user's Neovim.
    Neovim,
    /// Open the diff of the selected change in a diff tab.
    OpenDiff,
    /// Copy the full hash of the commit selected in the log.
    LogCopyHash,
    /// Open the commit selected in the log on GitHub.
    LogOpenRemote,
    /// Open a draft whose prompt asks an agent to explain the commit.
    LogExplain,
    /// Write the name of a branch to make at the commit in the prompt.
    LogBranch,
    /// Ask for a worktree that starts at the commit.
    LogWorktree,
    /// Cherry-pick the commit onto the branch checked out, once asked.
    LogCherryPick,
    /// Revert the commit on the branch checked out, once asked.
    LogRevert,
}

/// How the panel scrolls what is not a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroll {
    Down,
    Up,
    HalfDown,
    HalfUp,
    Top,
    Bottom,
}

/// What is done with an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Use {
    Open(Opening),
    Copy,
    Reveal,
}

/// A component as the tab shown or the foot holds it, with the rows it
/// lists, the first of them at `at` of the panel's list.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub placed: Placed,
    /// Its place among the components in sight, the foot's after the tab's.
    pub place: usize,
    pub at: usize,
    pub rows: Vec<Entry>,
    /// Whether it is of the foot.
    pub foot: bool,
    /// What all its rows come to, folded or not, as the line that folds
    /// them says it; none for a component that lists no rows.
    pub said: Option<String>,
}

/// The tab shown, as the surface of what the panel describes has it.
pub fn shown_tab(details: &Details) -> Option<DetailsTab> {
    let tabs = details.shown.surface().tabs;
    tabs.get(details.drill.tab()).or(tabs.first()).cloned()
}

/// The components in sight: the shown tab's, then the foot's, with whether
/// each is of the foot.
fn status(details: &Details) -> bool {
    let shown = &details.shown;
    (shown.subject() == Subject::Environment) || details.drill.tab() >= shown.base().tabs.len()
}
fn in_sight(details: &Details) -> Vec<(Placed, bool)> {
    let tab = shown_tab(details).map(|t| t.components).unwrap_or_default();
    let foot = if status(details) {
        details.shown.layout.surface(Subject::Environment).foot
    } else {
        details.shown.base().foot
    };
    tab.into_iter()
        .map(|p| (p, false))
        .chain(foot.into_iter().map(|p| (p, true)))
        .collect()
}

/// Whether a component of `component` is in sight.
pub fn shows(details: &Details, component: Component) -> bool {
    in_sight(details)
        .iter()
        .any(|(p, _)| p.component == component)
}

/// The group the rows of `component` are listed under, if it lists any.
fn group_of(component: Component) -> Option<Group> {
    Some(match component {
        Component::Timeline => Group::Timeline,
        Component::Running => Group::Running,
        Component::Processes => Group::Processes,
        Component::ProjectSessions => Group::ProjectSessions,
        Component::ProjectTasks => Group::ProjectTasks,
        Component::ProjectRepositories => Group::ProjectRepositories,
        Component::ProjectBots => Group::ProjectBots,
        Component::ProjectReports => Group::ProjectReports,
        Component::BotSetup => Group::BotSetup,
        Component::BotFiles => Group::BotFiles,
        Component::BotConnectors => Group::BotConnectors,
        Component::BotSchedules => Group::BotSchedules,
        Component::Schedules => Group::Schedules,
        Component::Profiles => Group::Profiles,
        Component::Ports => Group::Ports,
        Component::Session | Component::About => Group::About,
        Component::Sessions => Group::Sessions,
        Component::Messages => Group::Messages,
        Component::Subagents => Group::Agents,
        Component::Artifacts => Group::Artifacts,
        Component::Images => Group::Images,
        Component::Links => Group::Links,
        Component::Files => Group::Files,
        Component::Pinned => Group::Pinned,
        Component::Changes => Group::Changed,
        Component::Log => Group::Log,
        Component::Prompts => Group::Prompts,
        Component::History => Group::History,
        _ => return None,
    })
}

/// Whether `group` starts folded as it is placed in sight.
fn placed_folded(details: &Details, group: Group) -> bool {
    in_sight(details)
        .iter()
        .find(|(p, _)| group_of(p.component) == Some(group))
        .is_some_and(|(p, _)| p.starts_folded())
}

/// Whether `group` is folded now.
pub fn is_folded(details: &Details, group: Group) -> bool {
    placed_folded(details, group) != details.toggled.contains(&group)
}

/// The window told the panel `told`.
pub(crate) fn tell(details: &mut Details, told: Told) -> Vec<Effect> {
    details.shown.drawn = told.drawn;
    Vec::new()
}

/// The panel shows the usage of `account`, the one the prompt of `tab` goes
/// to, for a session or a draft whose agent the host says has usage limits;
/// none otherwise.
pub(crate) fn follow_usage(
    details: &mut Details,
    tab: Option<&Tab>,
    account: Account,
    facts: Option<&AgentFacts>,
    usage_limits: ShownLimits,
) {
    let shows = matches!(tab, Some(Tab::Session(_, _) | Tab::Draft { .. }))
        && facts.is_some_and(|f| f.usage_limits);
    let usage = shows.then_some(account);
    if details.shown.usage != usage {
        details.shown.usage = usage;
    }
    let usage_limits = if shows {
        usage_limits
    } else {
        ShownLimits::ALL
    };
    if details.shown.usage_limits != usage_limits {
        details.shown.usage_limits = usage_limits;
    }
}

/// The panel is open while its side panel is shown, reads by the settings
/// and is made as the layout says. A tab no longer in the layout gives way
/// to the last there is.
pub(crate) fn follow_settings(
    details: &mut Details,
    open: bool,
    settings: &DetailsSettings,
    layout: &DetailsLayout,
) {
    details.shown.open = open;
    if details.shown.settings != *settings {
        details.shown.settings = settings.clone();
    }
    if details.shown.layout != *layout {
        let offset = details
            .drill
            .tab()
            .checked_sub(details.shown.base().tabs.len());
        details.shown.layout = layout.clone();
        let count = details.shown.base().tabs.len();
        if let Some(index) = offset {
            details.drill = Drill::new(count + index);
        } else if details.drill.tab() >= count {
            details.drill = Drill::new(count.saturating_sub(1));
        }
        let tabs = details.shown.surface().tabs.len();
        if details.drill.tab() >= tabs {
            details.drill = Drill::new(tabs.saturating_sub(1));
        }
    }
}

/// The panel describes the environment of the environment's row, or the pull
/// request's or issue's row, `selected` in the tree, or else what the window shows. Each
/// subject comes back to the tab it was last left on.
pub(crate) fn follow_selected(details: &mut Details, selected: Option<&Item>) {
    let selected = selected.map(Item::own).filter(|i| {
        matches!(i, Item::GitHubItem(..))
            || (details.sidebar_tab.is_some()
                && details.shown.session.is_none()
                && details.shown.worktree.is_some()
                && matches!(i, Item::Workspace(..) | Item::Worktree(..)))
            || (details.sidebar_tab.is_some() && matches!(i, Item::LocalIssue(..) | Item::Task(..)))
    });
    if details.shown.selected.as_ref() == selected {
        return;
    }
    retarget(details, |shown| shown.selected = selected.cloned());
}

/// `change` made to what is shown; should the panel come to describe
/// another subject, it leaves the tab it was on to come back to.
pub(crate) fn retarget(details: &mut Details, change: impl FnOnce(&mut Shown)) {
    let was = details.shown.tab_key();
    change(&mut details.shown);
    let now = details.shown.tab_key();
    if was != now {
        if let Some(id) = details.shown.tab_id(was, details.drill.tab()) {
            details.tabs.insert(was, id);
        }
        // Restore against the complete arrangement until the new target is settled.
        details.shown.absent.clear();
        details.tab_inputs = None;
        let at = details
            .tabs
            .get(&now)
            .and_then(|id| details.shown.index_of(id));
        details.drill = Drill::new(at.unwrap_or_default());
    }
}

/// The panel reads by what the focused window shows. What was opened in
/// one worktree means nothing in another, so a new worktree takes the panel
/// back to its tab's top.
pub(crate) fn follow(details: &mut Details, showing: &Showing) {
    let worktree = showing.place.as_ref().map(|p| p.worktree.clone());
    let environment = match (&showing.tab, &showing.place) {
        (Some(tab), _) => Some(tab.environment()),
        (None, place) => place.as_ref().map(|p| &p.environment),
    };
    let moved = worktree != details.shown.worktree
        || environment.is_some_and(|e| e != &details.shown.environment);
    // A file or an image opened from the panel leaves it on the session
    // it came from, so the next one can be picked.
    let session = match &showing.tab {
        Some(Tab::Session(_, id) | Tab::Drawn { session: id, .. }) => Some(id.clone()),
        Some(Tab::Viewer(_, _)) if !moved => details.shown.session.clone(),
        _ => None,
    };
    if moved || (session != details.shown.session && details.drill.shows_row()) {
        details.drill = Drill::new(details.drill.tab());
        details.refreshed = None;
    }
    if moved {
        details.shown.worktree = worktree;
        if let Some(environment) = environment {
            details.shown.environment = environment.clone();
        }
    }
    if session != details.shown.session {
        details.shown.session = session;
    }
    let described = details.shown.worktree.is_some() || details.shown.session.is_some();
    if described != details.shown.described {
        retarget(details, |shown| shown.described = described);
    }
}

/// The tab at `tab` chosen, counting from 0; one already shown stays where
/// it is, and one the layout does not have is not shown.
pub(crate) fn show_tab(details: &mut Details, tab: usize) -> Vec<Effect> {
    if tab < details.shown.surface().tabs.len() && details.drill.tab() != tab {
        details.drill = Drill::new(tab);
    }
    Vec::new()
}

/// The tab `delta` along from the one shown, from its top.
pub(crate) fn step_tab(details: &mut Details, delta: isize) -> Vec<Effect> {
    let tabs = details.shown.surface().tabs.len().max(1);
    let to = crate::cursor::wrap(details.drill.tab(), delta, tabs);
    details.drill = Drill::new(to);
    Vec::new()
}

/// The first tab holding `component` shown, unless the one shown holds it.
pub(crate) fn show_component(details: &mut Details, component: Component) -> Vec<Effect> {
    if let Some(at) = tab_of(details, component) {
        show_tab(details, at);
    }
    Vec::new()
}

/// The tab that shows `component`: the one shown when it does, or else the
/// first that does.
fn tab_of(details: &Details, component: Component) -> Option<usize> {
    let tabs = details.shown.surface().tabs;
    let holds = |t: &DetailsTab| t.components.iter().any(|p| p.component == component);
    let now = details.drill.tab();
    if tabs.get(now).is_some_and(holds) {
        return Some(now);
    }
    tabs.iter().position(holds)
}

mod actions;
pub use actions::*;

mod repository;
pub use repository::*;

mod listing;
pub use listing::*;

mod schedule_rows;
pub use schedule_rows::ScheduleRow;
pub(crate) use schedule_rows::*;

mod sight;
pub use sight::*;

#[cfg(test)]
pub(crate) mod tests;
