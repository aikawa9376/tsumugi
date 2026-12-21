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
    file_link, grouped, newest_first, node_by_key, related, running, shown_gauges, task_detail,
    timeline_entries, tree_at,
};
use crate::content::{Opening, Showing, Tab};
use crate::effect::Effect;
use crate::host::Work;
use crate::settings::DetailsSettings;
use crate::tree::nav::Item;
use tsumugi_model::timeline::Timeline;
use tsumugi_model::usage::ShownLimits;

#[cfg(test)]
mod readiness_tests;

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
    /// Whether the middle is at a worktree or shows a session, which the
    /// window is described by; with neither, the environment is.
    pub described: bool,
}

impl Shown {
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
        self.layout.surface(self.subject())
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
    tabs: HashMap<Subject, usize>,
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
        Component::BotSetup => Group::BotSetup,
        Component::BotFiles => Group::BotFiles,
        Component::BotConnectors => Group::BotConnectors,
        Component::BotSchedules => Group::BotSchedules,
        Component::Profiles => Group::Profiles,
        Component::Ports => Group::Ports,
        Component::About => Group::About,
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
        .and_then(|(p, _)| p.folded)
        .unwrap_or(false)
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
    let selected = selected.filter(|i| matches!(i, Item::GitHubItem(..)));
    if details.shown.selected.as_ref() == selected {
        return;
    }
    retarget(details, |shown| shown.selected = selected.cloned());
}

/// `change` made to what is shown; should the panel come to describe
/// another subject, it leaves the tab it was on to come back to.
pub(crate) fn retarget(details: &mut Details, change: impl FnOnce(&mut Shown)) {
    let was = details.shown.subject();
    change(&mut details.shown);
    let now = details.shown.subject();
    if was != now {
        details.tabs.insert(was, details.drill.tab());
        details.drill = Drill::new(details.tabs.get(&now).copied().unwrap_or(0));
    }
}

/// The panel reads by what the focused window shows. What was opened in
/// one worktree means nothing in another, so a new worktree takes the panel
/// back to its tab's top.
pub(crate) fn follow(details: &mut Details, showing: &Showing) {
    let worktree = showing.place.as_ref().map(|p| p.worktree.clone());
    // A file or an image opened from the panel leaves it on the session
    // it came from, so the next one can be picked.
    let session = match &showing.tab {
        Some(Tab::Session(_, id) | Tab::Drawn { session: id, .. }) => Some(id.clone()),
        Some(Tab::Viewer(_, _)) if worktree == details.shown.worktree => {
            details.shown.session.clone()
        }
        _ => None,
    };
    if worktree != details.shown.worktree {
        details.drill = Drill::new(details.drill.tab());
        details.shown.worktree = worktree;
    }
    let environment = match (&showing.tab, &showing.place) {
        (Some(tab), _) => Some(tab.environment()),
        (None, place) => place.as_ref().map(|p| &p.environment),
    };
    if let Some(environment) = environment
        && environment != &details.shown.environment
    {
        details.shown.environment = environment.clone();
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

/// Back out to the list the shown row was opened from.
pub(crate) fn back(details: &mut Details) -> Vec<Effect> {
    details.drill.back();
    Vec::new()
}

/// Entry `at` selected, as its menu is opened on it.
pub(crate) fn select(details: &mut Details, work: Option<Work<'_>>, at: usize) -> Vec<Effect> {
    if let Some(l) = list(details, work) {
        details.drill.select(&l, at);
    }
    Vec::new()
}

/// A row of a commit's files clicked: it opens as `Enter` on it would.
pub(crate) fn open_row(details: &mut Details, work: Option<Work<'_>>, at: usize) -> Vec<Effect> {
    if let Some(v) = repository(details, work) {
        details.drill.open_at(&v.listing, at);
    }
    Vec::new()
}

/// An entry clicked: it is selected and does what `Enter` on it would, save
/// that a heading folds or unfolds its group where it is.
pub(crate) fn click(details: &mut Details, work: Option<Work<'_>>, at: usize) -> Vec<Effect> {
    let Some(l) = entry_listing(details, work) else {
        return Vec::new();
    };
    details.drill.select(&l, at);
    let Listing::Entries(entries) = &l else {
        return Vec::new();
    };
    match entries.get(at) {
        Some(Entry::Heading { group, folded, .. }) => {
            fold(details, *group, !folded);
            Vec::new()
        }
        Some(Entry::Tree(card)) => {
            fold_tree(details, card, !card.folded);
            Vec::new()
        }
        // A click on a node's card folds or unfolds it; its title opens its
        // session ([`jump_to`]).
        Some(Entry::Below(Below::Node(card))) => {
            fold_below(details, work, card, !card.folded);
            Vec::new()
        }
        Some(Entry::Below(Below::Step(_))) => {
            details.drill.open(&l);
            Vec::new()
        }
        Some(Entry::Below(_)) => Vec::new(),
        Some(entry) => opened(details, &l, entry, Opening::Existing),
        None => Vec::new(),
    }
}

/// The title of a node of the rollup clicked: it is selected and its session
/// shown, as any session is.
pub(crate) fn jump_to(details: &mut Details, work: Option<Work<'_>>, at: usize) -> Vec<Effect> {
    let Some(l) = entry_listing(details, work) else {
        return Vec::new();
    };
    details.drill.select(&l, at);
    match &l {
        Listing::Entries(entries) => match entries.get(at) {
            Some(Entry::Below(Below::Node(card))) => jump(details, card),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// `key` pressed on the panel: the cursor moves through a list shown and
/// scrolls anything else.
pub(crate) fn press(details: &mut Details, work: Option<Work<'_>>, key: Key) -> Vec<Effect> {
    if matches!(
        key,
        Key::Stage
            | Key::StageAll
            | Key::Discard
            | Key::Commit
            | Key::Amend
            | Key::Pull
            | Key::Push
            | Key::ForcePush
            | Key::CreatePull
            | Key::DraftPull
            | Key::GenerateCommit
            | Key::FixCommit
            | Key::Abort
            | Key::Resume
            | Key::Base
            | Key::Resolve
            | Key::Neovim
            | Key::OpenDiff
    ) {
        return staged(details, work, key);
    }
    let shown = list(details, work);
    match (key, &shown) {
        // A row opened from the entries shows no list: the keys scroll,
        // and those that fold go back to the entries.
        (_, Some(Listing::Entries(_))) if details.drill.shows_row() => match key {
            Key::Fold => {
                details.drill.back();
                Vec::new()
            }
            _ => scrolled(key),
        },
        (_, Some(l @ Listing::Entries(entries))) => {
            let chosen = details.drill.selected(l).map(|at| &entries[at]);
            pressed_on_entries(details, work, l, chosen, key)
        }
        (Key::Fold, _) => {
            details.drill.back();
            Vec::new()
        }
        (Key::Open | Key::OpenIn(Opening::Existing), Some(l)) => {
            details.drill.open(l);
            Vec::new()
        }
        (_, Some(l)) => moved(details, l, key),
        (_, None) => scrolled(key),
    }
}

/// The cursor moved through `l` as `key` moves it; the other keys do
/// nothing.
fn moved(details: &mut Details, l: &Listing, key: Key) -> Vec<Effect> {
    match key {
        Key::Down => details.drill.step(l, 1),
        Key::Up => details.drill.step(l, -1),
        Key::First => details.drill.first(l),
        Key::Last => details.drill.last(l),
        Key::Open | Key::OpenIn(_) | Key::Fold | Key::Copy | Key::Reveal => {}
        Key::Stage
        | Key::StageAll
        | Key::Discard
        | Key::Commit
        | Key::Amend
        | Key::Pull
        | Key::Push
        | Key::ForcePush
        | Key::CreatePull
        | Key::DraftPull
        | Key::GenerateCommit
        | Key::FixCommit
        | Key::Abort
        | Key::Resume
        | Key::Base
        | Key::Resolve
        | Key::Neovim
        | Key::OpenDiff
        | Key::LogCopyHash
        | Key::LogOpenRemote
        | Key::LogExplain
        | Key::LogBranch
        | Key::LogWorktree
        | Key::LogCherryPick
        | Key::LogRevert => {}
    }
    Vec::new()
}

/// The change of the worktree the cursor is on: a row of the changes, or a
/// file of the working copy's change opened.
pub fn selected_change(
    details: &Details,
    work: Option<Work<'_>>,
) -> Option<tsumugi_model::repository::Change> {
    let shown = list(details, work)?;
    let at = details.drill.selected(&shown)?;
    match (&shown, details.drill.spot()) {
        (Listing::Entries(entries), None) => match entries.get(at)? {
            Entry::Changed(change) => Some(change.clone()),
            _ => None,
        },
        (Listing::Files(files), Some(Spot::Files(Rev::WorkingCopy))) => files.get(at).cloned(),
        _ => None,
    }
}

/// The diff of the change the cursor is on, as the user's Neovim opens it: a
/// change of the working copy, or a file the branch committed.
pub fn selected_spot(details: &Details, work: Option<Work<'_>>) -> Option<Spot> {
    let shown = list(details, work)?;
    let at = details.drill.selected(&shown)?;
    match (&shown, details.drill.spot()) {
        (Listing::Entries(entries), None) => match entries.get(at)? {
            Entry::Changed(change) => Some(Spot::Diff(Rev::WorkingCopy, change.clone())),
            Entry::Compared(c) => Some(Spot::Diff(Rev::Branch(c.since.clone()), c.change.clone())),
            _ => None,
        },
        (Listing::Files(files), Some(Spot::Files(rev))) => {
            Some(Spot::Diff(rev, files.get(at)?.clone()))
        }
        _ => None,
    }
}

/// Where the branch of the worktree shown stands, as last read.
pub fn branch(
    details: &Details,
    work: Option<Work<'_>>,
) -> Option<tsumugi_model::repository::Branch> {
    let worktree = details.shown.worktree.as_ref()?;
    let read = work?.details.repository(worktree, &Spot::Branch)?;
    match View::of(worktree.clone(), read.clone()).listing {
        Listing::Branch(branch) => Some(*branch),
        _ => None,
    }
}

/// Where the session shown runs, as last read, on the work machine called
/// `machine`, none for this computer, its directory drawn with `home`.
pub fn shown_place(
    details: &Details,
    work: Option<Work<'_>>,
    machine: Option<String>,
    home: Option<&Path>,
) -> super::Place {
    use super::{Checkout, Place};
    let tree = crate::tree::listed(work.map(|w| w.work()));
    let worktree = details.shown.worktree.as_ref();
    let workspace = worktree.and_then(|w| tree.workspace_of(w));
    let node = workspace.and_then(|ws| {
        ws.worktrees
            .iter()
            .find(|n| Some(&n.worktree.path) == worktree)
    });
    let checkout = match (workspace, node) {
        (Some(ws), _) if ws.scratch => Checkout::Scratch,
        (Some(ws), _) if !ws.git => Checkout::Plain,
        (Some(ws), Some(n)) if n.worktree.is_main() => Checkout::Main {
            repo: ws.name.clone(),
        },
        (Some(ws), Some(_)) => Checkout::Worktree {
            repo: ws.name.clone(),
        },
        _ => Checkout::Unknown,
    };
    let read = branch(details, work);
    let head = read.as_ref().map(|b| b.head.clone()).or_else(|| {
        node.and_then(|n| n.worktree.branch.clone())
            .map(tsumugi_model::repository::Head::Branch)
    });
    let standing = worktree.and_then(|w| work?.tree.standings.get(w).cloned());
    let shown = shown_session(details, work.map(|w| w.work()));
    let opener = shown.and_then(|s| s.parent).and_then(|parent| {
        tree.sessions()
            .find(|(_, s)| s.delegation == Some(parent))
            .map(|(_, s)| s.name.clone())
    });
    let bot = shown.zip(work).and_then(|(s, w)| {
        tsumugi_model::bot::running_as(&w.tree.projects, &w.tree.local_issues, s)
            .map(|bot| bot.name.clone())
    });
    Place {
        checkout,
        head,
        operation: read.as_ref().and_then(|b| b.operation),
        standing,
        base: read.and_then(|b| b.comparison.base),
        directory: shown.map(|s| super::directory_drawn(&s.cwd, home)),
        machine,
        opener,
        bot,
    }
}

/// The files of the working copy in conflict, as last read.
pub fn conflicts(details: &Details, work: Option<Work<'_>>) -> Vec<Change> {
    match working_copy(details, work).map(|v| v.listing) {
        Some(Listing::Files(files)) => files.into_iter().filter(Change::is_conflicted).collect(),
        _ => Vec::new(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckTone {
    Blocker,
    Warning,
    /// Still running or queued: not ready yet, with nothing for the user to do.
    Pending,
    Okay,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadinessAction {
    Changes,
    Gate(TerminalResourceId),
    GithubChecks(Vec<String>),
    LocalReview,
    GithubReview,
    Cleanup(PathBuf),
}

pub struct ReadinessRow {
    pub label: &'static str,
    pub text: String,
    pub tone: CheckTone,
    pub action: Option<ReadinessAction>,
}

#[derive(Default)]
pub struct Readiness {
    pub rows: Vec<ReadinessRow>,
}

#[derive(Default)]
struct ReadinessFacts<'a> {
    files: Option<&'a [Change]>,
    branch: Option<&'a Branch>,
    gate: Option<&'a GateStatus>,
    github_checks: Option<&'a Checks>,
    local_comments: Option<usize>,
    github_threads: Option<usize>,
    task: Option<&'a [UnmergedWorktree]>,
}

impl Readiness {
    pub fn summary(&self) -> Option<(CheckTone, String)> {
        self.summary_with_warnings(0)
    }

    pub fn summary_with_warnings(&self, additional: usize) -> Option<(CheckTone, String)> {
        let blockers = self
            .rows
            .iter()
            .filter(|row| row.tone == CheckTone::Blocker)
            .count();
        let warnings = additional
            + self
                .rows
                .iter()
                .filter(|row| row.tone == CheckTone::Warning)
                .count();
        let pending = self
            .rows
            .iter()
            .filter(|row| row.tone == CheckTone::Pending)
            .count();
        super::readiness::summarize(
            !self.rows.is_empty() || additional > 0,
            blockers,
            warnings,
            pending,
        )
    }

    /// The rows of the checks that were read, judged by the one function the
    /// phone's report is judged by.
    fn from_facts(facts: ReadinessFacts<'_>) -> Self {
        let report = super::readiness::readiness_report(facts.into());
        Self {
            rows: report
                .checks
                .into_iter()
                .filter_map(|check| {
                    Some(ReadinessRow {
                        label: check.label,
                        text: check.text,
                        tone: check.tone?,
                        action: check.action,
                    })
                })
                .collect(),
        }
    }
}

impl<'a> From<ReadinessFacts<'a>> for super::readiness::ReadinessInput<'a> {
    /// A fact the window has not read yet is unread, as it never was a row.
    fn from(facts: ReadinessFacts<'a>) -> Self {
        use super::readiness::Reading;
        Self {
            files: Reading::from_option(facts.files),
            branch: Reading::from_option(facts.branch),
            gate: Reading::from_option(facts.gate),
            github_checks: Reading::from_option(facts.github_checks),
            local_comments: Reading::from_option(facts.local_comments),
            github_threads: Reading::from_option(facts.github_threads),
            task: Reading::from_option(facts.task),
            overlaps: &[],
        }
    }
}

/// Join the facts read for the visible worktree with the gate and review report.
pub fn readiness(
    details: &Details,
    work: Option<Work<'_>>,
    read: &ReadinessRead,
    github_threads: Option<usize>,
) -> Readiness {
    use tsumugi_model::repository::Listing as Git;
    let (Some(work), Some(path)) = (work, details.shown.worktree.as_ref()) else {
        return Readiness::default();
    };
    let snapshot = work.work();
    let git = |spot| work.details.repository(path, &spot)?.listing.as_ref().ok();
    let working = work
        .details
        .repository(path, &Spot::Files(Rev::WorkingCopy));
    let files = match working.and_then(|working| working.listing.as_ref().ok()) {
        Some(Git::Files(files)) => Some(files.as_slice()),
        _ => None,
    };
    let branch = match git(Spot::Branch) {
        Some(Git::Branch(branch)) => Some(branch.as_ref()),
        _ => None,
    };
    let github_checks = branch_pull(details, Some(snapshot)).and_then(|(root, number)| {
        let github = crate::tree::github(Some(snapshot), &root)?;
        let item = github.item(tsumugi_model::github::Listing::Pulls, number)?;
        Some(&item.pull.as_ref()?.checks)
    });
    let head = working.and_then(|working| working.revision.as_ref());
    let gate = read
        .gate
        .as_ref()
        .filter(|gate| head.is_none_or(|head| head.id == gate.commit))
        .map(|gate| &gate.status);
    Readiness::from_facts(ReadinessFacts {
        files,
        branch,
        gate,
        github_checks,
        local_comments: read.local_review.as_ref().map(|review| review.open),
        github_threads,
        task: read.unmerged_worktrees.as_deref(),
    })
}

/// Whether the folder shown belongs to a project task.
pub fn is_task_folder(work: Option<&WorkSnapshot>, folder: &Path) -> bool {
    work.is_some_and(|work| {
        work.tree
            .local_issues
            .iter()
            .any(|issue| issue.project.is_some() && issue.dir == folder)
    })
}

/// What a key of the index or of the remote asks: the change selected
/// staged or unstaged, everything staged, a pull or a push. What loses work,
/// a discard, an amend and a force push, and what writes a message in the
/// prompt are the update's, which asks first.
fn staged(details: &Details, work: Option<Work<'_>>, key: Key) -> Vec<Effect> {
    use tsumugi_protocol::GitOp;
    let Some(worktree) = details.shown.worktree.clone() else {
        return Vec::new();
    };
    let op = match key {
        Key::StageAll => GitOp::StageAll,
        Key::Pull => GitOp::Pull,
        Key::Resume => GitOp::Resume,
        Key::Push => GitOp::Push { lease: false },
        Key::Stage => match selected_change(details, work) {
            Some(change) if change.is_unstaged() => GitOp::Stage {
                changes: vec![change],
            },
            Some(change) => GitOp::Unstage {
                changes: vec![change],
            },
            None => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    vec![Effect::Git {
        environment: details.shown.environment.clone(),
        worktree,
        op,
        prompt: false,
    }]
}

fn scrolled(key: Key) -> Vec<Effect> {
    let scroll = match key {
        Key::Down => Scroll::Down,
        Key::Up => Scroll::Up,
        Key::First => Scroll::Top,
        Key::Last => Scroll::Bottom,
        _ => return Vec::new(),
    };
    vec![Effect::ScrollDetails(scroll)]
}

fn pressed_on_entries(
    details: &mut Details,
    work: Option<Work<'_>>,
    l: &Listing,
    chosen: Option<&Entry>,
    key: Key,
) -> Vec<Effect> {
    // A heading folds and unfolds as a workspace's row does; a row folds the
    // group it is listed under.
    if let Some(effects) = pressed_on_timeline(details, work, l, chosen, key) {
        return effects;
    }
    let folds = match (chosen, key) {
        (
            Some(Entry::Heading { group, folded, .. }),
            Key::Open | Key::OpenIn(Opening::Existing),
        ) => Some((*group, !folded)),
        (Some(_), Key::Fold) => details
            .drill
            .selected(l)
            .and_then(|at| l.group_at(at))
            .map(|group| (group, true)),
        _ => None,
    };
    let how = match key {
        Key::Open => Some(Use::Open(Opening::Existing)),
        Key::OpenIn(how) => Some(Use::Open(how)),
        Key::Copy => Some(Use::Copy),
        Key::Reveal => Some(Use::Reveal),
        _ => None,
    };
    match (folds, how, chosen) {
        (Some((group, shut)), ..) => {
            fold(details, group, shut);
            if let Some(now) = entry_listing(details, work)
                && let Some(at) = now.heading(group)
            {
                details.drill.select(&now, at);
            }
            Vec::new()
        }
        (None, Some(Use::Open(how)), Some(entry)) => opened(details, l, entry, how),
        (None, Some(how), Some(entry)) => used(details, entry, how),
        (None, Some(_), None) => Vec::new(),
        _ => moved(details, l, key),
    }
}

/// The entry the cursor is on, when a list of entries is shown.
pub fn chosen(details: &Details, work: Option<Work<'_>>) -> Option<Entry> {
    let listing = entry_listing(details, work)?;
    let at = details.drill.selected(&listing)?;
    match listing {
        Listing::Entries(entries) => entries.into_iter().nth(at),
        _ => None,
    }
}

/// `entry` of `l` opened: the row for a group's rest shows the group whole,
/// a subagent, message, process, task, file changed or change of the log
/// opens to a level of its own, and any other row is used.
fn opened(details: &mut Details, l: &Listing, entry: &Entry, how: Opening) -> Vec<Effect> {
    let in_place = how == Opening::Existing;
    match entry {
        Entry::Image(_) | Entry::Pinned(_) => used(details, entry, Use::Open(how)),
        _ if !in_place => Vec::new(),
        Entry::TurnSnapshots => vec![Effect::FocusTurnSnapshots],
        Entry::More { group, .. } => {
            details.opened.insert(*group);
            Vec::new()
        }
        Entry::Agent(_)
        | Entry::Message(_)
        | Entry::Process(_)
        | Entry::Below(Below::Step(_))
        | Entry::Task(_)
        | Entry::Changed(_)
        | Entry::Compared(_)
        | Entry::Commit(_)
        | Entry::Prompt(_) => {
            details.drill.open(l);
            Vec::new()
        }
        Entry::Completed { open, .. } => {
            if let Some(session) = details.shown.session.clone() {
                let key = (session, super::COMPLETED.to_owned());
                if *open {
                    details.trees.remove(&key);
                } else {
                    details.trees.insert(key);
                }
            }
            Vec::new()
        }
        Entry::Tree(card) => {
            fold_tree(details, card, !card.folded);
            Vec::new()
        }
        entry => used(details, entry, Use::Open(how)),
    }
}

/// Keys on the timeline's rows: a tree's card folds and unfolds as a
/// heading does, and the keys that fold fold the tree a task is in; a node of
/// the rollup opens its session, or folds and unfolds when it has none, and
/// the keys that fold fold it, or unfold it when it is folded; none for the
/// keys that do as they do on any row.
fn pressed_on_timeline(
    details: &mut Details,
    work: Option<Work<'_>>,
    l: &Listing,
    chosen: Option<&Entry>,
    key: Key,
) -> Option<Vec<Effect>> {
    let Listing::Entries(entries) = l else {
        return None;
    };
    let at = details.drill.selected(l)?;
    if let Entry::Below(below) = chosen? {
        return pressed_below(details, work, entries, below, key);
    }
    let (card, shut) = match (chosen?, key) {
        (Entry::Tree(card), Key::Open | Key::OpenIn(Opening::Existing)) => {
            (card.clone(), !card.folded)
        }
        (Entry::Tree(_) | Entry::Task(_), Key::Fold) => (tree_at(entries, at)?.clone(), true),
        _ => return None,
    };
    fold_tree(details, &card, shut);
    details.drill.aim(&card.key);
    if let Some(now) = entry_listing(details, work) {
        details.drill.refreshed(&now);
    }
    Some(Vec::new())
}

/// Keys on a row of the rollup, none for those that do as they do on any row.
fn pressed_below(
    details: &mut Details,
    work: Option<Work<'_>>,
    entries: &[Entry],
    below: &Below,
    key: Key,
) -> Option<Vec<Effect>> {
    match (below, key) {
        (Below::Node(card), Key::Open | Key::OpenIn(Opening::Existing)) => {
            if card.session.is_some() {
                return Some(jump(details, card));
            }
            fold_below(details, work, card, !card.folded);
            Some(Vec::new())
        }
        (Below::Node(card), Key::Fold) => {
            fold_below(details, work, card, !card.folded);
            Some(Vec::new())
        }
        (
            Below::Step(StepLine { owner, .. })
            | Below::Cut(CutLine {
                owner: Some(owner), ..
            }),
            Key::Fold,
        ) => {
            let card = node_by_key(entries, owner)?.clone();
            fold_below(details, work, &card, true);
            Some(Vec::new())
        }
        (Below::Node(_), Key::OpenIn(_)) => Some(Vec::new()),
        _ => None,
    }
}

/// The session of `card` shown, as any session is opened.
fn jump(details: &Details, card: &NodeCard) -> Vec<Effect> {
    match &card.session {
        Some(id) => vec![Effect::ShowSession(
            details.shown.environment.clone(),
            id.clone(),
        )],
        None => Vec::new(),
    }
}

/// The node `card` folded, when `shut`, or unfolded, the cursor staying on it.
fn fold_below(details: &mut Details, work: Option<Work<'_>>, card: &NodeCard, shut: bool) {
    if !card.expandable {
        return;
    }
    let Some(session) = details.shown.session.clone() else {
        return;
    };
    let key = (session, card.key.clone());
    // A node starts folded unless it is active, and the set keeps what the
    // user turned against that.
    if shut != card.open {
        details.nodes.remove(&key);
    } else {
        details.nodes.insert(key);
    }
    details.drill.aim(&card.key);
    if let Some(now) = entry_listing(details, work) {
        details.drill.refreshed(&now);
    }
}

/// The nodes of the rollup of the session shown the user folded or unfolded.
fn toggled_nodes(details: &Details) -> HashSet<String> {
    let session = details.shown.session.as_deref();
    details
        .nodes
        .iter()
        .filter(|(s, _)| Some(s.as_str()) == session)
        .map(|(_, node)| node.clone())
        .collect()
}

/// The tree of `card` folded, when `shut`, or unfolded.
fn fold_tree(details: &mut Details, card: &TreeCard, shut: bool) {
    let Some(session) = details.shown.session.clone() else {
        return;
    };
    let key = (session, card.id.clone());
    if shut != card.open {
        details.trees.remove(&key);
    } else {
        details.trees.insert(key);
    }
}

/// What the agent of a session recorded, replayed from what was `read`.
fn timeline_of(read: Option<&SessionRead>) -> Timeline {
    Timeline::replay(read.and_then(|r| r.timeline.as_deref()).unwrap_or_default())
}

/// The trees of the session shown the user folded or unfolded.
fn toggled_trees(details: &Details) -> HashSet<String> {
    let session = details.shown.session.as_deref();
    details
        .trees
        .iter()
        .filter(|(s, _)| Some(s.as_str()) == session)
        .map(|(_, tree)| tree.clone())
        .collect()
}

/// `group` folded, when `shut`, or unfolded. A folded group forgets it was
/// shown whole, so it shows its first few when it opens again.
fn fold(details: &mut Details, group: Group, shut: bool) {
    if shut == placed_folded(details, group) {
        details.toggled.remove(&group);
    } else {
        details.toggled.insert(group);
    }
    if shut {
        details.opened.remove(&group);
    }
}

/// What using `entry` the way `how` says asks done.
fn used(details: &Details, entry: &Entry, how: Use) -> Vec<Effect> {
    match entry {
        Entry::Link(link) => use_link(link, how, &details.shown.environment),
        Entry::Pinned(resource) => match how {
            Use::Open(opening) => opened_resource(details, resource, opening),
            Use::Copy | Use::Reveal => {
                use_link(&resource_link(resource), how, &details.shown.environment)
            }
        },
        Entry::Image(shot) => use_shot(
            shot,
            how,
            &details.shown.environment,
            details.shown.session.as_deref(),
        ),
        Entry::Overview(row) => match how {
            Use::Open(how) => row
                .target
                .as_ref()
                .map(|tab| match tab {
                    Tab::Viewer(environment, path) => Effect::OpenFile {
                        environment: environment.clone(),
                        path: path.clone(),
                        how,
                    },
                    Tab::Session(environment, id) => {
                        Effect::ShowSession(environment.clone(), id.clone())
                    }
                    _ => Effect::Show {
                        thing: tab.clone(),
                        how,
                    },
                })
                .into_iter()
                .collect(),
            _ => copied(how, &row.label, format!("Copied {}", row.label)),
        },
        Entry::Session(r) => use_related(r, how, &details.shown.environment),
        Entry::Past(p) => use_past(p, how, &details.shown.environment),
        Entry::Process(p) => copied(how, &p.command, "Copied the process command".into()),
        Entry::Port(p) | Entry::Listener(p, _) => match how {
            Use::Open(_) => vec![Effect::OpenPort {
                environment: details.shown.environment.clone(),
                port: p.port,
                url: p.url(),
            }],
            Use::Reveal => Vec::new(),
            Use::Copy => copied(how, &p.address(), format!("Copied {}", p.address())),
        },
        Entry::Message(n) => copied(how, &n.body, "Copied the message".into()),
        Entry::Fact(f) => copied(how, &f.value, format!("Copied {}", f.value)),
        Entry::Agent(a) => copied(
            how,
            &a.prompt,
            format!("Copied the prompt of {}", a.description),
        ),
        Entry::Tree(card) => copied(how, &card.title, format!("Copied {}", card.title)),
        Entry::Task(line) => copied(how, &line.title, format!("Copied {}", line.title)),
        Entry::Below(Below::Node(card)) => {
            copied(how, &card.title, format!("Copied {}", card.title))
        }
        Entry::Below(Below::Step(step)) => {
            copied(how, &step.line.title, format!("Copied {}", step.line.title))
        }
        Entry::Below(_) => Vec::new(),
        Entry::Changed(c) => copied(how, &c.path, format!("Copied {}", c.path)),
        Entry::Compared(c) => copied(how, &c.change.path, format!("Copied {}", c.change.path)),
        Entry::Branch(card) => copied(how, &card.head, format!("Copied {}", card.head)),
        Entry::Operation(_) => Vec::new(),
        Entry::Commit(c) => copied(how, &c.short, format!("Copied {}", c.short)),
        Entry::Prompt(p) => copied(how, &p.prompt.text, "Copied the prompt".into()),
        Entry::Completed { .. }
        | Entry::Heading { .. }
        | Entry::More { .. }
        | Entry::TurnSnapshots => Vec::new(),
    }
}

fn copied(how: Use, text: &str, done: String) -> Vec<Effect> {
    match how {
        Use::Copy => vec![Effect::Copy {
            text: text.to_owned(),
            done,
        }],
        Use::Open(_) | Use::Reveal => Vec::new(),
    }
}

/// `resource` opened in the content as `how` says: an address as a page of
/// the browser under the worktree shown, a path as the file tree opens it;
/// an address the browser does not take is left to the system.
fn opened_resource(
    details: &Details,
    resource: &tsumugi_model::Resource,
    how: Opening,
) -> Vec<Effect> {
    let environment = details.shown.environment.clone();
    let web = resource.target.starts_with("http://") || resource.target.starts_with("https://");
    match (resource.reach(), &details.shown.worktree) {
        (tsumugi_model::Reach::Address, Some(worktree)) if web => vec![Effect::OpenAddress {
            environment,
            worktree: worktree.clone(),
            url: resource.target.clone(),
            how,
        }],
        (tsumugi_model::Reach::Address, _) => vec![Effect::Open {
            environment,
            target: resource.target.clone(),
        }],
        (tsumugi_model::Reach::Path, _) => vec![Effect::OpenFile {
            environment,
            path: PathBuf::from(&resource.target),
            how,
        }],
    }
}

/// `resource` as the link it opens and copies as: a path as a file, which
/// reveals, and any other address as a web address.
fn resource_link(resource: &tsumugi_model::Resource) -> Link {
    Link {
        kind: match resource.reach() {
            tsumugi_model::Reach::Path => LinkKind::File(tsumugi_model::links::Touch::Mentioned),
            tsumugi_model::Reach::Address => LinkKind::Url,
        },
        target: resource.target.clone(),
        title: Some(resource.title()),
        line: None,
    }
}

/// Open `link`, read in `environment`, in the app macOS opens it with, copy
/// it, or show its file in the Finder.
fn use_link(link: &Link, how: Use, environment: &EnvironmentId) -> Vec<Effect> {
    match how {
        Use::Open(_) => vec![Effect::Open {
            environment: environment.clone(),
            target: link.target.clone(),
        }],
        Use::Reveal if matches!(link.kind, LinkKind::File(_)) => vec![Effect::Reveal {
            environment: environment.clone(),
            path: link.target.clone(),
        }],
        Use::Reveal => Vec::new(),
        Use::Copy => vec![Effect::Copy {
            text: link.target.clone(),
            done: format!("Copied {}", link.target),
        }],
    }
}

/// Show `related`, a session of `environment`, or copy its name, which
/// Claude Code's messaging addresses it by.
fn use_related(related: &Related, how: Use, environment: &EnvironmentId) -> Vec<Effect> {
    match (how, &related.id) {
        (Use::Open(_), Some(id)) => vec![Effect::ShowSession(environment.clone(), id.clone())],
        (Use::Open(_), None) => vec![Effect::Notice(format!("{} is not running", related.name))],
        (Use::Copy, _) => vec![Effect::Copy {
            text: related.name.clone(),
            done: format!("Copied {}", related.name),
        }],
        (Use::Reveal, _) => Vec::new(),
    }
}

/// A conversation kept resumed in a new session, or, when a session holds
/// it, that session shown; or the line that resumes it copied.
fn use_past(row: &PastRow, how: Use, environment: &EnvironmentId) -> Vec<Effect> {
    match (how, &row.session) {
        (Use::Open(_), Some(id)) => vec![Effect::ShowSession(environment.clone(), id.clone())],
        (Use::Open(_), None) => vec![Effect::Resume {
            environment: environment.clone(),
            past: row.past.clone(),
        }],
        (Use::Copy, _) if row.past.command.is_empty() => {
            vec![Effect::Notice(
                "This conversation has no resume command".into(),
            )]
        }
        (Use::Copy, _) => copied(how, &row.past.command, "Copied the resume command".into()),
        (Use::Reveal, _) => Vec::new(),
    }
}

/// Show `shot` in the content where `how` says, a file in its viewer, or copy
/// or reveal its file as one of the files of Resources is. A drawn image is
/// the console's of `session`, both of `environment`.
fn use_shot(
    shot: &Shot,
    how: Use,
    environment: &EnvironmentId,
    session: Option<&str>,
) -> Vec<Effect> {
    match (&shot.source, how) {
        (_, Use::Open(how)) => shot_tab(shot, environment, session)
            .map(|thing| match how {
                Opening::Existing => Effect::Lightbox(thing),
                how => Effect::Show { thing, how },
            })
            .into_iter()
            .collect(),
        (Source::Console { .. }, Use::Copy) => {
            vec![Effect::Notice("A drawn image has no file to copy".into())]
        }
        (Source::Console { .. }, Use::Reveal) => Vec::new(),
        (Source::File { path, touch }, how) => use_link(&file_link(path, *touch), how, environment),
    }
}

/// What shows `shot` in the content: a file in its viewer, or the drawn image
/// of `session`'s console, both of `environment`.
fn shot_tab(shot: &Shot, environment: &EnvironmentId, session: Option<&str>) -> Option<Tab> {
    match &shot.source {
        Source::Console { id, width, height } => session.map(|session| Tab::Drawn {
            environment: environment.clone(),
            session: session.to_owned(),
            id: *id,
            width: *width,
            height: *height,
        }),
        Source::File { path, .. } => Some(Tab::Viewer(environment.clone(), path.into())),
    }
}

/// The images of the session shown, in their order, as the lightbox steps
/// through them. A file of an environment not `local` is left out, as no
/// viewer reads it.
pub fn images(details: &Details, work: Option<Work<'_>>, local: bool) -> Vec<Tab> {
    let read = session_read(details, work);
    let empty = Links::default();
    let links = read.and_then(|r| r.links.as_ref()).unwrap_or(&empty);
    let mut shots = shots(&details.shown.drawn, links, read);
    shots.truncate(details.shown.settings.links_kept);
    let session = details.shown.session.as_deref();
    shots
        .iter()
        .filter(|s| local || matches!(s.source, Source::Console { .. }))
        .filter_map(|s| shot_tab(s, &details.shown.environment, session))
        .collect()
}

/// What was read of the shown session.
fn session_read<'a>(details: &Details, work: Option<Work<'a>>) -> Option<&'a SessionRead> {
    let id = details.shown.session.as_ref()?;
    work?.details.sessions.get(id)
}

/// The session shown, as the tree lists it.
pub fn shown_session<'a>(details: &Details, work: Option<&'a WorkSnapshot>) -> Option<&'a Session> {
    let id = details.shown.session.as_ref()?;
    crate::tree::nav::find(work?.tree.tree(), id).map(|(_, s)| s)
}

/// The rows `placed` lists of the session shown, as it is placed: none for a
/// component that lists none, or while no session is shown. One `alone` in
/// its tab never folds.
/// Every row `placed` lists of `group`, unfolded and shown whole.
fn all_rows(
    details: &Details,
    work: Option<Work<'_>>,
    placed: &Placed,
    group: Group,
) -> Vec<Entry> {
    let mut whole = details.clone();
    // Unfolded, whichever way the placement starts.
    if placed_folded(details, group) {
        whole.toggled.insert(group);
    } else {
        whole.toggled.remove(&group);
    }
    whole.opened.insert(group);
    let placed = Placed {
        folded: Some(false),
        ..placed.clone()
    };
    rows_of(&whole, work, &placed, false)
}

fn rows_of(details: &Details, work: Option<Work<'_>>, placed: &Placed, alone: bool) -> Vec<Entry> {
    let c = placed.component;
    let folded: HashSet<Group> = group_of(c)
        .filter(|g| !alone && is_folded(details, *g))
        .into_iter()
        .collect();
    let opened = &details.opened;
    let d = &details.shown.settings;
    let first = |default: usize| placed.shown.unwrap_or(default).max(1);
    let repository = |spot: Spot| -> Option<View> {
        let worktree = details.shown.worktree.as_ref()?;
        let read = work?.details.repository(worktree, &spot)?;
        Some(View::of(worktree.clone(), read.clone()))
    };
    match c {
        Component::TurnSnapshots => {
            return session_read(details, work)
                .and_then(|read| read.turn_snapshots.as_ref())
                .filter(|read| details.shown.worktree.as_ref() == Some(&read.worktree))
                .filter(|read| !read.snapshots.is_empty())
                .map(|_| Entry::TurnSnapshots)
                .into_iter()
                .collect();
        }
        Component::Changes => {
            let files = match repository(Spot::Files(Rev::WorkingCopy)).map(|v| v.listing) {
                Some(Listing::Files(files)) => files,
                _ => Vec::new(),
            };
            let conflicts = files.iter().filter(|f| f.is_conflicted()).count();
            let rows = files.into_iter().map(Entry::Changed).collect();
            let branch = repository(Spot::Branch).and_then(|v| match v.listing {
                Listing::Branch(branch) => Some(*branch),
                _ => None,
            });
            let mut out = Vec::new();
            if let Some(branch) = &branch {
                out.push(Entry::Branch(BranchCard::of(branch)));
                if let Some(operation) = branch.operation {
                    out.push(Entry::Operation(OperationCard {
                        operation,
                        conflicts,
                    }));
                }
            }
            out.extend(grouped(
                Group::Changed,
                rows,
                &folded,
                opened,
                first(usize::MAX),
            ));
            if let Some(comparison) = branch.as_ref().map(|b| &b.comparison)
                && let Some(since) = &comparison.merge_base
            {
                let committed: Vec<Entry> = comparison
                    .files
                    .iter()
                    .map(|f| Entry::Compared(Compared::new(since.clone(), f.clone())))
                    .collect();
                let shut: HashSet<Group> = (!alone && is_folded(details, Group::Branch))
                    .then_some(Group::Branch)
                    .into_iter()
                    .collect();
                out.extend(grouped(
                    Group::Branch,
                    committed,
                    &shut,
                    opened,
                    first(usize::MAX),
                ));
            }
            return out;
        }
        Component::Log => {
            let rows = match repository(Spot::Log).map(|v| v.listing) {
                Some(Listing::Log(commits)) => commits.into_iter().map(Entry::Commit).collect(),
                _ => Vec::new(),
            };
            return grouped(Group::Log, rows, &folded, opened, first(usize::MAX));
        }
        Component::History => {
            let rows = history(details, work)
                .into_iter()
                .map(Entry::Past)
                .collect();
            return grouped(Group::History, rows, &folded, opened, first(d.links_shown));
        }
        Component::BotSetup
        | Component::BotFiles
        | Component::BotConnectors
        | Component::BotSchedules => {
            let Some(w) = work else { return vec![] };
            let Some(bot) = details.shown.bot(w.work()) else {
                return vec![];
            };
            let group = group_of(c).unwrap();
            let rows =
                super::overview::bot_rows(bot, &w.work().tree, group, &details.shown.environment);
            return grouped(group, rows, &folded, opened, first(d.links_shown));
        }
        Component::ProjectSessions
        | Component::ProjectTasks
        | Component::ProjectRepositories
        | Component::ProjectBots => {
            let Some(w) = work else { return vec![] };
            let Some(project) = details.shown.project(w.work()) else {
                return vec![];
            };
            let group = group_of(c).unwrap();
            let rows = super::overview::project_rows(
                project,
                &w.work().tree,
                group,
                &details.shown.environment,
            );
            return grouped(group, rows, &folded, opened, first(d.links_shown));
        }
        Component::Profiles => {
            return vec![Entry::Heading {
                group: Group::Profiles,
                folded: is_folded(details, Group::Profiles),
                count: work.map_or(0, |w| w.work().agents.agents.len()),
            }];
        }
        Component::Ports if status(details) || details.shown.project.is_some() => {
            let mut rows = Vec::new();
            if let Some(w) = work {
                for session in w.work().tree.sessions() {
                    if !status(details)
                        && !details
                            .shown
                            .project(w.work())
                            .is_some_and(|p| super::overview::belongs(p, &w.work().tree, session))
                    {
                        continue;
                    }
                    if let Some(ports) = w
                        .details
                        .sessions
                        .get(&session.id)
                        .and_then(|r| r.ports.as_ref())
                    {
                        rows.extend(
                            ports.iter().map(|port| {
                                Entry::Listener(port.clone(), Box::new(session.clone()))
                            }),
                        );
                    }
                }
            }
            return grouped(Group::Ports, rows, &folded, opened, first(d.links_shown));
        }
        Component::Pinned => {
            let project = details
                .shown
                .resource_dir()
                .as_deref()
                .zip(work.map(|w| w.work()))
                .map(|(path, work)| crate::resources::owner(work, path));
            let rows = project
                .zip(work.map(|w| w.work()))
                .map(|(project, work)| {
                    work.tree
                        .resources
                        .iter()
                        .filter(|r| r.project == project)
                        .cloned()
                        .map(Entry::Pinned)
                        .collect()
                })
                .unwrap_or_default();
            return grouped(Group::Pinned, rows, &folded, opened, first(d.links_shown));
        }
        _ => {}
    }
    let Some(shown) = shown_session(details, work.map(|w| w.work())) else {
        return Vec::new();
    };
    let read = session_read(details, work);
    let empty = Links::default();
    let links = read.and_then(|r| r.links.as_ref()).unwrap_or(&empty);
    let ties = || {
        let sessions: Vec<&Session> = work
            .map(|w| w.work().tree.tree().sessions().map(|(_, s)| s).collect())
            .unwrap_or_default();
        related(shown, &sessions, &links.peers)
    };
    let links_of = |group: Group| -> Vec<Entry> {
        let rows: Vec<Link> = links.rows().cloned().collect();
        super::capped(&rows, d.links_kept)
            .into_iter()
            .filter(|l| Group::of(&l.kind) == group)
            .map(Entry::Link)
            .collect()
    };
    match c {
        Component::Timeline => {
            let shown = if opened.contains(&Group::Timeline) {
                usize::MAX
            } else {
                first(usize::MAX)
            };
            let mut entries = read
                .and_then(|r| r.rollup.as_ref())
                .map(|rollup| below_entries(rollup, &toggled_nodes(details)))
                .unwrap_or_default();
            entries.extend(timeline_entries(
                &timeline_of(read),
                &toggled_trees(details),
                shown,
                opened.contains(&Group::Timeline),
            ));
            entries
        }
        Component::Running => {
            let processes = read
                .and_then(|r| r.processes.as_deref())
                .unwrap_or_default();
            running(
                &ties(),
                &links.agents,
                processes,
                &folded,
                opened,
                first(d.links_shown),
            )
        }
        Component::Processes => {
            let rows = read
                .and_then(|r| r.processes.as_deref())
                .unwrap_or_default()
                .iter()
                .cloned()
                .map(Entry::Process)
                .collect();
            grouped(
                Group::Processes,
                rows,
                &folded,
                opened,
                first(d.links_shown),
            )
        }
        Component::Ports => {
            let rows = read
                .and_then(|r| r.ports.as_deref())
                .unwrap_or_default()
                .iter()
                .cloned()
                .map(Entry::Port)
                .collect();
            grouped(Group::Ports, rows, &folded, opened, first(d.links_shown))
        }
        Component::About => about(&details.shown.about, &folded),
        Component::Sessions => {
            let rows = ties().into_iter().map(Entry::Session).collect();
            grouped(Group::Sessions, rows, &folded, opened, first(usize::MAX))
        }
        Component::Messages => {
            let notes = read.and_then(|r| r.notes.as_deref()).unwrap_or_default();
            let rows = notes.iter().cloned().map(Entry::Message).collect();
            grouped(Group::Messages, rows, &folded, opened, first(d.links_shown))
        }
        Component::Subagents => {
            let rows = links.agents.iter().cloned().map(Entry::Agent).collect();
            grouped(Group::Agents, rows, &folded, opened, first(usize::MAX))
        }
        Component::Artifacts | Component::Links | Component::Files => {
            let group = group_of(c).unwrap_or(Group::Files);
            grouped(
                group,
                links_of(group),
                &folded,
                opened,
                first(d.links_shown),
            )
        }
        Component::Prompts => {
            let rows = links
                .prompts
                .iter()
                .cloned()
                .map(|p| Entry::Prompt(super::PromptRow::new(p)))
                .collect();
            grouped(Group::Prompts, rows, &folded, opened, first(d.links_shown))
        }
        Component::Images => {
            let mut shots = shots(&details.shown.drawn, links, read);
            shots.truncate(d.links_kept);
            let rows = shots.into_iter().map(Entry::Image).collect();
            grouped(Group::Images, rows, &folded, opened, first(d.links_shown))
        }
        _ => Vec::new(),
    }
}

/// The components in sight, each with the rows it lists: the shown tab's,
/// then the foot's. A component alone in its tab lists its rows without a
/// heading over them.
pub fn parts(details: &Details, work: Option<Work<'_>>) -> Vec<Part> {
    let mut at = 0;
    let sight = in_sight(details);
    let in_tab = sight.iter().filter(|(_, foot)| !foot).count();
    sight
        .into_iter()
        .enumerate()
        .map(|(place, (placed, foot))| {
            let alone = !foot && in_tab == 1 && placed.component != Component::Profiles;
            let mut rows = rows_of(details, work, &placed, alone);
            if alone {
                // The tab's own title names what it lists, but not what the
                // branch committed, which is a list of its own.
                rows.retain(
                    |e| !matches!(e, Entry::Heading { group, .. } if *group != Group::Branch),
                );
            }
            let said = group_of(placed.component)
                .map(|group| crate::details::said(group, &all_rows(details, work, &placed, group)));
            let part = Part {
                placed,
                place,
                at,
                rows,
                foot,
                said,
            };
            at += part.rows.len();
            part
        })
        .collect()
}

/// `parts` as they are drawn: in lines, each of a part and those beside it;
/// and the lines in runs, those of the machine's meters next to each other
/// drawn together as one, as are those of the agent's gauges, the rest each
/// on its own.
pub fn runs(parts: Vec<Part>) -> Vec<Vec<Vec<Part>>> {
    let mut lines: Vec<Vec<Part>> = Vec::new();
    for part in parts {
        let joins = part.placed.beside
            && lines
                .last()
                .and_then(|l| l.last())
                .is_some_and(|last| last.foot == part.foot);
        match lines.last_mut() {
            Some(line) if joins => line.push(part),
            _ => lines.push(vec![part]),
        }
    }
    // Whether a line is all meters or all gauges, and where it is.
    let family = |line: &[Part]| {
        let all = |f: fn(Component) -> bool| line.iter().all(|p| f(p.placed.component));
        let kind = if all(|c| c.meter().is_some()) {
            Some(true)
        } else if all(|c| c.gauge().is_some()) {
            Some(false)
        } else {
            None
        };
        kind.map(|k| (k, line.first().is_some_and(|p| p.foot)))
    };
    let mut out: Vec<Vec<Vec<Part>>> = Vec::new();
    for line in lines {
        let joins = family(&line).is_some_and(|f| {
            out.last()
                .and_then(|run| run.last())
                .is_some_and(|last| family(last) == Some(f))
        });
        match out.last_mut() {
            Some(run) if joins => run.push(line),
            _ => out.push(vec![line]),
        }
    }
    out
}

/// The rows the components in sight list, in their order; none while a
/// change of the log or a file it changed is opened, or no component lists
/// any.
pub fn entry_listing(details: &Details, work: Option<Work<'_>>) -> Option<Listing> {
    if details.drill.spot().is_some() {
        return None;
    }
    let entries: Vec<Entry> = parts(details, work)
        .into_iter()
        .flat_map(|p| p.rows)
        .collect();
    (!entries.is_empty()).then_some(Listing::Entries(entries))
}

/// The change the worktree shown is on: what was read of the working copy's
/// files, while it was.
pub fn working_copy(details: &Details, work: Option<Work<'_>>) -> Option<View> {
    let worktree = details.shown.worktree.as_ref()?;
    let spot = Spot::Files(Rev::WorkingCopy);
    let read = work?.details.repository(worktree, &spot)?;
    Some(View::of(worktree.clone(), read.clone()))
}

/// What was read of the log of the worktree shown, while it was.
pub fn log(details: &Details, work: Option<Work<'_>>) -> Option<View> {
    let worktree = details.shown.worktree.as_ref()?;
    let read = work?.details.repository(worktree, &Spot::Log)?;
    Some(View::of(worktree.clone(), read.clone()))
}

/// The images: what the console `drawn`, and the image files of `links`
/// there are small copies of in `read`, newest first.
fn shots(drawn: &[Shot], links: &Links, read: Option<&SessionRead>) -> Vec<Shot> {
    let files = links.images.iter().filter_map(|f| {
        let thumb = read?.thumbs.get(&f.path)?;
        Some(Shot::file(&f.path, f.touch, f.at_ms, thumb.clone()))
    });
    newest_first(drawn.iter().cloned().chain(files).collect())
}

/// What was read of the worktree shown for the row opened: a change's files
/// or a file's diff.
pub fn repository(details: &Details, work: Option<Work<'_>>) -> Option<View> {
    let spot = details.drill.spot()?;
    let worktree = details.shown.worktree.as_ref()?;
    let read = work?.details.repository(worktree, &spot)?;
    Some(View::of(worktree.clone(), read.clone()))
}

/// The list the panel's cursor moves through: the components' rows, or the
/// files of a change opened; none while the panel shows no list.
pub fn list(details: &Details, work: Option<Work<'_>>) -> Option<Listing> {
    if details.drill.spot().is_none() {
        return entry_listing(details, work);
    }
    repository(details, work)
        .map(|v| v.listing)
        .filter(Listing::is_list)
}

/// What the conversation of the session shown says of itself, while it is
/// the conversation it goes on in.
pub fn stats(details: &Details, work: Option<Work<'_>>) -> Option<ConversationStats> {
    let shown = shown_session(details, work.map(|w| w.work()))?;
    let conversation = session_read(details, work)?.conversation.as_ref()?;
    (conversation.id == shown.session_id).then(|| conversation.stats.clone())
}

/// The gauges of the agent's usage: how full the shown conversation's
/// context is, then the account's limits at `now_ms`.
pub fn usage(details: &Details, work: Option<Work<'_>>, now_ms: u64) -> Vec<Gauge> {
    let mut out = match (&details.shown.usage, work) {
        (Some(account), Some(work)) => work
            .details
            .usage
            .get(account)
            .map(|limits| shown_gauges(limits, details.shown.usage_limits, now_ms))
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let context = stats(details, work).and_then(|stats| {
        let shown = shown_session(details, work.map(|w| w.work()))?;
        let asked = session_read(details, work)?
            .context
            .as_ref()
            .filter(|c| c.conversation == shown.session_id)
            .map(|c| c.context);
        context_gauge(&ConversationStats {
            context: stats.context.or(asked),
            ..stats
        })
    });
    if let Some(gauge) = context {
        out.insert(0, gauge);
    }
    out
}

/// The subagent opened.
pub fn opened_agent(
    details: &Details,
    work: Option<Work<'_>>,
) -> Option<tsumugi_model::subagents::Agent> {
    let call = details.drill.agent()?;
    session_read(details, work)?
        .links
        .as_ref()?
        .agents
        .iter()
        .find(|a| a.call == call)
        .cloned()
}

/// The message opened.
pub fn opened_note(details: &Details, work: Option<Work<'_>>) -> Option<Note> {
    let id = details.drill.message()?;
    session_read(details, work)?
        .notes
        .as_ref()?
        .iter()
        .find(|n| n.id == id)
        .cloned()
}

/// The process opened.
pub fn opened_process(details: &Details, work: Option<Work<'_>>) -> Option<Process> {
    let key = details.drill.process()?;
    session_read(details, work)?
        .processes
        .as_ref()?
        .iter()
        .find(|p| p.key == key)
        .cloned()
}

/// The prompt opened.
pub fn opened_prompt(
    details: &Details,
    work: Option<Work<'_>>,
) -> Option<tsumugi_model::links::Prompt> {
    let turn = details.drill.prompt()?;
    session_read(details, work)?
        .links
        .as_ref()?
        .prompts
        .iter()
        .find(|p| p.turn == turn)
        .cloned()
}

/// The task opened.
pub fn opened_task(details: &Details, work: Option<Work<'_>>) -> Option<TaskDetail> {
    let id = details.drill.task()?;
    detail_in(session_read(details, work), id)
}

fn detail_in(read: Option<&SessionRead>, id: &str) -> Option<TaskDetail> {
    if id.starts_with("\0node:") {
        return super::step_detail(&read?.rollup.as_ref()?.nodes, "", id);
    }
    task_detail(&timeline_of(read), id)
}

/// The conversations the agents kept in the worktree shown, as the host
/// listed them for it, each with the session of the environment that holds
/// it; none while they are not listed.
fn history(details: &Details, work: Option<Work<'_>>) -> Vec<PastRow> {
    let Some((sight, work)) = history_sight(details).zip(work) else {
        return Vec::new();
    };
    let sessions = work.tree.sessions();
    work.past
        .of(&sight)
        .unwrap_or_default()
        .iter()
        .map(|p| {
            let held = sessions
                .iter()
                .find(|s| s.agent == p.agent && s.session_id == p.id)
                .map(|s| s.id.clone());
            PastRow::new(p.clone(), held)
        })
        .collect()
}

/// Which conversations the host lists for the panel: those kept in the
/// worktree shown, while History is in sight of what a window shows.
pub(crate) fn history_sight(details: &Details) -> Option<tsumugi_protocol::PastSight> {
    let shown = &details.shown;
    (shown.open
        && matches!(shown.subject(), Subject::Session | Subject::Bot)
        && shows(details, Component::History))
    .then(|| tsumugi_protocol::PastSight {
        dir: shown.worktree.clone(),
    })
    .filter(|s| s.dir.is_some())
}

/// The root of the repository whose pull requests the host keeps read for
/// **github**, while it is in sight of what a window shows.
pub fn pulls_wanted(details: &Details, work: Option<&WorkSnapshot>) -> Option<PathBuf> {
    let shown = details.shown.open
        && details.shown.subject() == Subject::Session
        && in_sight(details)
            .iter()
            .any(|(p, _)| p.component.is_github() || p.component == Component::Readiness);
    let worktree = details.shown.worktree.as_ref().filter(|_| shown)?;
    let workspace = crate::tree::listed(work).workspace_of(worktree)?;
    workspace.git.then(|| workspace.root.clone())
}

/// The pull request open for the branch the worktree shown has checked out,
/// as last read: the root of its repository and its number.
pub fn branch_pull(details: &Details, work: Option<&WorkSnapshot>) -> Option<(PathBuf, u64)> {
    let worktree = details.shown.worktree.as_ref()?;
    let workspace = crate::tree::listed(work).workspace_of(worktree)?;
    let branch = workspace
        .worktrees
        .iter()
        .find(|w| &w.worktree.path == worktree)?
        .worktree
        .branch
        .as_ref()?;
    let pulls = crate::tree::github(work, &workspace.root)?
        .read(tsumugi_model::github::Listing::Pulls)?
        .as_ref()
        .ok()?;
    pulls
        .iter()
        .find(|i| i.pull.as_ref().is_some_and(|p| &p.head == branch))
        .map(|i| (workspace.root.clone(), i.number))
}

/// The machine's meters the components in sight show, together; none while
/// none shows the machine.
pub fn meters(details: &Details) -> Option<UsageSettings> {
    in_sight(details)
        .iter()
        .filter_map(|(p, _)| p.component.meter())
        .reduce(|a, b| a.or(b))
}

/// Whether the components in sight list the environment's profiles, with
/// the usage of every login they keep.
pub fn lists_profiles(details: &Details) -> bool {
    details.shown.open && shows(details, Component::Profiles)
}

/// What the host keeps read for the panel: the shown session's conversation,
/// and, for the components in sight, its links, messages and processes, the
/// spots of the worktree shown and the account's usage.
pub(crate) fn sight(details: &Details) -> Sight {
    let shown = &details.shown;
    let of_window = shown.subject() == Subject::Session;
    let has = |c| of_window && shows(details, c);
    let reads_entries = [
        Component::Prompts,
        Component::Running,
        Component::Processes,
        Component::Ports,
        Component::Sessions,
        Component::Messages,
        Component::Subagents,
        Component::Artifacts,
        Component::Images,
        Component::Links,
        Component::Files,
    ]
    .into_iter()
    .any(has);
    let mut spots = Vec::new();
    let readiness = has(Component::Readiness);
    if has(Component::Change) || has(Component::Changes) || readiness {
        spots.push(Spot::Files(Rev::WorkingCopy));
    }
    // The head says what Git has not finished and the base it compares with.
    if has(Component::Changes) || has(Component::Session) || readiness {
        spots.push(Spot::Branch);
    }
    if has(Component::Log) {
        spots.push(Spot::Log);
    }
    if let Some(spot) = details.drill.spot().filter(|s| !spots.contains(s)) {
        spots.push(spot);
    }
    let repositories = match &shown.worktree {
        Some(worktree) if of_window => spots
            .into_iter()
            .map(|spot| RepositorySight {
                worktree: worktree.clone(),
                spot,
            })
            .collect(),
        _ => Vec::new(),
    };
    Sight {
        session: shown.session.clone(),
        past: history_sight(details),
        details: shown.open,
        all_ports: shown.open
            && (status(details) || shown.project.is_some())
            && shows(details, Component::Ports),
        overview: reads_entries && !status(details),
        turn_snapshots: shown.open && shown.session.is_some() && has(Component::TurnSnapshots),
        repositories,
        usage: shown.usage.clone().filter(|_| {
            Component::ALL.iter().any(|c| {
                c.gauge().is_some_and(|g| match g {
                    crate::details::GaugeKind::Context => false,
                    crate::details::GaugeKind::Session => shown.usage_limits.session,
                    crate::details::GaugeKind::Week => shown.usage_limits.week,
                    crate::details::GaugeKind::Other => shown.usage_limits.models,
                }) && has(*c)
            })
        }),
        ..Default::default()
    }
}

/// Take in what was read again for the spot shown.
pub(crate) fn refresh(details: &mut Details, work: Option<Work<'_>>) {
    let now = work.map(|w| (w.seq, details.drill.spot()));
    if now.is_none() || details.refreshed == now {
        return;
    }
    details.refreshed = now;
    if let Some(v) = repository(details, work) {
        details.drill.refreshed(&v.listing);
    }
}

/// A subagent, process or task opened that the entries no longer list is
/// gone back from.
pub(crate) fn forget_gone(details: &mut Details, work: Option<&DetailsWork>) {
    let read = details
        .shown
        .session
        .as_ref()
        .and_then(|id| work?.sessions.get(id));
    let gone = details.drill.agent().is_some_and(|call| {
        !read
            .and_then(|r| r.links.as_ref())
            .is_some_and(|l| l.agents.iter().any(|a| a.call == call))
    }) || details.drill.process().is_some_and(|key| {
        !read
            .and_then(|r| r.processes.as_ref())
            .is_some_and(|rows| rows.iter().any(|p| p.key == key))
    }) || details
        .drill
        .task()
        .is_some_and(|id| detail_in(read, id).is_none());
    if gone {
        details.drill.back();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #[test]
    fn details_edits_the_displayed_project_across_tree_selections() {
        use crate::tree::nav::ProjectPart;
        for row in [
            Item::Project(here(), "other".into()),
            Item::ProjectPart(here(), "other".into(), ProjectPart::Bots),
            Item::Workspace(here(), "/shared".into()),
        ] {
            let run = scenario()
                .with_state(|s| {
                    s.content.focus = crate::content::Area::Details;
                    s.tree.selected = Some(row);
                })
                .send(Msg::EditProject(here(), "shown".into()));
            let sheet = run.state().overlays.project_sheet.as_ref().unwrap();
            assert_eq!(sheet.project.as_deref(), Some("shown"));
            assert!(sheet.seed.is_none());
            assert_eq!(run.state().content.focus, crate::content::Area::Details);
        }
    }

    #[test]
    fn details_edits_the_displayed_bot_from_bot_and_home_chat_rows() {
        for row in [
            Item::Bot(here(), "other".into(), "other".into()),
            Item::Session(here(), "home".into()),
        ] {
            let run = scenario()
                .with_state(|s| {
                    s.content.focus = crate::content::Area::Details;
                    s.tree.selected = Some(row);
                })
                .send(Msg::EditBot(here(), "shown".into(), "bot".into()));
            let sheet = run.state().overlays.bot_sheet.as_ref().unwrap();
            assert_eq!(sheet.environment, here());
            assert_eq!(sheet.project, "shown");
            assert_eq!(sheet.bot.as_deref(), Some("bot"));
            assert_eq!(run.state().content.focus, crate::content::Area::Details);
        }
    }
    const OVERVIEW: usize = 0;
    const CHANGES: usize = 1;
    const LOG: usize = 2;
    const AGENTS: usize = 3;
    const RESOURCES: usize = 4;
    const TIMELINE: usize = 5;

    /// The tabs the behaviour below is told against: one sheet each, as the
    /// panel had them before it was arranged, so what Tsumugi ships may
    /// change without these.
    const CLASSIC: &str = "[panel.session]\n\
        foot = [\"context\", \"session-limit\", \"week-limit\", \"model-limits\", \"cpu\", \"gpu\", \"memory\", \"storage\"]\n\
        [[panel.session.tabs]]\ntitle = \"Overview\"\n\
        components = [\"session\", \"change\", { component = \"timeline\", shown = 3 }, \"running\", { component = \"about\", folded = true }]\n\
        [[panel.session.tabs]]\ntitle = \"Changes\"\ncomponents = [\"changes\"]\n\
        [[panel.session.tabs]]\ntitle = \"Log\"\ncomponents = [\"log\"]\n\
        [[panel.session.tabs]]\ntitle = \"Agents\"\ncomponents = [\"sessions\", \"messages\", \"subagents\"]\n\
        [[panel.session.tabs]]\ntitle = \"Resources\"\ncomponents = [\"artifacts\", \"images\", \"links\", \"files\"]\n\
        [[panel.session.tabs]]\ntitle = \"Timeline\"\ncomponents = [\"timeline\"]\n";

    fn scenario() -> Scenario {
        Scenario::new().event(crate::config::testing::configured(CLASSIC))
    }

    /// The panel of a window that shows something.
    fn of_window() -> Details {
        let mut details = Details::default();
        details.shown.described = true;
        details
    }

    use crate::testing::here;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use tsumugi_model::Agent;
    use tsumugi_model::links::{Peer, Touch};
    use tsumugi_model::repository::{DiffKind, DiffLine, Listing as Read, Rev};
    use tsumugi_model::subagents::{Agent as Subagent, Standing};
    use tsumugi_model::testing::session;
    use tsumugi_model::usage::{Limit, Severity, Window};
    use tsumugi_protocol::{
        AgentsWork, ContextRead, ConversationRead, DetailsChange, RepositoryRead, Request,
    };

    use super::*;
    use crate::content::Axis;
    use crate::msg::Msg;
    use crate::scenario::Scenario;
    use crate::testing::{ListedBuilder, SnapshotBuilder, listed, patch, snapshot};
    use crate::tree::Place;

    /// The sessions the host lists, every one these tests show, outside git
    /// in `/w`.
    fn listing() -> ListedBuilder {
        let ids = ["a", "b", "s1", "s2", "session-one", "session-two"];
        listed().outside_git().sessions(ids.map(|id| {
            session(id)
                .cwd("/w")
                .session_id(format!("{id}-conversation"))
        }))
    }

    /// The focused window showing the session `id`, or nothing once it closes,
    /// the middle left at the worktree it was in.
    fn shown(id: Option<&str>, worktree: Option<&str>) -> Msg {
        match id {
            Some(id) => Msg::Show {
                thing: Tab::Session(here(), id.into()),
                place: worktree.map(|w| Place::at(&here(), w)),
                how: None,
            },
            None => Msg::Window(crate::actions::Action::TabClose),
        }
    }

    /// The host's word of `agent`, whose account has usage limits or not.
    fn with_usage(agent: Agent, limits: bool) -> AgentsWork {
        AgentsWork {
            agents: vec![AgentFacts {
                agent,
                program: agent.key().into(),
                usage_url: None,
                usage_limits: limits,
            }],
        }
    }

    fn told(told: Told) -> Msg {
        Msg::DetailsShown(Box::new(told))
    }

    fn link(kind: LinkKind, target: &str) -> Link {
        Link {
            kind,
            target: target.into(),
            title: None,
            line: None,
        }
    }

    /// The host's first word: the sessions listed, and what was read of them.
    fn work(details: DetailsWork) -> SnapshotBuilder {
        snapshot().listed(listing()).details(details)
    }

    fn read(id: &str, read: SessionRead) -> DetailsWork {
        DetailsWork {
            sessions: BTreeMap::from([(id.to_string(), read)]),
            ..Default::default()
        }
    }

    fn with_links(links: Links) -> SessionRead {
        SessionRead {
            links: Some(links),
            ..Default::default()
        }
    }

    fn watched(run: &Scenario) -> Vec<Sight> {
        run.effects()
            .iter()
            .filter_map(|e| match e {
                Effect::Host {
                    request: Request::Watch(sight),
                    ..
                } => Some((**sight).clone()),
                _ => None,
            })
            .collect()
    }

    fn local(run: &Scenario) -> Vec<Effect> {
        run.last_effects()
            .iter()
            .filter(|e| !matches!(e, Effect::Host { .. }))
            .cloned()
            .collect()
    }

    fn entries_of(run: &Scenario) -> Option<Listing> {
        entry_listing(&run.state().details, run.state().hosts.own_work())
    }

    #[test]
    fn another_environment_s_tab_has_its_details_read_by_that_environment_s_host() {
        use crate::testing::{shows_there, there};
        let run = scenario().event(snapshot().listed(listing()));
        let run =
            shows_there(run, [session("b").cwd("/t")]).send(Msg::ShowSession(there(), "b".into()));
        let watched_by = |environment: &EnvironmentId| {
            run.state()
                .hosts
                .get(environment)
                .map(|h| h.watched.session.clone())
        };
        assert_eq!(watched_by(&there()), Some(Some("b".into())));
        assert_eq!(watched_by(&here()), Some(None));
        let again = run.send(Msg::DetailsReadAgain);
        assert_eq!(
            again.last_effects(),
            [Effect::Host {
                environment: there(),
                request: Request::ReadAgain,
            }]
        );
    }

    #[test]
    fn the_host_is_asked_to_read_what_the_panel_shows_once_each_time_it_changes() {
        let run = scenario().send_all([
            shown(Some("a"), Some("/w")),
            shown(Some("a"), Some("/w")),
            Msg::DetailsTab(LOG),
            Msg::DetailsTab(LOG),
            shown(None, Some("/w")),
        ]);
        let sights: Vec<_> = watched(&run)
            .into_iter()
            .map(|s| {
                (
                    s.session,
                    s.overview,
                    s.repositories
                        .into_iter()
                        .map(|r| (r.worktree, r.spot))
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            sights,
            [
                (
                    Some("a".into()),
                    true,
                    vec![
                        ("/w".into(), Spot::Files(Rev::WorkingCopy)),
                        ("/w".into(), Spot::Branch)
                    ]
                ),
                (Some("a".into()), false, vec![("/w".into(), Spot::Log)]),
                (None, false, vec![("/w".into(), Spot::Log)]),
            ]
        );
    }

    #[test]
    fn opening_the_turn_snapshots_heading_focuses_the_list() {
        use tsumugi_protocol::{TurnSnapshot, TurnSnapshotKind, TurnSnapshotsRead};
        let run = Scenario::new()
            .event(work(DetailsWork::default()))
            .send(shown(Some("a"), Some("/w")))
            .send(Msg::DetailsTab(1))
            .event(patch(2).change(DetailsChange::TurnSnapshots {
                session: "a".into(),
                read: Some(TurnSnapshotsRead {
                    worktree: "/w".into(),
                    snapshots: vec![TurnSnapshot {
                        number: 1,
                        kind: TurnSnapshotKind::Turn,
                        commit: "abc".into(),
                        at_ms: 0,
                    }],
                }),
            }))
            .send(Msg::DetailsKey(Key::Open));
        assert!(run.effects().contains(&Effect::FocusTurnSnapshots));
    }

    #[test]
    fn a_new_worktree_takes_the_panel_back_to_its_sheet_s_top() {
        let log = RepositoryRead {
            spot: Spot::Log,
            listing: Ok(Read::Log(vec![tsumugi_model::repository::Commit {
                id: "c1".into(),
                ..Default::default()
            }])),
            revision: None,
        };
        let opened = scenario()
            .event(work(DetailsWork::default()))
            .send_all([
                shown(Some("a"), Some("/w")),
                shown(None, Some("/w")),
                Msg::DetailsTab(LOG),
            ])
            .event(patch(2).change(DetailsChange::Repository {
                worktree: "/w".into(),
                read: log,
            }))
            .send(Msg::DetailsKey(Key::Open));
        assert_eq!(
            opened.state().details.drill.spot(),
            Some(Spot::Files(Rev::Commit("c1".into())))
        );
        let same = opened.send(shown(Some("a"), Some("/w")));
        assert_eq!(
            same.state().details.drill.spot(),
            Some(Spot::Files(Rev::Commit("c1".into())))
        );
        // A draft is where it was made, as a session not listed is not.
        let moved = same.send(Msg::Show {
            thing: Tab::draft(here(), "/v"),
            place: Some(Place::at(&here(), "/v")),
            how: None,
        });
        assert_eq!(moved.state().details.drill, Drill::new(LOG));
    }

    #[test]
    fn the_sheet_keys_choose_a_sheet_and_step_along_from_its_top() {
        let cases: Vec<(Vec<Msg>, usize)> = vec![
            (vec![], OVERVIEW),
            (vec![Msg::DetailsTab(CHANGES)], CHANGES),
            (vec![Msg::DetailsTabStep(1)], CHANGES),
            (vec![Msg::DetailsTabStep(-1)], TIMELINE + 1),
            (
                vec![Msg::DetailsTab(TIMELINE), Msg::DetailsTabStep(1)],
                TIMELINE + 1,
            ),
        ];
        for (msgs, sheet) in cases {
            let run = scenario()
                .send(shown(Some("a"), Some("/w")))
                .send_all(msgs.clone());
            assert_eq!(run.state().details.drill, Drill::new(sheet), "{msgs:?}");
        }
    }

    #[test]
    fn the_keys_on_the_entries_use_the_row_selected() {
        let links = Links {
            urls: vec![link(LinkKind::Url, "https://a.dev")],
            files: vec![link(LinkKind::File(Touch::Edited), "/w/a.rs")],
            ..Default::default()
        };
        // (keys, effects of the last); rows: Links heading, url, Files
        // heading, file.
        let cases: Vec<(Vec<Key>, Vec<Effect>)> = vec![
            (
                vec![Key::Down, Key::Open],
                vec![Effect::Open {
                    environment: here(),
                    target: "https://a.dev".into(),
                }],
            ),
            (
                vec![Key::Down, Key::Copy],
                vec![Effect::Copy {
                    text: "https://a.dev".into(),
                    done: "Copied https://a.dev".into(),
                }],
            ),
            (vec![Key::Down, Key::Reveal], vec![]),
            (
                vec![Key::Last, Key::Reveal],
                vec![Effect::Reveal {
                    environment: here(),
                    path: "/w/a.rs".into(),
                }],
            ),
            (
                vec![Key::Last, Key::Open],
                vec![Effect::Open {
                    environment: here(),
                    target: "/w/a.rs".into(),
                }],
            ),
            (vec![Key::Copy], vec![]),
        ];
        for (keys, want) in cases {
            let run = scenario()
                .event(work(read("a", with_links(links.clone()))))
                .send_all([shown(Some("a"), None), Msg::DetailsTab(RESOURCES)])
                .send_all(keys.iter().copied().map(Msg::DetailsKey));
            assert_eq!(local(&run), want, "{keys:?}");
        }
    }

    #[test]
    fn opening_a_session_row_shows_it_while_it_runs() {
        let peers = |name: &str| Links {
            peers: vec![Peer {
                name: name.into(),
                sent: true,
                received: false,
            }],
            ..Default::default()
        };
        let running = scenario()
            .event(work(read("a", with_links(peers("b")))))
            .send_all([shown(Some("a"), None), Msg::DetailsTab(AGENTS)])
            .send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Open)]);
        assert_eq!(local(&running), [Effect::ShowSession(here(), "b".into())]);
        let gone = scenario()
            .event(work(read("a", with_links(peers("gone")))))
            .send_all([shown(Some("a"), None), Msg::DetailsTab(AGENTS)])
            .send(Msg::DetailsClick(1));
        assert_eq!(local(&gone), [Effect::Notice("gone is not running".into())]);
        let revealed = gone.send(Msg::DetailsKey(Key::Reveal));
        assert_eq!(local(&revealed), []);
    }

    #[test]
    fn a_heading_folds_its_group_and_stays_selected() {
        let links = Links {
            urls: (0..3)
                .map(|i| link(LinkKind::Url, &format!("https://{i}.dev")))
                .collect(),
            files: vec![link(LinkKind::File(Touch::Read), "/w/a.rs")],
            ..Default::default()
        };
        let run = scenario()
            .event(work(read("a", with_links(links))))
            .send_all([shown(Some("a"), None), Msg::DetailsTab(RESOURCES)])
            .send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Fold)]);
        let d = &run.state().details;
        assert!(is_folded(d, Group::Links));
        let listing = entries_of(&run).unwrap();
        assert_eq!(d.drill.selected(&listing), listing.heading(Group::Links));
        let unfolded = run.send(Msg::DetailsKey(Key::Open));
        assert!(!is_folded(&unfolded.state().details, Group::Links));
    }

    #[test]
    fn the_panel_is_open_with_its_side_panel_and_reads_by_the_settings() {
        let run = scenario().event(crate::config::testing::configured(
            "[details]\nlinks_shown = 3\n",
        ));
        assert!(run.state().details.shown.open);
        assert_eq!(run.state().details.shown.settings.links_shown, 3);
        let hidden = run.send(Msg::PanelToggle(
            crate::chrome::panels::layout::Side::Details,
        ));
        assert!(!hidden.state().details.shown.open);
        let again = hidden.send(Msg::PanelToggle(
            crate::chrome::panels::layout::Side::Details,
        ));
        assert!(again.state().details.shown.open);
    }

    #[test]
    fn a_group_folded_shows_its_first_few_again_once_unfolded() {
        let links = Links {
            files: (0..8)
                .map(|i| link(LinkKind::File(Touch::Read), &format!("/w/{i}.rs")))
                .collect(),
            ..Default::default()
        };
        let run = scenario()
            .event(crate::config::testing::configured(
                "[details]\nlinks_shown = 2\n",
            ))
            .event(work(read("a", with_links(links))))
            .send_all([shown(Some("a"), None), Msg::DetailsTab(RESOURCES)]);
        // Rows: heading, two files, the row to show all.
        let all = run.send(Msg::DetailsClick(3));
        assert_eq!(all.state().details.opened, HashSet::from([Group::Files]));
        let folded = all.send(Msg::DetailsClick(0));
        assert!(folded.state().details.opened.is_empty());
        let unfolded = folded.send(Msg::DetailsClick(0));
        let Some(Listing::Entries(entries)) = entries_of(&unfolded) else {
            panic!("no entries");
        };
        assert_eq!(entries.len(), 4);
    }

    #[test]
    fn process_rows_are_available_without_a_transcript_and_follow_only_the_shown_session() {
        let processes = SessionRead {
            processes: Some(vec![Process {
                key: "process-123".into(),
                pid: 123,
                name: "server".into(),
                ..Default::default()
            }]),
            ..Default::default()
        };
        let run = scenario()
            .event(work(read("session-one", processes)))
            .send(shown(Some("session-one"), None));
        let Some(Listing::Entries(entries)) = entries_of(&run) else {
            panic!("processes without transcript links")
        };
        assert!(
            entries
                .iter()
                .any(|e| matches!(e, Entry::Process(p) if p.pid == 123))
        );
        let other = entries_of(&run.send(shown(Some("session-two"), None)));
        assert!(
            !matches!(other, Some(Listing::Entries(e)) if e.iter().any(|e| matches!(e, Entry::Process(_))))
        );
    }

    fn listening(port: u16, host: &str) -> tsumugi_model::Port {
        tsumugi_model::Port {
            key: format!("\0port:{port}"),
            port,
            bind: "0.0.0.0".into(),
            host: host.into(),
            process: Process {
                key: format!("process-{port}"),
                pid: 100 + u32::from(port),
                name: "node".into(),
                ..Default::default()
            },
        }
    }

    const PORTS_TAB: &str =
        "[[panel.session.tabs]]\ntitle = \"Mine\"\ncomponents = [\"ports\", \"about\"]\n";

    fn ports_run(ports: Vec<tsumugi_model::Port>) -> Scenario {
        let read_ports = SessionRead {
            ports: Some(ports),
            ..Default::default()
        };
        Scenario::new()
            .event(crate::config::testing::configured(PORTS_TAB))
            .event(work(read("a", read_ports)))
            .send(shown(Some("a"), None))
    }

    #[test]
    fn profiles_toggle_from_their_configured_fold() {
        let settings = format!(
            "{PORTS_TAB}[[panel.environment.tabs]]
title='Status'
components=['environment', {{component='profiles', folded=true}}]"
        );
        let mut run = Scenario::new()
            .event(crate::config::testing::configured(&settings))
            .send(shown(Some("a"), None))
            .send(Msg::DetailsTab(1));
        for expected in [true, false, true] {
            let Some(Listing::Entries(rows)) = entries_of(&run) else {
                panic!("missing profiles")
            };
            assert!(
                matches!(rows.as_slice(), [Entry::Heading { folded, .. }] if *folded == expected)
            );
            run = run.send(Msg::DetailsClick(0));
        }
    }

    #[test]
    fn status_keeps_the_listener_owner_when_another_session_is_selected() {
        let ports = SessionRead {
            ports: Some(vec![listening(5173, "localhost")]),
            ..Default::default()
        };
        let run = Scenario::new()
            .event(crate::config::testing::configured(PORTS_TAB))
            .event(work(read("b", ports)))
            .send(shown(Some("a"), None))
            .send(Msg::DetailsTab(1));
        let Some(Listing::Entries(rows)) = entries_of(&run) else {
            panic!("missing Status ports")
        };
        assert!(matches!(
            rows.first(),
            Some(Entry::Heading {
                group: Group::Ports,
                folded: true,
                ..
            })
        ));
        let run = run.send(Msg::DetailsClick(0));
        let Some(Listing::Entries(rows)) = entries_of(&run) else {
            panic!("missing Status ports")
        };
        let row = &rows[1];
        assert!(matches!(row,Entry::Listener(port,owner) if owner.id=="b" && port.port==5173));
        assert!(matches!(
            used(&run.state().details, row, Use::Open(Opening::Existing)).as_slice(),
            [Effect::OpenPort { port: 5173, .. }]
        ));
        assert!(
            matches!(used(&run.state().details,row,Use::Copy).as_slice(),[Effect::Copy{text,..}] if text.contains("5173"))
        );
    }
    #[test]
    fn bot_history_follows_its_home_until_status_opens() {
        let mut d = of_window();
        d.shown.open = true;
        d.shown.bot = Some(("p".into(), "b".into()));
        d.shown.worktree = Some("/bot".into());
        assert_eq!(d.shown.subject(), Subject::Bot);
        assert_eq!(history_sight(&d).unwrap().dir, d.shown.worktree);
        let _ = show_tab(&mut d, 1);
        assert!(history_sight(&d).is_none());
    }
    #[test]
    fn a_project_requests_ports_while_its_overview_is_visible() {
        let mut d = of_window();
        d.shown.open = true;
        d.shown.project = Some("p".into());
        assert_eq!(d.shown.subject(), Subject::Project);
        assert!(sight(&d).all_ports);
        assert!(!lists_profiles(&d));
    }
    #[test]
    fn status_subscribes_to_all_ports_only_while_selected() {
        let mut d = ports_run(vec![]).state().details.clone();
        assert!(!sight(&d).all_ports);
        let _ = show_tab(&mut d, 1);
        assert!(sight(&d).all_ports);
        assert!(lists_profiles(&d));
        assert!(meters(&d).is_some());
        let _ = step_tab(&mut d, 1);
        assert!(!lists_profiles(&d));
        assert!(!sight(&d).all_ports);
    }
    #[test]
    fn the_ports_a_session_listens_on_are_listed_under_a_heading_of_their_own() {
        let run = ports_run(vec![
            listening(3000, "localhost"),
            listening(5173, "localhost"),
        ]);
        let Some(Listing::Entries(entries)) = entries_of(&run) else {
            panic!("no entries");
        };
        let ports: Vec<_> = entries
            .iter()
            .filter_map(|e| match e {
                Entry::Port(p) => Some(p.port),
                _ => None,
            })
            .collect();
        assert_eq!(ports, [3000, 5173]);
        assert!(entries.iter().any(|e| matches!(
            e,
            Entry::Heading {
                group: Group::Ports,
                count: 2,
                ..
            }
        )));
        // Ports are not what runs: the Running group does not count them.
        assert!(!entries.iter().any(|e| matches!(
            e,
            Entry::Heading {
                group: Group::Running,
                ..
            }
        )));
    }

    #[test]
    fn a_session_that_listens_on_nothing_has_no_ports_heading() {
        let run = ports_run(Vec::new());
        let Some(Listing::Entries(entries)) = entries_of(&run) else {
            return;
        };
        assert!(!entries.iter().any(|e| matches!(
            e,
            Entry::Heading {
                group: Group::Ports,
                ..
            }
        )));
    }

    #[test]
    fn a_port_opens_as_a_page_of_its_work_machine_and_copies_its_address() {
        // Rows: the Ports heading, then the port.
        let pressed = |key| {
            local(
                &ports_run(vec![listening(3000, "localhost")])
                    .send(Msg::DetailsSelect(1))
                    .send(Msg::DetailsKey(key)),
            )
        };
        assert_eq!(
            pressed(Key::Open),
            [Effect::OpenPort {
                environment: here(),
                port: 3000,
                url: "http://localhost:3000".into(),
            }]
        );
        assert_eq!(
            pressed(Key::Copy),
            [Effect::Copy {
                text: "localhost:3000".into(),
                done: "Copied localhost:3000".into(),
            }]
        );
        assert_eq!(pressed(Key::Reveal), []);
    }

    #[test]
    fn resources_list_drawn_images_of_the_session_shown_after_its_artifacts() {
        let links = Links {
            artifacts: vec![link(LinkKind::Artifact, "https://claude.ai/artifact/a")],
            urls: vec![link(LinkKind::Url, "https://a.dev")],
            ..Default::default()
        };
        let run = scenario()
            .event(work(read("s1", with_links(links))))
            .send_all([
                shown(Some("s1"), None),
                Msg::DetailsTab(RESOURCES),
                told(Told {
                    drawn: vec![Shot::console(1, 1, 1, 5, None)],
                }),
            ]);
        let Some(Listing::Entries(entries)) = entries_of(&run) else {
            panic!("no entries");
        };
        let groups: Vec<_> = entries
            .iter()
            .filter_map(|e| match e {
                Entry::Heading { group, .. } => Some(*group),
                _ => None,
            })
            .collect();
        assert_eq!(groups, [Group::Artifacts, Group::Images, Group::Links]);
    }

    #[test]
    fn resources_show_the_image_files_they_have_small_copies_of_newest_first() {
        let image = |path: &str, at_ms: u64| tsumugi_model::links::ImageFile {
            path: path.into(),
            touch: Touch::Read,
            at_ms: Some(at_ms),
        };
        let thumb: Arc<str> = "data:image/png;base64,AA==".into();
        let read_now = SessionRead {
            links: Some(Links {
                images: vec![
                    image("/w/a.png", 1),
                    image("/w/b.png", 3),
                    image("/w/c.png", 4),
                ],
                ..Default::default()
            }),
            thumbs: BTreeMap::from([
                ("/w/a.png".to_string(), Some(thumb.clone())),
                ("/w/b.png".to_string(), None),
            ]),
            ..Default::default()
        };
        let got = shots(
            &[Shot::console(9, 2, 2, 2, None)],
            read_now.links.as_ref().unwrap(),
            Some(&read_now),
        );
        assert_eq!(
            got.iter()
                .map(|s| (s.at_ms, s.thumb.clone()))
                .collect::<Vec<_>>(),
            [(Some(3), None), (Some(2), None), (Some(1), Some(thumb))]
        );
    }

    #[test]
    fn the_console_s_images_and_the_files_run_newest_first_together() {
        let file = |path: &str, at_ms: Option<u64>| tsumugi_model::links::ImageFile {
            path: path.into(),
            touch: Touch::Read,
            at_ms,
        };
        let thumb: Arc<str> = "data:image/png;base64,AA==".into();
        // A file gone has no small copy, and is not listed.
        let read_now = SessionRead {
            links: Some(Links {
                images: vec![file("/w/a.png", Some(9)), file("/w/b.png", None)],
                ..Default::default()
            }),
            thumbs: BTreeMap::from([("/w/a.png".to_string(), Some(thumb))]),
            ..Default::default()
        };
        let got = shots(
            &[Shot::console(1, 2, 2, 5, None)],
            read_now.links.as_ref().unwrap(),
            Some(&read_now),
        );
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].at_ms, Some(9));
        assert_eq!(got[1].at_ms, Some(5));
    }

    #[test]
    fn resources_list_links_only_for_the_session_they_were_read_for() {
        let links = Links {
            urls: vec![link(LinkKind::Url, "https://a.dev")],
            ..Default::default()
        };
        let resources = |id: Option<&str>| [shown(id, None), Msg::DetailsTab(RESOURCES)];
        let run = scenario().event(work(read("s1", with_links(links))));
        assert!(entries_of(&run.send_all(resources(Some("s1")))).is_some());
        let run = scenario().event(work(read(
            "s1",
            with_links(Links {
                urls: vec![link(LinkKind::Url, "https://a.dev")],
                ..Default::default()
            }),
        )));
        assert!(entries_of(&run.send_all(resources(Some("s2")))).is_none());
        let run = scenario().event(work(read("s1", SessionRead::default())));
        let Some(Listing::Entries(rows)) = entries_of(&run.send_all(resources(None))) else {
            panic!("missing Status")
        };
        assert!(matches!(
            rows.as_slice(),
            [Entry::Heading {
                group: Group::Profiles,
                ..
            }]
        ));
    }

    #[test]
    fn what_is_read_again_steps_back_from_a_file_no_longer_changed() {
        let file = tsumugi_model::repository::Change {
            status: " M".into(),
            path: "a.rs".into(),
            from: None,
        };
        let files = RepositoryRead {
            spot: Spot::Files(Rev::WorkingCopy),
            listing: Ok(Read::Files(vec![file.clone()])),
            revision: None,
        };
        let diff = |lines: Vec<DiffLine>| DetailsChange::Repository {
            worktree: "/w".into(),
            read: RepositoryRead {
                spot: Spot::Diff(Rev::WorkingCopy, file.clone()),
                listing: Ok(Read::Diff(lines)),
                revision: None,
            },
        };
        let opened = scenario()
            .event(work(DetailsWork::default()))
            .send_all([
                shown(Some("a"), Some("/w")),
                shown(None, Some("/w")),
                Msg::DetailsTab(CHANGES),
            ])
            .event(patch(2).change(DetailsChange::Repository {
                worktree: "/w".into(),
                read: files,
            }))
            .send(Msg::DetailsClick(0));
        let diffing = Some(Spot::Diff(Rev::WorkingCopy, file.clone()));
        assert_eq!(opened.state().details.drill.spot(), diffing);
        let changed = opened.event(patch(3).change(diff(vec![DiffLine {
            kind: DiffKind::Added,
            text: "+x".into(),
        }])));
        assert_eq!(changed.state().details.drill.spot(), diffing);
        let unchanged = changed.event(patch(4).change(diff(vec![])));
        assert_eq!(unchanged.state().details.drill.spot(), None);
    }

    #[test]
    fn a_subagent_gone_from_the_entries_is_gone_back_from() {
        let agent = Subagent {
            call: "toolu_1".into(),
            id: None,
            description: "Look around".into(),
            title: None,
            kind: None,
            prompt: "look".into(),
            standing: Standing::Running,
            started_ms: None,
            ended_ms: None,
            steps: Vec::new(),
        };
        let links = Links {
            agents: vec![agent],
            ..Default::default()
        };
        let opened = scenario()
            .event(work(read("a", with_links(links))))
            .send(shown(Some("a"), None))
            .send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Open)]);
        assert_eq!(opened.state().details.drill.agent(), Some("toolu_1"));
        assert!(opened_agent(&opened.state().details, opened.state().hosts.own_work()).is_some());
        let scrolled = opened.send(Msg::DetailsKey(Key::Down));
        assert_eq!(local(&scrolled), [Effect::ScrollDetails(Scroll::Down)]);
        let gone = scrolled.event(patch(2).change(DetailsChange::Links {
            session: "a".into(),
            links: Links::default(),
        }));
        assert_eq!(gone.state().details.drill.agent(), None);
    }

    #[test]
    fn the_keys_that_go_back_leave_a_message_opened_for_its_list() {
        let note = Note {
            id: "n1".into(),
            outgoing: false,
            other: "leader".into(),
            body: "Look around".into(),
            sent_ms: 0,
        };
        let opened = scenario()
            .event(work(read(
                "a",
                SessionRead {
                    links: Some(Links::default()),
                    notes: Some(vec![note]),
                    ..Default::default()
                },
            )))
            .send_all([shown(Some("a"), None), Msg::DetailsTab(AGENTS)])
            .send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Open)]);
        assert_eq!(opened.state().details.drill.message(), Some("n1"));
        let scrolled = opened.send(Msg::DetailsKey(Key::Down));
        assert_eq!(local(&scrolled), [Effect::ScrollDetails(Scroll::Down)]);
        let back = scrolled.send(Msg::DetailsKey(Key::Fold));
        assert_eq!(back.state().details.drill.message(), None);
        let Some(ref l @ Listing::Entries(ref entries)) = entries_of(&back) else {
            panic!("the entries are shown");
        };
        let at = back.state().details.drill.selected(l).unwrap();
        assert!(matches!(&entries[at], Entry::Message(n) if n.id == "n1"));
    }

    fn journal(ops: serde_json::Value) -> Vec<tsumugi_model::timeline::Entry> {
        vec![tsumugi_model::timeline::Entry {
            at_ms: 1,
            ops: serde_json::from_value(ops).unwrap(),
        }]
    }

    /// A tree `goal` whose task `a` is done, `b` in progress and `c` to do.
    fn working() -> SessionRead {
        SessionRead {
            links: Some(Links::default()),
            timeline: Some(journal(serde_json::json!([
                {"op": "add", "id": "goal", "title": "Goal"},
                {"op": "add", "id": "a", "parent": "goal", "title": "A", "status": "completed"},
                {"op": "add", "id": "b", "parent": "goal", "title": "B", "status": "in_progress"},
                {"op": "add", "id": "c", "parent": "goal", "title": "C"},
            ]))),
            ..Default::default()
        }
    }

    fn selected_key(run: &Scenario) -> Option<String> {
        let Some(ref l @ Listing::Entries(ref entries)) = entries_of(run) else {
            return None;
        };
        let at = run.state().details.drill.selected(l)?;
        Some(match &entries[at] {
            Entry::Tree(card) => format!("tree {}", card.id),
            Entry::Task(line) => line.id.clone(),
            other => format!("{other:?}"),
        })
    }

    fn timeline_rows(run: &Scenario) -> usize {
        match entries_of(run) {
            Some(Listing::Entries(entries)) => entries.len(),
            _ => 0,
        }
    }

    #[test]
    fn a_task_of_the_timeline_opens_its_history_and_the_keys_that_go_back_leave_it_for_its_tree() {
        let shown_tree = scenario()
            .event(work(read("a", working())))
            .send_all([shown(Some("a"), None), Msg::DetailsTab(TIMELINE)]);
        assert_eq!(timeline_rows(&shown_tree), 4);
        let opened = shown_tree.send_all([
            Msg::DetailsKey(Key::Down),
            Msg::DetailsKey(Key::Down),
            Msg::DetailsKey(Key::Open),
        ]);
        assert_eq!(opened.state().details.drill.task(), Some("b"));
        let detail = opened_task(&opened.state().details, opened.state().hosts.own_work()).unwrap();
        assert_eq!(
            (detail.tree.as_str(), detail.task.title.as_str()),
            ("Goal", "B")
        );
        let back = opened.send(Msg::DetailsKey(Key::Fold));
        assert_eq!(back.state().details.drill.task(), None);
        assert_eq!(selected_key(&back).as_deref(), Some("b"));
    }

    #[test]
    fn a_tree_folds_from_its_card_and_from_its_tasks() {
        let shown_tree = scenario()
            .event(work(read("a", working())))
            .send_all([shown(Some("a"), None), Msg::DetailsTab(TIMELINE)]);
        let folded = shown_tree.send(Msg::DetailsKey(Key::Open));
        assert_eq!(timeline_rows(&folded), 1);
        let unfolded = folded.send(Msg::DetailsKey(Key::Open));
        assert_eq!(timeline_rows(&unfolded), 4);
        let from_task = unfolded.send_all([Msg::DetailsKey(Key::Last), Msg::DetailsKey(Key::Fold)]);
        assert_eq!(timeline_rows(&from_task), 1);
        assert_eq!(selected_key(&from_task).as_deref(), Some("tree goal"));
        let clicked = from_task.send(Msg::DetailsClick(0));
        assert_eq!(timeline_rows(&clicked), 4);
    }

    fn leaf(kind: &str, id: &str, standing: &str, session: Option<&str>) -> serde_json::Value {
        serde_json::json!({
            "kind": kind, "id": id, "title": id.to_uppercase(), "standing": standing,
            "session": session,
        })
    }

    /// A session with a running node holding a finished one, a task not led
    /// yet with a finished node left out, and the plan `working()` has.
    fn rolled() -> SessionRead {
        let mut run = leaf("session", "run", "running", Some("s-run"));
        run["children"] = serde_json::json!([leaf("session", "old", "done", Some("s-old"))]);
        let mut waiting = leaf("task", "wait", "waiting", None);
        waiting["cut"] = serde_json::json!(2);
        SessionRead {
            rollup: Some(
                serde_json::from_value(serde_json::json!({
                    "summary": {"running": 1, "waiting": 1, "done": 3},
                    "nodes": [run, waiting],
                }))
                .unwrap(),
            ),
            ..working()
        }
    }

    fn below_rows(run: &Scenario) -> Vec<String> {
        let Some(Listing::Entries(entries)) = entries_of(run) else {
            return Vec::new();
        };
        entries
            .iter()
            .map(|e| match e {
                Entry::Below(Below::Summary(_)) => "summary".to_owned(),
                Entry::Below(Below::Node(card)) => {
                    format!("{}{}", card.title, if card.folded { " +" } else { "" })
                }
                Entry::Below(Below::Cut(cut)) => cut.text(),
                Entry::Below(Below::Step(step)) => format!("step {}", step.line.id),
                Entry::Tree(card) => format!("tree {}", card.id),
                Entry::Task(line) => line.id.clone(),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn rollup_shown() -> Scenario {
        scenario()
            .event(work(read("a", rolled())))
            .send_all([shown(Some("a"), None), Msg::DetailsTab(TIMELINE)])
    }

    #[test]
    fn timeline_completed_group_opens_with_enter_and_closes_with_a_click() {
        let mut session = working();
        session.timeline = Some(journal(serde_json::json!([
            {"op":"add","id":"past","title":"Finished","status":"completed"}
        ])));
        let folded = scenario()
            .event(work(read("a", session)))
            .send_all([shown(Some("a"), None), Msg::DetailsTab(TIMELINE)]);
        assert_eq!(timeline_rows(&folded), 1);
        let open = folded.send(Msg::DetailsKey(Key::Open));
        assert_eq!(timeline_keys(&open), ["tree past"]);
        assert_eq!(timeline_rows(&open.send(Msg::DetailsClick(0))), 1);
    }

    #[test]
    fn timeline_worker_step_opens_its_own_history_even_with_an_identical_local_id() {
        let mut session = rolled();
        session.rollup.as_mut().unwrap().nodes[0].entries = journal(serde_json::json!([
            {"op":"add","id":"goal","title":"Worker"},
            {"op":"add","id":"a","parent":"goal","title":"Child","status":"blocked","note":"waiting"}
        ]));
        let opened = scenario().event(work(read("a", session))).send_all([
            shown(Some("a"), None),
            Msg::DetailsTab(TIMELINE),
            Msg::DetailsClick(2),
        ]);
        let detail = opened_task(&opened.state().details, opened.state().hosts.own_work()).unwrap();
        assert_eq!(detail.tree, "Worker");
        assert_eq!(detail.history[0].note.as_deref(), Some("waiting"));
    }

    #[test]
    fn the_rollup_is_listed_above_the_session_s_own_trees() {
        assert_eq!(
            below_rows(&rollup_shown()),
            [
                "summary",
                "RUN",
                "OLD",
                "WAIT +",
                "tree goal",
                "a",
                "b",
                "c"
            ]
        );
        let plain = scenario()
            .event(work(read("a", working())))
            .send_all([shown(Some("a"), None), Msg::DetailsTab(TIMELINE)]);
        assert_eq!(below_rows(&plain), ["tree goal", "a", "b", "c"]);
    }

    #[test]
    fn enter_on_a_node_opens_its_session_and_a_waiting_task_opens_nothing() {
        let on_run = rollup_shown().send(Msg::DetailsKey(Key::Down));
        let opened = on_run.send(Msg::DetailsKey(Key::Open));
        assert_eq!(
            local(&opened),
            [Effect::ShowSession(here(), "s-run".into())]
        );
        assert_eq!(
            below_rows(&opened),
            [
                "summary",
                "RUN",
                "OLD",
                "WAIT +",
                "tree goal",
                "a",
                "b",
                "c"
            ]
        );
        let on_wait = opened.send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Down)]);
        assert_eq!(
            selected_key(&on_wait)
                .as_deref()
                .map(|k| k.contains("wait")),
            Some(true)
        );
        let waiting = on_wait.send(Msg::DetailsKey(Key::Open));
        assert_eq!(local(&waiting), []);
    }

    #[test]
    fn a_node_with_no_session_folds_and_unfolds_from_its_key() {
        let on_wait = rollup_shown().send_all([
            Msg::DetailsKey(Key::Down),
            Msg::DetailsKey(Key::Down),
            Msg::DetailsKey(Key::Down),
            Msg::DetailsKey(Key::Open),
        ]);
        assert_eq!(
            below_rows(&on_wait),
            [
                "summary",
                "RUN",
                "OLD",
                "WAIT",
                "2 more finished",
                "tree goal",
                "a",
                "b",
                "c"
            ]
        );
        let again = on_wait.send(Msg::DetailsKey(Key::Open));
        assert_eq!(below_rows(&again)[3], "WAIT +");
    }

    #[test]
    fn the_keys_that_fold_fold_a_node_and_the_node_a_row_is_under_and_unfold_a_folded_one() {
        let folded =
            rollup_shown().send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Fold)]);
        assert_eq!(
            below_rows(&folded)[..4],
            ["summary", "RUN +", "WAIT +", "tree goal"]
        );
        let unfolded = folded.send(Msg::DetailsKey(Key::Fold));
        assert_eq!(below_rows(&unfolded)[..3], ["summary", "RUN", "OLD"]);
        let from_cut = unfolded.send_all([
            Msg::DetailsKey(Key::Down),
            Msg::DetailsKey(Key::Down),
            Msg::DetailsKey(Key::Open),
            Msg::DetailsKey(Key::Down),
            Msg::DetailsKey(Key::Fold),
        ]);
        assert_eq!(
            below_rows(&from_cut)[..4],
            ["summary", "RUN", "OLD", "WAIT +"]
        );
        assert!(selected_key(&from_cut).unwrap().contains("wait"));
    }

    #[test]
    fn a_click_on_a_card_folds_it_and_a_click_on_its_title_shows_its_session() {
        let on_run = rollup_shown();
        let folded = on_run.send(Msg::DetailsClick(1));
        assert_eq!(local(&folded), []);
        assert_eq!(below_rows(&folded)[..3], ["summary", "RUN +", "WAIT +"]);
        let jumped = folded.send(Msg::DetailsJump(1));
        assert_eq!(
            local(&jumped),
            [Effect::ShowSession(here(), "s-run".into())]
        );
        let waiting = jumped.send(Msg::DetailsJump(2));
        assert_eq!(local(&waiting), []);
        let summary = waiting.send(Msg::DetailsClick(0));
        assert_eq!(below_rows(&summary)[..3], ["summary", "RUN +", "WAIT +"]);
    }

    #[test]
    fn what_a_user_folded_stays_while_another_session_is_shown() {
        let folded = rollup_shown().send(Msg::DetailsClick(1));
        let elsewhere = folded
            .send(shown(Some("b"), None))
            .send(shown(Some("a"), None));
        assert_eq!(below_rows(&elsewhere)[..3], ["summary", "RUN +", "WAIT +"]);
    }

    /// Trees `t1` to `t4`, each with a task to do, the newest last.
    fn planned() -> SessionRead {
        let ops: Vec<serde_json::Value> = (1..=4)
            .flat_map(|n| {
                [
                    serde_json::json!({"op": "add", "id": format!("t{n}"), "title": format!("T{n}")}),
                    serde_json::json!({"op": "add", "id": format!("t{n}a"), "parent": format!("t{n}"), "title": "A"}),
                ]
            })
            .collect();
        SessionRead {
            links: Some(Links::default()),
            timeline: Some(journal(serde_json::Value::Array(ops))),
            ..Default::default()
        }
    }

    fn timeline_keys(run: &Scenario) -> Vec<String> {
        let Some(Listing::Entries(entries)) = entries_of(run) else {
            return Vec::new();
        };
        entries
            .iter()
            .filter_map(|e| match e {
                Entry::Tree(card) => Some(format!("tree {}", card.id)),
                Entry::Task(line) => Some(line.id.clone()),
                Entry::More {
                    group: Group::Timeline,
                    hidden,
                } => Some(format!("more {hidden}")),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_overview_lists_the_newest_trees_each_folding_on_its_own() {
        let overview = scenario()
            .event(work(read("a", planned())))
            .send(shown(Some("a"), None));
        assert_eq!(
            timeline_keys(&overview),
            [
                "tree t4", "t4a", "tree t3", "t3a", "tree t2", "t2a", "more 1"
            ]
        );
        assert_eq!(selected_key(&overview).as_deref(), Some("tree t4"));
        let folded = overview.send(Msg::DetailsKey(Key::Open));
        assert_eq!(
            timeline_keys(&folded),
            ["tree t4", "tree t3", "t3a", "tree t2", "t2a", "more 1"]
        );
        assert_eq!(selected_key(&folded).as_deref(), Some("tree t4"));
        let from_task = folded.send_all([
            Msg::DetailsKey(Key::Down),
            Msg::DetailsKey(Key::Down),
            Msg::DetailsKey(Key::Fold),
        ]);
        assert_eq!(
            timeline_keys(&from_task),
            ["tree t4", "tree t3", "tree t2", "t2a", "more 1"]
        );
        assert_eq!(selected_key(&from_task).as_deref(), Some("tree t3"));
    }

    #[test]
    fn the_overview_s_row_past_its_trees_shows_them_all() {
        let overview = scenario()
            .event(work(read("a", planned())))
            .send(shown(Some("a"), None));
        let at = {
            let Some(Listing::Entries(entries)) = entries_of(&overview) else {
                panic!("the overview lists its rows");
            };
            entries
                .iter()
                .position(|e| {
                    matches!(
                        e,
                        Entry::More {
                            group: Group::Timeline,
                            ..
                        }
                    )
                })
                .unwrap()
        };
        let all = overview.send(Msg::DetailsClick(at));
        assert_eq!(
            timeline_keys(&all),
            [
                "tree t4", "t4a", "tree t3", "t3a", "tree t2", "t2a", "tree t1", "t1a"
            ]
        );
    }

    #[test]
    fn the_overview_says_nothing_of_a_timeline_its_agent_never_recorded() {
        let overview = scenario()
            .event(work(read(
                "a",
                SessionRead {
                    links: Some(Links::default()),
                    ..Default::default()
                },
            )))
            .send(shown(Some("a"), None));
        assert_eq!(timeline_keys(&overview), Vec::<String>::new());
    }

    #[test]
    fn a_task_opened_that_is_removed_meanwhile_is_gone_back_from() {
        let opened = scenario()
            .event(work(read("a", working())))
            .send_all([shown(Some("a"), None), Msg::DetailsTab(TIMELINE)])
            .send_all([Msg::DetailsKey(Key::Last), Msg::DetailsKey(Key::Open)]);
        assert_eq!(opened.state().details.drill.task(), Some("c"));
        let mut entries = working().timeline.unwrap();
        entries.push(tsumugi_model::timeline::Entry {
            at_ms: 2,
            ops: serde_json::from_value(serde_json::json!([{"op": "remove", "id": "c"}])).unwrap(),
        });
        let gone = opened.event(patch(2).change(DetailsChange::Timeline {
            session: "a".into(),
            entries,
        }));
        assert_eq!(gone.state().details.drill.task(), None);
    }

    #[test]
    fn a_sheet_without_a_list_scrolls() {
        let cases = [
            (Key::Down, Scroll::Down),
            (Key::Up, Scroll::Up),
            (Key::First, Scroll::Top),
            (Key::Last, Scroll::Bottom),
        ];
        for (key, scroll) in cases {
            let run = Scenario::new()
                .event(crate::config::testing::configured(
                    "[[panel.environment.tabs]]\ntitle='Status'\ncomponents=['environment']",
                ))
                .send(Msg::DetailsKey(key));
            assert_eq!(local(&run), [Effect::ScrollDetails(scroll)], "{key:?}");
        }
    }

    #[test]
    fn the_foot_shows_the_context_asked_for_only_while_its_conversation_goes_on() {
        let conversation = |id: &str| ConversationRead {
            id: id.into(),
            stats: ConversationStats::default(),
        };
        let asked = |id: &str| ContextRead {
            conversation: id.into(),
            context: (50_000, 200_000),
        };
        let limits = vec![Limit {
            window: Window::Session,
            percent: 10.0,
            resets_ms: None,
            severity: Severity::Normal,
        }];
        // (conversation read, context asked of, usage shown, gauges, the
        // first a context's)
        let cases = [
            (
                "a-conversation",
                "a-conversation",
                Some(Agent::Claude),
                2,
                true,
            ),
            ("a-conversation", "old", Some(Agent::Claude), 1, false),
            ("old", "a-conversation", Some(Agent::Claude), 1, false),
            ("a-conversation", "a-conversation", None, 1, true),
        ];
        for (read_id, asked_id, usage_of, count, context) in cases {
            let mut details = read(
                "a",
                SessionRead {
                    conversation: Some(conversation(read_id)),
                    context: Some(asked(asked_id)),
                    ..Default::default()
                },
            );
            details.usage.insert(
                Account {
                    agent: Agent::Claude,
                    home: None,
                },
                limits.clone(),
            );
            let run = scenario()
                .event(
                    work(details)
                        .with(|w| w.agents = with_usage(Agent::Claude, usage_of.is_some())),
                )
                .send(shown(Some("a"), None));
            let got = usage(&run.state().details, run.state().hosts.own_work(), 0);
            assert_eq!(
                (got.len(), got[0].context()),
                (count, context),
                "{read_id} {asked_id} {usage_of:?}"
            );
        }
    }

    #[test]
    fn usage_depends_only_on_the_console_agent() {
        for agent in [Agent::Claude, Agent::Codex] {
            let facts = with_usage(agent, true);
            let facts = facts.of(agent);
            let account = Account { agent, home: None };
            let usage = |tab: Option<&Tab>| {
                let mut details = Details::default();
                follow_usage(&mut details, tab, account.clone(), facts, ShownLimits::ALL);
                details.shown.usage
            };
            for tab in [
                Tab::Session(here(), "session".into()),
                Tab::Draft {
                    environment: here(),
                    worktree: "/project".into(),
                    id: Default::default(),
                },
            ] {
                assert_eq!(usage(Some(&tab)), Some(account.clone()));
            }
            assert_eq!(usage(Some(&Tab::Terminal(here(), 1))), None);
            assert_eq!(usage(None), None);
        }
        let mut details = Details::default();
        let draft = Tab::draft(here(), "/project");
        let codex = Account {
            agent: Agent::Codex,
            home: None,
        };
        follow_usage(&mut details, Some(&draft), codex, None, ShownLimits::ALL);
        assert_eq!(details.shown.usage, None, "nothing told of the agent");
    }

    #[test]
    fn usage_filters_account_limits_by_the_shown_profile_while_keeping_context() {
        let account = Account {
            agent: Agent::Claude,
            home: None,
        };
        let mut details_work = read(
            "a",
            SessionRead {
                conversation: Some(ConversationRead {
                    id: "a-conversation".into(),
                    stats: ConversationStats {
                        context: Some((50_000, 200_000)),
                        ..Default::default()
                    },
                }),
                ..Default::default()
            },
        );
        details_work.usage.insert(
            account.clone(),
            vec![
                Limit {
                    window: Window::Session,
                    percent: 10.0,
                    resets_ms: None,
                    severity: Severity::Normal,
                },
                Limit {
                    window: Window::Week,
                    percent: 25.0,
                    resets_ms: None,
                    severity: Severity::Normal,
                },
                Limit {
                    window: Window::WeekOf("Opus".into()),
                    percent: 40.0,
                    resets_ms: None,
                    severity: Severity::Normal,
                },
            ],
        );
        let mut run = scenario()
            .event(work(details_work).with(|w| w.agents = with_usage(Agent::Claude, true)))
            .send(shown(Some("a"), None));
        let facts = with_usage(Agent::Claude, true);
        let mut d = run.state().details.clone();
        follow_usage(
            &mut d,
            Some(&Tab::Session(here(), "a".into())),
            account.clone(),
            facts.of(Agent::Claude),
            ShownLimits {
                session: false,
                week: true,
                models: false,
            },
        );
        let got = usage(&d, run.state().hosts.own_work(), 0);
        let labels: Vec<_> = got.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, ["Context", "Week"]);

        follow_usage(
            &mut d,
            Some(&Tab::Terminal(here(), 1)),
            account,
            facts.of(Agent::Claude),
            ShownLimits {
                session: false,
                week: false,
                models: false,
            },
        );
        assert_eq!(d.shown.usage_limits, ShownLimits::ALL);
        let _ = &mut run;
    }

    #[test]
    fn about_is_folded_until_unfolded_and_copies_the_fact_selected() {
        let run = scenario()
            .event(work(read("a", SessionRead::default())))
            .send(shown(Some("a"), Some("/w")));
        let Some(Listing::Entries(entries)) = entries_of(&run) else {
            panic!("no entries");
        };
        assert!(matches!(
            entries.as_slice(),
            [Entry::Heading {
                group: Group::About,
                folded: true,
                ..
            }]
        ));
        let unfolded = run.send(Msg::DetailsKey(Key::Open));
        let Some(Listing::Entries(entries)) = entries_of(&unfolded) else {
            panic!("no entries");
        };
        let worktree = entries
            .iter()
            .position(|e| matches!(e, Entry::Fact(f) if f.label == "Worktree"))
            .expect("the worktree is told");
        let copied = unfolded
            .send(Msg::DetailsSelect(worktree))
            .send(Msg::DetailsKey(Key::Copy));
        assert_eq!(
            local(&copied),
            [Effect::Copy {
                text: "/w".into(),
                done: "Copied /w".into(),
            }]
        );
        let opened = copied.send(Msg::DetailsKey(Key::Open));
        assert_eq!(local(&opened), []);
    }

    #[test]
    fn a_row_under_running_folds_running() {
        let processes = SessionRead {
            processes: Some(vec![Process {
                key: "process-1".into(),
                pid: 1,
                name: "server".into(),
                ..Default::default()
            }]),
            ..Default::default()
        };
        let run = scenario()
            .event(work(read("a", processes)))
            .send(shown(Some("a"), None))
            .send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Fold)]);
        assert!(is_folded(&run.state().details, Group::Running));
        let listing = entries_of(&run).unwrap();
        assert_eq!(
            run.state().details.drill.selected(&listing),
            listing.heading(Group::Running)
        );
    }

    #[test]
    fn the_overview_tells_the_change_the_worktree_is_on_from_its_files_read() {
        let files = RepositoryRead {
            spot: Spot::Files(Rev::WorkingCopy),
            listing: Ok(Read::Files(Vec::new())),
            revision: Some(tsumugi_model::repository::Revision {
                id: "x-full".into(),
                short: "x".into(),
                description: "core: keep it\n\nWhy.".into(),
            }),
        };
        let run = scenario()
            .event(work(DetailsWork::default()))
            .send(shown(Some("a"), Some("/w")))
            .event(patch(2).change(DetailsChange::Repository {
                worktree: "/w".into(),
                read: files,
            }));
        let change = working_copy(&run.state().details, run.state().hosts.own_work());
        assert_eq!(
            change.and_then(|v| v.revision).map(|r| r.short),
            Some("x".into())
        );
        let log = run.send(Msg::DetailsTab(LOG));
        assert_eq!(
            watched(&log).last().unwrap().repositories[0].spot,
            Spot::Log
        );
    }

    #[test]
    fn the_overview_branch_follows_host_reads_without_reselecting_the_session() {
        use tsumugi_model::repository::{Branch, Comparison, Head};
        let branch_read = |name: &str| DetailsChange::Repository {
            worktree: "/w".into(),
            read: RepositoryRead {
                spot: Spot::Branch,
                listing: Ok(Read::Branch(Box::new(Branch {
                    head: Head::Branch(name.into()),
                    operation: None,
                    chosen: None,
                    comparison: Comparison {
                        status: tsumugi_model::repository::Compared::Ready,
                        base: None,
                        merge_base: None,
                        ahead: 0,
                        behind: 0,
                        added: 0,
                        removed: 0,
                        files: Vec::new(),
                    },
                }))),
                revision: None,
            },
        };
        let run = scenario()
            .event(work(DetailsWork::default()))
            .send(shown(Some("a"), Some("/w")))
            .event(patch(2).change(branch_read("first")))
            .event(patch(3).change(branch_read("second")));
        let place = shown_place(
            &run.state().details,
            run.state().hosts.own_work(),
            None,
            None,
        );
        assert_eq!(place.head, Some(Head::Branch("second".into())));
        let detached = run.event(patch(4).change(DetailsChange::Repository {
            worktree: "/w".into(),
            read: RepositoryRead {
                spot: Spot::Branch,
                listing: Ok(Read::Branch(Box::new(Branch {
                    head: Head::Detached("abc123".into()),
                    operation: None,
                    chosen: None,
                    comparison: Comparison {
                        status: tsumugi_model::repository::Compared::Ready,
                        base: None,
                        merge_base: None,
                        ahead: 0,
                        behind: 0,
                        added: 0,
                        removed: 0,
                        files: Vec::new(),
                    },
                }))),
                revision: None,
            },
        }));
        let place = shown_place(
            &detached.state().details,
            detached.state().hosts.own_work(),
            None,
            None,
        );
        assert_eq!(place.head, Some(Head::Detached("abc123".into())));
    }

    #[test]
    fn the_agents_and_resources_sheets_are_read_from_the_conversation_and_not_the_worktree() {
        for sheet in [AGENTS, RESOURCES] {
            let run = scenario().send_all([shown(Some("a"), Some("/w")), Msg::DetailsTab(sheet)]);
            let sight = watched(&run).last().cloned().unwrap();
            assert!(sight.overview, "{sheet:?}");
            assert!(sight.repositories.is_empty(), "{sheet:?}");
        }
    }

    /// Resources of `a` listing an image its console drew and, older, an
    /// image file: rows Images heading, the drawn one, the file.
    pub(crate) fn with_images() -> Scenario {
        let read_now = SessionRead {
            links: Some(Links {
                images: vec![tsumugi_model::links::ImageFile {
                    path: "/w/plot.png".into(),
                    touch: Touch::Edited,
                    at_ms: Some(1),
                }],
                ..Default::default()
            }),
            thumbs: BTreeMap::from([("/w/plot.png".to_string(), None)]),
            ..Default::default()
        };
        scenario().event(work(read("a", read_now))).send_all([
            shown(Some("a"), Some("/w")),
            Msg::DetailsTab(RESOURCES),
            told(Told {
                drawn: vec![Shot::console(7, 64, 32, 5, None)],
            }),
        ])
    }

    pub(crate) fn drawn_tab() -> Tab {
        Tab::Drawn {
            environment: here(),
            session: "a".into(),
            id: 7,
            width: 64,
            height: 32,
        }
    }

    #[test]
    fn opening_an_image_looks_at_it_in_the_lightbox() {
        for (keys, thing) in [
            (vec![Key::Down, Key::Open], drawn_tab()),
            (
                vec![Key::Last, Key::Open],
                Tab::Viewer(here(), "/w/plot.png".into()),
            ),
        ] {
            let run = with_images().send_all(keys.iter().copied().map(Msg::DetailsKey));
            assert_eq!(local(&run), [Effect::Lightbox(thing)], "{keys:?}");
        }
    }

    #[test]
    fn opening_an_image_in_a_split_or_a_tab_shows_it_in_the_content() {
        let (drawn, file) = (drawn_tab(), Tab::Viewer(here(), "/w/plot.png".into()));
        // (keys, what is shown, how)
        let cases = [
            (
                vec![Key::Down, Key::OpenIn(Opening::Split(Axis::Row))],
                &drawn,
                Opening::Split(Axis::Row),
            ),
            (
                vec![Key::Last, Key::OpenIn(Opening::Tab)],
                &file,
                Opening::Tab,
            ),
            (
                vec![Key::Last, Key::OpenIn(Opening::Split(Axis::Column))],
                &file,
                Opening::Split(Axis::Column),
            ),
        ];
        for (keys, thing, how) in cases {
            let run = with_images().send_all(keys.iter().copied().map(Msg::DetailsKey));
            assert_eq!(
                local(&run),
                [Effect::Show {
                    thing: thing.clone(),
                    how
                }],
                "{keys:?}"
            );
        }
    }

    #[test]
    fn a_click_on_an_image_looks_at_it_in_the_lightbox() {
        let (drawn, file) = (drawn_tab(), Tab::Viewer(here(), "/w/plot.png".into()));
        for (at, thing) in [(1, drawn), (2, file)] {
            let run = with_images().send(Msg::DetailsClick(at));
            assert_eq!(local(&run), [Effect::Lightbox(thing.clone())], "{thing:?}");
        }
    }

    #[test]
    fn the_lightbox_holds_the_images_of_resources_in_their_order() {
        let file = Tab::Viewer(here(), "/w/plot.png".into());
        let run = with_images();
        let work = run.state().hosts.whole(&here());
        assert_eq!(
            images(&run.state().details, work, true),
            [drawn_tab(), file]
        );
        // A work machine's files are read on this computer by no viewer.
        assert_eq!(images(&run.state().details, work, false), [drawn_tab()]);
    }

    #[test]
    fn only_an_image_opens_in_a_split_or_a_tab() {
        let links = Links {
            urls: vec![link(LinkKind::Url, "https://a.dev")],
            ..Default::default()
        };
        // (key on the address, effects)
        let cases = [
            (Key::OpenIn(Opening::Split(Axis::Row)), vec![]),
            (Key::OpenIn(Opening::Tab), vec![]),
        ];
        for (key, want) in cases {
            let run = scenario()
                .event(work(read("a", with_links(links.clone()))))
                .send_all([shown(Some("a"), None), Msg::DetailsTab(RESOURCES)])
                .send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(key)]);
            assert_eq!(local(&run), want, "{key:?}");
        }
    }

    #[test]
    fn the_panel_stays_on_the_session_while_one_of_its_images_is_shown() {
        for thing in [drawn_tab(), Tab::Viewer(here(), "/w/plot.png".into())] {
            // The keys are in the panel the image is picked from, not on a row
            // of the sidebar, which would be told of in its place.
            let run = with_images()
                .send(Msg::Focus(crate::content::Area::Details))
                .send(Msg::Show {
                    thing: thing.clone(),
                    place: None,
                    how: Some(Opening::Existing),
                });
            assert_eq!(
                run.state().details.shown.session.as_deref(),
                Some("a"),
                "{thing:?}"
            );
            assert!(entries_of(&run).is_some(), "{thing:?}");
        }
    }

    #[test]
    fn a_file_shown_in_another_worktree_describes_no_session() {
        let run = with_images().send(Msg::Show {
            thing: Tab::Viewer(here(), "/elsewhere/a.png".into()),
            place: Some(Place::at(&here(), "/elsewhere")),
            how: None,
        });
        assert_eq!(run.state().details.shown.session, None);
    }
    /// A file and an address the session `a` came across.
    fn file_and_url() -> SessionRead {
        with_links(Links {
            urls: vec![link(LinkKind::Url, "https://a.dev")],
            files: vec![link(LinkKind::File(Touch::Read), "/w/a.rs")],
            ..Default::default()
        })
    }

    /// The session `a` shown with the panel made of the settings `panel`.
    fn laid_out(panel: &str) -> Scenario {
        Scenario::new()
            .event(crate::config::testing::configured(panel))
            .event(work(read("a", file_and_url())))
            .send(shown(Some("a"), Some("/w")))
    }

    fn keys(listing: Option<Listing>) -> Vec<String> {
        match listing {
            Some(Listing::Entries(entries)) => entries
                .iter()
                .map(|e| match e {
                    Entry::Heading { group, folded, .. } => {
                        format!(
                            "{}{}",
                            group.title(),
                            if *folded { " (folded)" } else { "" }
                        )
                    }
                    Entry::Link(l) => l.target.clone(),
                    Entry::Pinned(r) => format!("pinned {}", r.target),
                    other => format!("{other:?}"),
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn a_tab_of_the_user_s_lists_the_rows_of_its_components_in_their_order() {
        let run = laid_out(
            "[[panel.session.tabs]]\ntitle = \"Mine\"\ncomponents = [\"links\", \"files\"]\n",
        );
        assert_eq!(
            keys(entries_of(&run)),
            ["Links", "https://a.dev", "Files", "/w/a.rs"]
        );
    }

    fn kept(id: &str, title: &str, at_ms: u64) -> tsumugi_model::Past {
        tsumugi_model::Past {
            agent: Agent::Claude,
            id: id.into(),
            cwd: "/w".into(),
            title: title.into(),
            at_ms,
            command: format!("claude --resume {id}"),
            ..Default::default()
        }
    }

    const HISTORY_TAB: &str = "[[panel.session.tabs]]\ntitle = \"Mine\"\ncomponents = [\"history\", \"files\"]\n\
         [[panel.session.tabs]]\ntitle = \"Other\"\ncomponents = [\"files\"]\n";

    /// The session `a` shown in `/w` with History in the panel, where the
    /// host listed `pasts` for the worktree.
    fn history_in(pasts: Vec<tsumugi_model::Past>) -> Scenario {
        let sight = tsumugi_protocol::PastSight {
            dir: Some("/w".into()),
        };
        Scenario::new()
            .event(crate::config::testing::configured(HISTORY_TAB))
            .event(work(read("a", file_and_url())).with(|w| w.past.listed = Some((sight, pasts))))
            .send(shown(Some("a"), Some("/w")))
    }

    fn past_rows(run: &Scenario) -> Vec<(String, Option<String>)> {
        match entries_of(run) {
            Some(Listing::Entries(entries)) => entries
                .iter()
                .filter_map(|e| match e {
                    Entry::Past(p) => Some((p.past.id.clone(), p.session.clone())),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn the_conversations_kept_in_the_worktree_shown_are_listed_under_history_as_the_host_ordered_them()
     {
        let run = history_in(vec![kept("c2", "second", 20), kept("c1", "first", 10)]);
        assert_eq!(
            keys(entries_of(&run))[0],
            "History",
            "{:?}",
            keys(entries_of(&run))
        );
        let ids: Vec<_> = past_rows(&run).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, ["c2", "c1"]);
    }

    #[test]
    fn a_conversation_a_running_session_holds_says_which_session() {
        let mut held = kept("a-conversation", "held", 30);
        held.id = "a-conversation".into();
        let run = history_in(vec![held, kept("c1", "gone", 10)]);
        assert_eq!(
            past_rows(&run),
            [
                ("a-conversation".to_string(), Some("a".to_string())),
                ("c1".to_string(), None)
            ]
        );
    }

    #[test]
    fn conversations_listed_for_another_directory_are_not_history() {
        let sight = tsumugi_protocol::PastSight {
            dir: Some("/elsewhere".into()),
        };
        let run = Scenario::new()
            .event(crate::config::testing::configured(HISTORY_TAB))
            .event(
                work(read("a", file_and_url()))
                    .with(|w| w.past.listed = Some((sight, vec![kept("c1", "x", 1)]))),
            )
            .send(shown(Some("a"), Some("/w")));
        assert_eq!(past_rows(&run), []);
    }

    #[test]
    fn history_asks_the_host_for_the_worktree_s_conversations_only_while_it_is_in_sight() {
        let run = history_in(vec![]);
        let asked = sight(&run.state().details).past;
        assert_eq!(
            asked,
            Some(tsumugi_protocol::PastSight {
                dir: Some("/w".into())
            })
        );
        // What the host is told to watch is the panel's.
        assert_eq!(run.state().hosts.own().watched.past, asked);
        let elsewhere = run.send(Msg::DetailsTab(1));
        assert_eq!(sight(&elsewhere.state().details).past, None);
        assert_eq!(elsewhere.state().hosts.own().watched.past, None);
    }

    #[test]
    fn opening_a_conversation_shows_the_session_holding_it_or_resumes_it_in_a_new_one() {
        let held = kept("a-conversation", "held", 30);
        let gone = kept("c1", "gone", 10);
        let open = |keys: &[Key]| {
            let run = history_in(vec![held.clone(), gone.clone()]);
            local(&run.send_all(keys.iter().copied().map(Msg::DetailsKey)))
        };
        assert_eq!(
            open(&[Key::Down, Key::Open]),
            [Effect::ShowSession(here(), "a".into())]
        );
        assert_eq!(
            open(&[Key::Down, Key::Down, Key::Open]),
            [Effect::Resume {
                environment: here(),
                past: gone.clone()
            }]
        );
        assert_eq!(
            open(&[Key::Down, Key::Down, Key::Copy]),
            [Effect::Copy {
                text: "claude --resume c1".into(),
                done: "Copied the resume command".into()
            }]
        );
    }

    fn issue_in(id: &str, dir: &str) -> tsumugi_model::LocalIssue {
        tsumugi_model::LocalIssue {
            hidden: false,
            id: id.into(),
            number: 0,
            dir: dir.into(),
            title: id.into(),
            body: String::new(),
            state: tsumugi_model::LocalIssueState::Done,
            record: None,
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            project: Some("p".into()),
            members: Vec::new(),
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
            requester: None,
        }
    }

    #[test]
    fn a_task_or_an_issue_selected_in_the_tree_is_described_by_the_folder_it_was_worked_in() {
        use crate::tree::nav::Item;
        for item in [
            Item::Task(here(), "t1".into()),
            Item::LocalIssue(here(), "/tasks/t1".into(), "t1".into()),
        ] {
            let run = Scenario::new()
                .event(crate::config::testing::configured(HISTORY_TAB))
                .event(
                    work(read("a", file_and_url()))
                        .with(|w| w.tree.local_issues = vec![issue_in("t1", "/tasks/t1")]),
                )
                .with_state(|s| s.tree.selected = Some(item.clone()))
                .send(Msg::Focus(crate::content::Area::Sidebar));
            assert_eq!(
                run.state().details.shown.worktree.as_deref(),
                Some(Path::new("/tasks/t1")),
                "{item:?}"
            );
        }
    }

    pub(crate) fn resource(project: &str, target: &str) -> tsumugi_model::Resource {
        tsumugi_model::Resource {
            id: format!("{project}{target}"),
            project: project.into(),
            target: target.into(),
            label: None,
            note: None,
        }
    }

    /// The session `a` shown in `/w` with the panel made of the settings
    /// `panel`, where the projects keep `resources`.
    pub(crate) fn pinned_in(panel: &str, resources: Vec<tsumugi_model::Resource>) -> Scenario {
        Scenario::new()
            .event(crate::config::testing::configured(panel))
            .event(work(read("a", file_and_url())).with(|w| w.tree.resources = resources))
            .send(shown(Some("a"), Some("/w")))
    }

    pub(crate) const PINNED_TAB: &str =
        "[[panel.session.tabs]]\ntitle = \"Mine\"\ncomponents = [\"pinned\", \"files\"]\n";

    #[test]
    fn the_resources_of_the_shown_project_are_listed_under_pinned_and_those_of_others_are_not() {
        let run = pinned_in(
            PINNED_TAB,
            vec![
                resource("/w", "https://a.dev/doc"),
                resource("/elsewhere", "https://b.dev"),
                resource("/w", "/etc/a.conf"),
            ],
        );
        assert_eq!(
            keys(entries_of(&run)),
            [
                "Pinned",
                "pinned https://a.dev/doc",
                "pinned /etc/a.conf",
                "Files",
                "/w/a.rs"
            ]
        );
    }

    #[test]
    fn a_project_that_keeps_nothing_lists_no_pinned_heading() {
        let run = pinned_in(PINNED_TAB, vec![resource("/elsewhere", "https://b.dev")]);
        assert_eq!(keys(entries_of(&run)), ["Files", "/w/a.rs"]);
    }

    #[test]
    fn a_pinned_address_opens_in_a_page_and_a_pinned_path_in_its_file_tab_and_either_copies() {
        let pressed = |keys: &[Key]| {
            let run = pinned_in(
                PINNED_TAB,
                vec![
                    resource("/w", "https://a.dev/doc"),
                    resource("/w", "/etc/a.conf"),
                ],
            );
            local(&run.send_all(keys.iter().copied().map(Msg::DetailsKey)))
        };
        assert_eq!(
            pressed(&[Key::Down, Key::Open]),
            [Effect::OpenAddress {
                environment: here(),
                worktree: "/w".into(),
                url: "https://a.dev/doc".into(),
                how: Opening::Existing,
            }]
        );
        assert_eq!(
            pressed(&[Key::Down, Key::Down, Key::Open]),
            [Effect::OpenFile {
                environment: here(),
                path: "/etc/a.conf".into(),
                how: Opening::Existing,
            }]
        );
        assert_eq!(pressed(&[Key::Down, Key::Reveal]), []);
        assert_eq!(
            pressed(&[Key::Down, Key::Down, Key::Reveal]),
            [Effect::Reveal {
                environment: here(),
                path: "/etc/a.conf".into()
            }]
        );
        assert_eq!(
            pressed(&[Key::Down, Key::Copy]),
            [Effect::Copy {
                text: "https://a.dev/doc".into(),
                done: "Copied https://a.dev/doc".into()
            }]
        );
    }

    #[test]
    fn a_pinned_address_the_browser_does_not_take_is_left_to_the_system() {
        let run = pinned_in(PINNED_TAB, vec![resource("/w", "ssh://host/repo")]);
        let opened = run.send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Open)]);
        assert_eq!(
            local(&opened),
            [Effect::Open {
                environment: here(),
                target: "ssh://host/repo".into()
            }]
        );
    }

    #[test]
    fn a_pinned_resource_opens_in_a_tab_or_a_split_as_the_keys_say() {
        let run = pinned_in(PINNED_TAB, vec![resource("/w", "/etc/a.conf")]);
        let tab = run.send_all([
            Msg::DetailsKey(Key::Down),
            Msg::DetailsKey(Key::OpenIn(Opening::Tab)),
        ]);
        assert_eq!(
            local(&tab),
            [Effect::OpenFile {
                environment: here(),
                path: "/etc/a.conf".into(),
                how: Opening::Tab,
            }]
        );
    }

    #[test]
    fn a_component_alone_in_its_tab_lists_its_rows_without_a_heading() {
        let run = laid_out(
            "[[panel.session.tabs]]\ntitle = \"Files\"\ncomponents = [\"files\"]\n\
             [[panel.session.tabs]]\ntitle = \"Both\"\ncomponents = [\"files\", \"links\"]\n",
        );
        assert_eq!(keys(entries_of(&run)), ["/w/a.rs"]);
        let both = run.send(Msg::DetailsTab(1));
        assert_eq!(keys(entries_of(&both))[0], "Files");
    }

    #[test]
    fn a_component_placed_folded_starts_folded_until_its_heading_is_opened() {
        let run = laid_out(
            "[[panel.session.tabs]]\ntitle = \"T\"\n\
             components = [\"files\", { component = \"links\", folded = true }]\n",
        );
        assert_eq!(
            keys(entries_of(&run)),
            ["Files", "/w/a.rs", "Links (folded)"]
        );
        let opened = run.send(Msg::DetailsClick(2));
        assert_eq!(
            keys(entries_of(&opened)),
            ["Files", "/w/a.rs", "Links", "https://a.dev"]
        );
        let shut = opened.send(Msg::DetailsClick(2));
        assert!(shut.state().details.toggled.is_empty());
    }

    #[test]
    fn a_component_placed_to_show_fewer_shows_its_first_and_a_row_for_the_rest() {
        let links = Links {
            files: (0..4)
                .map(|i| link(LinkKind::File(Touch::Read), &format!("/w/{i}.rs")))
                .collect(),
            ..Default::default()
        };
        let run = scenario()
            .event(crate::config::testing::configured(
                "[[panel.session.tabs]]\ntitle = \"T\"\n\
                 components = [\"links\", { component = \"files\", shown = 1 }]\n",
            ))
            .event(work(read("a", with_links(links))))
            .send(shown(Some("a"), None));
        let Some(Listing::Entries(entries)) = entries_of(&run) else {
            panic!("rows listed");
        };
        assert!(matches!(
            entries.as_slice(),
            [
                Entry::Heading { .. },
                Entry::Link(_),
                Entry::More { hidden: 3, .. }
            ]
        ));
    }

    #[test]
    fn the_host_reads_only_what_the_components_in_sight_need() {
        let sight = |panel: &str| {
            watched(&laid_out(panel))
                .last()
                .cloned()
                .expect("the host is asked")
        };
        let machine = sight(
            "[panel.session]\nfoot = []\n[[panel.session.tabs]]\ntitle = \"M\"\ncomponents = [\"cpu\", \"gpu\", \"memory\", \"storage\"]\n",
        );
        assert!(!machine.overview);
        assert!(machine.repositories.is_empty());
        assert_eq!(machine.usage, None);
        assert_eq!(machine.system, Some(UsageSettings::default()));
        let repository = sight(
            "[panel.session]\nfoot = []\n[[panel.session.tabs]]\ntitle = \"R\"\ncomponents = [\"log\", \"changes\"]\n",
        );
        let spots: Vec<Spot> = repository
            .repositories
            .into_iter()
            .map(|r| r.spot)
            .collect();
        assert_eq!(
            spots,
            [Spot::Files(Rev::WorkingCopy), Spot::Branch, Spot::Log]
        );
        assert_eq!(repository.system, Some(UsageSettings::NONE));
        let head = sight(
            "[panel.session]\nfoot = []\n[[panel.session.tabs]]\ntitle = \"H\"\ncomponents = [\"session\"]\n",
        );
        let spots: Vec<Spot> = head.repositories.into_iter().map(|r| r.spot).collect();
        assert_eq!(
            spots,
            [Spot::Branch],
            "the head says where the branch stands"
        );
        let links = sight(
            "[panel.session]\nfoot = []\n[[panel.session.tabs]]\ntitle = \"L\"\ncomponents = [\"links\"]\n",
        );
        assert!(links.overview);
    }

    #[test]
    fn parts_beside_each_other_share_a_line_and_lines_of_meters_or_of_gauges_are_drawn_together() {
        let part = |c, foot, beside| Part {
            placed: Placed {
                beside,
                ..Placed::new(c)
            },
            place: 0,
            at: 0,
            rows: Vec::new(),
            foot,
            said: None,
        };
        use Component as C;
        let runs = runs(vec![
            part(C::Cpu, false, false),
            part(C::Gpu, false, true),
            part(C::Memory, false, false),
            part(C::Session, false, false),
            part(C::Files, false, true),
            part(C::Storage, false, false),
            part(C::Gpu, true, true),
            part(C::Context, true, false),
            part(C::WeekLimit, true, false),
            part(C::Cpu, true, false),
        ]);
        let names: Vec<Vec<Vec<&str>>> = runs
            .iter()
            .map(|r| {
                r.iter()
                    .map(|l| l.iter().map(|p| p.placed.component.name()).collect())
                    .collect()
            })
            .collect();
        assert_eq!(
            names,
            [
                vec![vec!["cpu", "gpu"], vec!["memory"]],
                vec![vec!["session", "files"]],
                vec![vec!["storage"]],
                vec![vec!["gpu"]],
                vec![vec!["context"], vec!["week-limit"]],
                vec![vec!["cpu"]],
            ]
        );
    }

    #[test]
    fn the_account_s_usage_is_asked_only_while_one_of_its_limits_is_in_sight() {
        let mut details = of_window();
        details.shown.usage = Some(tsumugi_protocol::Account {
            agent: tsumugi_model::Agent::Claude,
            home: None,
        });
        let mut layout = DetailsLayout::default();
        let mut only = |components: &[Component]| {
            let mut s = Surface::session();
            s.foot = components.iter().copied().map(Placed::new).collect();
            layout.set(Subject::Session, s);
            let settings = details.shown.settings.clone();
            follow_settings(&mut details, true, &settings, &layout);
            sight(&details).usage.is_some()
        };
        assert!(!only(&[Component::Context, Component::Cpu]));
        assert!(only(&[Component::WeekLimit]));

        details.shown.usage_limits = ShownLimits {
            session: true,
            week: false,
            models: false,
        };
        let mut only_filtered = |components: &[Component]| {
            let mut s = Surface::session();
            s.foot = components.iter().copied().map(Placed::new).collect();
            layout.set(Subject::Session, s);
            let settings = details.shown.settings.clone();
            follow_settings(&mut details, true, &settings, &layout);
            sight(&details).usage.is_some()
        };
        assert!(!only_filtered(&[
            Component::WeekLimit,
            Component::ModelLimits
        ]));
        assert!(only_filtered(&[Component::SessionLimit]));
    }

    #[test]
    fn the_machine_s_meters_sampled_are_those_its_components_in_sight_name_together() {
        let run = laid_out(
            "[panel.session]\n\
             foot = [\"memory\"]\n\
             [[panel.session.tabs]]\ntitle = \"M\"\n\
             components = [\"cpu\"]\n\
             [[panel.session.tabs]]\ntitle = \"N\"\n\
             components = [\"storage\"]\n",
        );
        let system = watched(&run).last().and_then(|s| s.system);
        assert_eq!(
            system,
            Some(UsageSettings {
                cpu: true,
                memory: true,
                ..UsageSettings::NONE
            })
        );
    }

    #[test]
    fn showing_a_component_shows_the_tab_shown_when_it_holds_it_or_else_the_first_that_does() {
        let run = scenario()
            .send(shown(Some("a"), Some("/w")))
            .send(Msg::DetailsShowComponent(Component::Changes));
        assert_eq!(run.state().details.drill.tab(), CHANGES);
        let laid = laid_out(
            "[[panel.session.tabs]]\ntitle = \"A\"\ncomponents = [\"files\"]\n\
             [[panel.session.tabs]]\ntitle = \"B\"\ncomponents = [\"changes\"]\n\
             [[panel.session.tabs]]\ntitle = \"C\"\ncomponents = [\"changes\", \"log\"]\n",
        );
        let first = laid.send(Msg::DetailsShowComponent(Component::Changes));
        assert_eq!(first.state().details.drill.tab(), 1);
        let kept = first
            .send(Msg::DetailsTab(2))
            .send(Msg::DetailsShowComponent(Component::Changes));
        assert_eq!(kept.state().details.drill.tab(), 2);
        let none = kept.send(Msg::DetailsShowComponent(Component::Timeline));
        assert_eq!(none.state().details.drill.tab(), 2);
    }

    #[test]
    fn a_tab_the_layout_does_not_have_is_not_shown_and_one_it_no_longer_has_gives_way_to_its_last()
    {
        let run = scenario()
            .send(shown(Some("a"), Some("/w")))
            .send(Msg::DetailsTab(TIMELINE));
        assert_eq!(run.state().details.drill.tab(), TIMELINE);
        assert_eq!(
            run.send(Msg::DetailsTab(8)).state().details.drill.tab(),
            TIMELINE
        );
        let mut details = of_window();
        let last = Surface::session().tabs.len() - 1;
        show_tab(&mut details, last);
        let mut layout = DetailsLayout::default();
        let mut two = Surface::session();
        two.tabs.truncate(2);
        layout.set(Subject::Session, two);
        let settings = details.shown.settings.clone();
        follow_settings(&mut details, true, &settings, &layout);
        assert_eq!(details.drill.tab(), 1);
    }

    #[test]
    fn with_no_worktree_and_no_session_in_the_middle_the_panel_describes_the_environment() {
        let start = scenario();
        assert_eq!(start.state().details.shown.subject(), Subject::Environment);
        let at_log = start
            .send(shown(Some("a"), Some("/w")))
            .send(Msg::DetailsTab(LOG));
        assert_eq!(at_log.state().details.shown.subject(), Subject::Session);
        // With every window closed the middle stays at its worktree, which is
        // still described where it was left.
        let closed = at_log.send(shown(None, Some("/w")));
        assert_eq!(closed.state().details.shown.subject(), Subject::Session);
        assert_eq!(
            closed.state().details.shown.worktree,
            Some(PathBuf::from("/w"))
        );
        assert_eq!(closed.state().details.drill.tab(), LOG);
    }

    #[test]
    fn each_thing_the_panel_describes_comes_back_to_the_tab_it_was_left_on() {
        let mut details = of_window();
        show_tab(&mut details, AGENTS);
        let pull = Item::GitHubItem(
            here(),
            "/r".into(),
            tsumugi_model::github::Listing::Pulls,
            1,
        );
        follow_selected(&mut details, Some(&pull));
        assert_eq!(details.shown.subject(), Subject::Github);
        assert_eq!(details.drill.tab(), 0);
        follow_selected(&mut details, Some(&Item::Session(here(), "a".into())));
        assert_eq!(details.shown.subject(), Subject::Session);
        assert_eq!(details.drill.tab(), AGENTS);
    }
    #[test]
    fn the_pull_request_of_the_branch_shown_is_the_one_open_for_it() {
        let pull = |number: u64, head: &str| tsumugi_model::github::Item {
            number,
            pull: Some(tsumugi_model::github::Pull {
                head: head.into(),
                base: "trunk".into(),
                head_sha: String::new(),
                additions: 0,
                deletions: 0,
                changed_files: 0,
                review: None,
                requested: Vec::new(),
                checks: Default::default(),
            }),
            ..Default::default()
        };
        let mut repository = tsumugi_model::github::Repository::new("o/r");
        repository.pulls = Some(Ok(vec![pull(3, "other"), pull(7, "main")]));
        let run = scenario()
            .event(snapshot().listed(listed().session(session("a").cwd("/r"))))
            .event(patch(2).change(tsumugi_protocol::TreeChange::GitHub {
                repository: "/r".into(),
                github: Some(Box::new(repository)),
            }))
            .send(shown(Some("a"), Some("/r")));
        let work = run.state().hosts.own().work.as_ref();
        assert_eq!(
            branch_pull(&run.state().details, work),
            Some(("/r".into(), 7))
        );
        let elsewhere = run.send(shown(Some("b"), Some("/v")));
        let work = elsewhere.state().hosts.own().work.as_ref();
        assert_eq!(branch_pull(&elsewhere.state().details, work), None);
    }
    #[test]
    fn the_pull_requests_of_the_repository_shown_are_read_while_github_is_in_sight() {
        let reads = |panel: &str| {
            let run = scenario()
                .event(crate::config::testing::configured(panel))
                .event(snapshot().listed(listed().session(session("a").cwd("/r"))))
                .send(shown(Some("a"), Some("/r")));
            watched(&run).last().map(|s| s.tree.github.clone())
        };
        let pulls = std::collections::BTreeSet::from([(
            PathBuf::from("/r"),
            tsumugi_model::github::Listing::Pulls,
        )]);
        assert_eq!(
            reads("[[panel.session.tabs]]\ntitle = \"PR\"\ncomponents = [\"github\"]\n"),
            Some(pulls.clone())
        );
        assert_eq!(
            reads("[[panel.session.tabs]]\ntitle = \"C\"\ncomponents = [\"github-checks\"]\n"),
            Some(pulls.clone()),
            "any component of the branch's pull request reads them"
        );
        assert_eq!(
            reads("[[panel.session.tabs]]\ntitle = \"F\"\ncomponents = [\"files\"]\n"),
            Some(Default::default())
        );
    }
    #[test]
    fn the_prompts_sent_open_whole_and_copy_their_text() {
        let prompt = |turn: u64, text: &str| tsumugi_model::links::Prompt {
            turn,
            text: text.into(),
            at_ms: None,
        };
        let links = Links {
            prompts: vec![
                prompt(2, "add a test\nfor the login"),
                prompt(1, "fix the login"),
            ],
            ..Default::default()
        };
        let run = scenario()
            .event(crate::config::testing::configured(
                "[[panel.session.tabs]]\ntitle = \"P\"\ncomponents = [\"prompts\"]\n",
            ))
            .event(work(read("a", with_links(links))))
            .send(shown(Some("a"), None));
        let Some(Listing::Entries(entries)) = entries_of(&run) else {
            panic!("rows listed");
        };
        let summaries: Vec<&str> = entries
            .iter()
            .filter_map(|e| match e {
                Entry::Prompt(p) => Some(p.summary()),
                _ => None,
            })
            .collect();
        assert_eq!(summaries, ["add a test", "fix the login"]);
        let opened = run.send(Msg::DetailsKey(Key::Open));
        let work = opened.state().hosts.own_work();
        assert_eq!(
            opened_prompt(&opened.state().details, work).map(|p| p.turn),
            Some(2)
        );
        let back = opened
            .send(Msg::DetailsBack)
            .send(Msg::DetailsKey(Key::Down));
        let copied = back.send(Msg::DetailsKey(Key::Copy));
        assert!(copied.effects().iter().any(|e| matches!(
            e,
            Effect::Copy { text, .. } if text == "fix the login"
        )));
    }

    /// The Changes tab of `/w`, listing files git says have these statuses.
    fn changing(files: &[(&str, &str)]) -> Scenario {
        let listed = files
            .iter()
            .map(|(status, path)| tsumugi_model::repository::Change {
                status: (*status).into(),
                path: (*path).into(),
                from: None,
            })
            .collect();
        scenario()
            .event(work(DetailsWork::default()))
            .send_all([shown(Some("a"), Some("/w")), Msg::DetailsTab(CHANGES)])
            .event(patch(2).change(DetailsChange::Repository {
                worktree: "/w".into(),
                read: RepositoryRead {
                    spot: Spot::Files(Rev::WorkingCopy),
                    listing: Ok(Read::Files(listed)),
                    revision: None,
                },
            }))
    }

    fn change_of(status: &str, path: &str) -> tsumugi_model::repository::Change {
        tsumugi_model::repository::Change {
            status: status.into(),
            path: path.into(),
            from: None,
        }
    }

    fn git_effects(run: &Scenario) -> Vec<Effect> {
        run.last_effects()
            .iter()
            .filter(|e| matches!(e, Effect::Git { .. }))
            .cloned()
            .collect()
    }

    fn git(op: tsumugi_protocol::GitOp) -> Effect {
        Effect::Git {
            environment: here(),
            worktree: "/w".into(),
            op,
            prompt: false,
        }
    }

    #[test]
    fn s_stages_what_is_not_staged_and_unstages_what_is_only_staged() {
        use tsumugi_protocol::GitOp;
        for (status, stages) in [
            (" M", true),
            ("??", true),
            (" D", true),
            ("MM", true),
            ("UU", true),
            ("M ", false),
            ("A ", false),
            ("D ", false),
        ] {
            let run = changing(&[(status, "a b.rs")]).send(Msg::DetailsKey(Key::Stage));
            let changes = vec![change_of(status, "a b.rs")];
            let op = if stages {
                GitOp::Stage { changes }
            } else {
                GitOp::Unstage { changes }
            };
            assert_eq!(git_effects(&run), [git(op)], "{status:?}");
        }
    }

    #[test]
    fn s_works_on_the_row_the_cursor_is_on() {
        use tsumugi_protocol::GitOp;
        let run = changing(&[(" M", "a.rs"), ("M ", "b.rs")])
            .send(Msg::DetailsKey(Key::Down))
            .send(Msg::DetailsKey(Key::Stage));
        assert_eq!(
            git_effects(&run),
            [git(GitOp::Unstage {
                changes: vec![change_of("M ", "b.rs")]
            })]
        );
    }

    #[test]
    fn capital_s_stages_everything_and_nothing_is_staged_where_no_change_is_selected() {
        use tsumugi_protocol::GitOp;
        let run = changing(&[(" M", "a.rs")]).send(Msg::DetailsKey(Key::StageAll));
        assert_eq!(git_effects(&run), [git(GitOp::StageAll)]);
        let nothing = changing(&[])
            .send(Msg::DetailsKey(Key::Stage))
            .send(Msg::DetailsKey(Key::Discard));
        assert_eq!(git_effects(&nothing), []);
        assert_eq!(nothing.state().overlays.confirm, None);
        let overview = scenario()
            .event(work(DetailsWork::default()))
            .send(shown(Some("a"), Some("/w")))
            .send(Msg::DetailsKey(Key::Stage));
        assert_eq!(git_effects(&overview), []);
    }

    #[test]
    fn discarding_is_asked_first_and_only_a_yes_discards() {
        use tsumugi_protocol::GitOp;
        let asked = changing(&[("MM", "a.rs")]).send(Msg::DetailsKey(Key::Discard));
        assert_eq!(git_effects(&asked), []);
        assert!(matches!(
            asked.state().overlays.confirm,
            Some(crate::overlay::confirm::Ask::DiscardChanges { .. })
        ));
        let yes = asked.send(Msg::ConfirmAnswer(true));
        assert_eq!(
            git_effects(&yes),
            [git(GitOp::Discard {
                changes: vec![change_of("MM", "a.rs")]
            })]
        );
        let no = changing(&[("MM", "a.rs")])
            .send(Msg::DetailsKey(Key::Discard))
            .send(Msg::ConfirmAnswer(false));
        assert_eq!(git_effects(&no), []);
    }

    #[test]
    fn a_file_in_conflict_cannot_be_discarded_and_says_so_without_asking() {
        let run = changing(&[("UU", "a.rs")]).send(Msg::DetailsKey(Key::Discard));
        assert_eq!(run.state().overlays.confirm, None);
        assert!(
            run.last_effects()
                .iter()
                .any(|e| matches!(e, Effect::Notice(text) if text.contains("in conflict")))
        );
    }

    #[test]
    fn p_pulls_and_capital_p_pushes_without_asking() {
        use tsumugi_protocol::GitOp;
        let pulled = changing(&[]).send(Msg::DetailsKey(Key::Pull));
        assert_eq!(git_effects(&pulled), [git(GitOp::Pull)]);
        let pushed = changing(&[]).send(Msg::DetailsKey(Key::Push));
        assert_eq!(git_effects(&pushed), [git(GitOp::Push { lease: false })]);
    }

    #[test]
    fn a_force_push_is_asked_first_and_pushes_with_the_lease() {
        use tsumugi_protocol::GitOp;
        let asked = changing(&[]).send(Msg::DetailsKey(Key::ForcePush));
        assert_eq!(git_effects(&asked), []);
        assert!(matches!(
            asked.state().overlays.confirm,
            Some(crate::overlay::confirm::Ask::ForcePush { .. })
        ));
        let yes = asked.send(Msg::ConfirmAnswer(true));
        assert_eq!(git_effects(&yes), [git(GitOp::Push { lease: true })]);
        let no = changing(&[])
            .send(Msg::DetailsKey(Key::ForcePush))
            .send(Msg::ConfirmAnswer(false));
        assert_eq!(git_effects(&no), []);
    }

    /// The prompt's text taken, written for the session shown.
    fn taken(text: &str) -> Msg {
        Msg::PromptTaken(Box::new(crate::prompt::send::Taken {
            tab: Some(Tab::Session(here(), "a".into())),
            text: text.into(),
            ..Default::default()
        }))
    }

    #[test]
    fn c_gives_the_prompt_the_keys_and_what_is_sent_from_it_is_committed() {
        use crate::content::Area;
        use tsumugi_protocol::GitOp;
        let writing = changing(&[("M ", "a.rs")]).send(Msg::DetailsKey(Key::Commit));
        assert_eq!(writing.state().content.focus, Area::Prompt);
        assert!(writing.state().prompt.committing.is_some());
        let sent = writing.send(Msg::PromptSend).send(taken("fix: a\n\nwhy"));
        assert_eq!(
            git_effects(&sent),
            [Effect::Git {
                environment: here(),
                worktree: "/w".into(),
                op: GitOp::Commit {
                    message: "fix: a\n\nwhy".into(),
                    amend: false,
                },
                prompt: true,
            }]
        );
        let done = sent.send(Msg::PromptWent(true));
        assert!(done.last_effects().contains(&Effect::PromptSent));
        assert!(done.state().prompt.committing.is_none());
    }

    #[test]
    fn a_commit_that_failed_puts_the_message_back_and_stays_a_commit() {
        let failed = changing(&[("M ", "a.rs")])
            .send(Msg::DetailsKey(Key::Commit))
            .send(Msg::PromptSend)
            .send(taken("fix: a"))
            .send(Msg::PromptWent(false));
        assert!(failed.last_effects().iter().any(|e| matches!(
            e,
            Effect::PromptRestore { text, .. } if text == "fix: a"
        )));
        assert!(failed.state().prompt.committing.is_some());
    }

    #[test]
    fn leaving_the_prompt_gives_up_the_commit() {
        let left = changing(&[("M ", "a.rs")])
            .send(Msg::DetailsKey(Key::Commit))
            .send(Msg::Focus(crate::content::Area::Console));
        assert!(left.state().prompt.committing.is_none());
    }

    #[test]
    fn an_amend_is_asked_first_and_then_starts_from_the_last_message() {
        use tsumugi_protocol::GitOp;
        let files = RepositoryRead {
            spot: Spot::Files(Rev::WorkingCopy),
            listing: Ok(Read::Files(Vec::new())),
            revision: Some(tsumugi_model::repository::Revision {
                id: "x-full".into(),
                short: "x".into(),
                description: "core: keep it\n\nWhy.".into(),
            }),
        };
        let asked = changing(&[])
            .event(patch(3).change(DetailsChange::Repository {
                worktree: "/w".into(),
                read: files,
            }))
            .send(Msg::DetailsKey(Key::Amend));
        assert!(asked.state().prompt.committing.is_none());
        assert!(matches!(
            asked.state().overlays.confirm,
            Some(crate::overlay::confirm::Ask::AmendCommit { .. })
        ));
        let yes = asked.send(Msg::ConfirmAnswer(true));
        assert!(yes.last_effects().iter().any(|e| matches!(
            e,
            Effect::PromptRestore { text, .. } if text == "core: keep it\n\nWhy."
        )));
        let sent = yes
            .send(Msg::PromptSend)
            .send(taken("core: keep it, better"));
        assert_eq!(
            git_effects(&sent),
            [Effect::Git {
                environment: here(),
                worktree: "/w".into(),
                op: GitOp::Commit {
                    message: "core: keep it, better".into(),
                    amend: true,
                },
                prompt: true,
            }]
        );
    }

    /// `changing` with the last commit's message read as `description`.
    fn committed(description: &str) -> Scenario {
        changing(&[]).event(patch(3).change(DetailsChange::Repository {
            worktree: "/w".into(),
            read: RepositoryRead {
                spot: Spot::Files(Rev::WorkingCopy),
                listing: Ok(Read::Files(Vec::new())),
                revision: Some(tsumugi_model::repository::Revision {
                    id: "x-full".into(),
                    short: "x".into(),
                    description: description.into(),
                }),
            },
        }))
    }

    fn pull_op(base: Option<&str>, title: &str, body: &str, draft: bool) -> Effect {
        Effect::Git {
            environment: here(),
            worktree: "/w".into(),
            op: tsumugi_protocol::GitOp::CreatePull {
                base: base.map(Into::into),
                title: title.into(),
                body: body.into(),
                draft,
            },
            prompt: true,
        }
    }

    #[test]
    fn r_gives_the_prompt_the_keys_starting_from_the_last_commit_under_headers() {
        use crate::content::Area;
        let writing = committed("core: keep it\n\nWhy.").send(Msg::DetailsKey(Key::CreatePull));
        assert_eq!(writing.state().content.focus, Area::Prompt);
        assert!(writing.state().prompt.pulling.is_some());
        assert!(writing.last_effects().iter().any(|e| matches!(
            e,
            Effect::PromptRestore { text, .. }
                if text == "Base: \nDraft: no\n\ncore: keep it\n\nWhy."
        )));
        assert_eq!(git_effects(&writing), []);
    }

    #[test]
    fn what_is_sent_from_the_prompt_opens_a_pull_request_as_written() {
        let sent = committed("a")
            .send(Msg::DetailsKey(Key::CreatePull))
            .send(Msg::PromptSend)
            .send(taken("Base: develop\nDraft: yes\n\ncore: keep it\n\nWhy."));
        assert_eq!(
            git_effects(&sent),
            [pull_op(Some("develop"), "core: keep it", "Why.", true)]
        );
    }

    #[test]
    fn a_pull_request_that_failed_puts_the_text_back_and_stays_a_pull_request() {
        let failed = committed("a")
            .send(Msg::DetailsKey(Key::CreatePull))
            .send(Msg::PromptSend)
            .send(taken("t\n\nb"))
            .send(Msg::PromptWent(false));
        assert!(failed.last_effects().iter().any(|e| matches!(
            e,
            Effect::PromptRestore { text, .. } if text == "t\n\nb"
        )));
        assert!(failed.state().prompt.pulling.is_some());
    }

    #[test]
    fn a_pull_request_that_was_opened_is_shown_in_its_tab_and_ends_the_writing() {
        let done = committed("a")
            .send(Msg::DetailsKey(Key::CreatePull))
            .send(Msg::PromptSend)
            .send(taken("t"))
            .send(Msg::PromptWent(true))
            .send(Msg::PullCreated {
                environment: here(),
                worktree: "/w".into(),
                number: 12,
            });
        assert!(done.state().prompt.pulling.is_none());
        assert!(matches!(
            done.state().content.active(),
            Some(Tab::GitHub { number: 12, .. })
        ));
    }

    #[test]
    fn a_title_that_is_missing_sends_nothing_and_keeps_what_was_written() {
        let refused = committed("a")
            .send(Msg::DetailsKey(Key::CreatePull))
            .send(Msg::PromptSend)
            .send(taken("Base: main\nDraft: no\n\n"));
        assert_eq!(git_effects(&refused), []);
        assert!(refused.last_effects().iter().any(|e| matches!(
            e,
            Effect::PromptRestore { text, .. } if text.starts_with("Base: main")
        )));
        assert!(refused.state().prompt.pulling.is_some());
        assert!(refused.state().prompt.sending.is_none());
    }

    #[test]
    fn leaving_the_prompt_gives_up_the_pull_request_without_sending_anything() {
        let left = committed("a")
            .send(Msg::DetailsKey(Key::CreatePull))
            .send(Msg::Focus(crate::content::Area::Console));
        assert!(left.state().prompt.pulling.is_none());
        assert_eq!(git_effects(&left), []);
    }

    #[test]
    fn a_branch_with_a_pull_request_open_says_so_instead_of_writing_another() {
        let mut repository = tsumugi_model::github::Repository::new("o/r");
        repository.pulls = Some(Ok(vec![tsumugi_model::github::Item {
            number: 7,
            pull: Some(tsumugi_model::github::Pull {
                head: "main".into(),
                base: "trunk".into(),
                head_sha: String::new(),
                additions: 0,
                deletions: 0,
                changed_files: 0,
                review: None,
                requested: Vec::new(),
                checks: Default::default(),
            }),
            ..Default::default()
        }]));
        let run = scenario()
            .event(snapshot().listed(listed().session(session("a").cwd("/r"))))
            .event(patch(2).change(tsumugi_protocol::TreeChange::GitHub {
                repository: "/r".into(),
                github: Some(Box::new(repository)),
            }))
            .send(shown(Some("a"), Some("/r")))
            .send(Msg::DetailsKey(Key::CreatePull));
        assert!(run.state().prompt.pulling.is_none());
        assert!(run.last_effects().iter().any(|e| matches!(
            e,
            Effect::Notice(text) if text.contains("#7")
        )));
    }

    fn generating(run: &Scenario) -> Vec<Effect> {
        run.last_effects()
            .iter()
            .filter(|e| matches!(e, Effect::GenerateText { .. }))
            .cloned()
            .collect()
    }

    fn with_recipes(text: &str) -> impl FnOnce(&mut crate::state::ViewState) + '_ {
        move |state| state.config.settings = crate::settings::Settings::parse(text).unwrap()
    }

    fn written(run: &Scenario) -> Option<String> {
        run.last_effects().iter().find_map(|e| match e {
            Effect::PromptRestore { text, .. } => Some(text.clone()),
            _ => None,
        })
    }

    #[test]
    fn m_asks_the_recipe_s_agent_for_the_commit_message_and_commits_nothing() {
        use tsumugi_model::AiAction;
        let asked = changing(&[("M ", "a.rs")]).send(Msg::DetailsKey(Key::GenerateCommit));
        assert_eq!(
            generating(&asked),
            [Effect::GenerateText {
                environment: here(),
                worktree: "/w".into(),
                action: AiAction::CommitMessage,
                profile: None,
                args: Vec::new(),
                template: "{basePrompt}".into(),
            }]
        );
        assert_eq!(git_effects(&asked), []);
        assert!(asked.state().prompt.committing.is_none());
        // One press at a time: the agent is still writing.
        let again = asked.send(Msg::DetailsKey(Key::GenerateCommit));
        assert_eq!(generating(&again), []);
    }

    #[test]
    fn a_commit_message_is_not_asked_for_when_nothing_is_staged() {
        let asked =
            changing(&[(" M", "a.rs"), ("??", "b.rs")]).send(Msg::DetailsKey(Key::GenerateCommit));
        assert_eq!(generating(&asked), []);
        assert!(
            asked
                .last_effects()
                .iter()
                .any(|e| matches!(e, Effect::Notice(text) if text.contains("Nothing is staged")))
        );
    }

    #[test]
    fn the_repository_s_recipe_decides_the_agent_arguments_and_template_asked_with() {
        let settings = "[ai_actions.commit_message]\nprofile = 'codex'\nargs = '--model x'\n\
             template = 'Be brief. {basePrompt}'\n\
             [[ai_actions.repositories]]\npath = '/w'\naction = 'commit_message'\n\
             template = 'Japanese. {basePrompt}'\n";
        let asked = changing(&[("M ", "a.rs")])
            .with_state(with_recipes(settings))
            .send(Msg::DetailsKey(Key::GenerateCommit));
        assert!(matches!(
            generating(&asked).as_slice(),
            [Effect::GenerateText { profile: Some(p), args, template, .. }]
                if p.as_str() == "codex"
                    && args == &["--model".to_string(), "x".to_string()]
                    && template == "Japanese. {basePrompt}"
        ));
        let undefined = changing(&[("M ", "a.rs")])
            .with_state(with_recipes(
                "[ai_actions.commit_message]\nprofile = 'nope'\n",
            ))
            .send(Msg::DetailsKey(Key::GenerateCommit));
        assert_eq!(generating(&undefined), []);
        assert!(
            undefined
                .last_effects()
                .iter()
                .any(|e| matches!(e, Effect::Notice(text) if text.contains("`nope`")))
        );
    }

    #[test]
    fn what_the_agent_wrote_waits_in_the_prompt_until_the_user_sends_it() {
        use tsumugi_model::AiAction;
        use tsumugi_protocol::GitOp;
        let wrote = |text: &str| Msg::GeneratedText {
            environment: here(),
            worktree: "/w".into(),
            action: AiAction::CommitMessage,
            result: Ok(text.into()),
        };
        let run = changing(&[("M ", "a.rs")])
            .send(Msg::DetailsKey(Key::GenerateCommit))
            .send(wrote("core: add a\n\nWhy."));
        assert_eq!(written(&run).as_deref(), Some("core: add a\n\nWhy."));
        assert!(run.state().prompt.committing.is_some());
        assert_eq!(git_effects(&run), []);
        assert!(!run.state().ai.is_writing());
        // Only sending it from the prompt commits, with what the user left there.
        let sent = run.send(Msg::PromptSend).send(taken("core: add a, edited"));
        assert_eq!(
            git_effects(&sent),
            [Effect::Git {
                environment: here(),
                worktree: "/w".into(),
                op: GitOp::Commit {
                    message: "core: add a, edited".into(),
                    amend: false,
                },
                prompt: true,
            }]
        );
    }

    #[test]
    fn an_agent_that_failed_writes_nothing_and_says_why() {
        use tsumugi_model::AiAction;
        let run = changing(&[("M ", "a.rs")])
            .send(Msg::DetailsKey(Key::GenerateCommit))
            .send(Msg::GeneratedText {
                environment: here(),
                worktree: "/w".into(),
                action: AiAction::CommitMessage,
                result: Err("codex ended with status 1: not logged in".into()),
            });
        assert!(written(&run).is_none());
        assert!(run.state().prompt.committing.is_none());
        assert!(
            run.last_effects()
                .iter()
                .any(|e| matches!(e, Effect::Notice(text) if text.contains("not logged in")))
        );
        assert!(!run.state().ai.is_writing());
    }

    #[test]
    fn a_asks_for_the_pull_request_and_puts_it_under_the_headers_to_read() {
        use tsumugi_model::AiAction;
        let asked = committed("core: x").send(Msg::DetailsKey(Key::DraftPull));
        assert!(matches!(
            generating(&asked).as_slice(),
            [Effect::GenerateText {
                action: AiAction::PullRequest,
                ..
            }]
        ));
        assert_eq!(git_effects(&asked), []);
        let run = asked.send(Msg::GeneratedText {
            environment: here(),
            worktree: "/w".into(),
            action: AiAction::PullRequest,
            result: Ok("core: add x\n\nProblem.".into()),
        });
        assert_eq!(
            written(&run).as_deref(),
            Some("Base: \nDraft: no\n\ncore: add x\n\nProblem.")
        );
        assert!(run.state().prompt.pulling.is_some());
        assert_eq!(git_effects(&run), []);
    }

    #[test]
    fn h_without_a_refused_commit_says_there_is_nothing_to_fix() {
        let run = changing(&[("M ", "a.rs")]).send(Msg::DetailsKey(Key::FixCommit));
        assert!(
            run.last_effects().iter().any(
                |e| matches!(e, Effect::Notice(text) if text.contains("No commit was refused"))
            )
        );
        assert_eq!(written(&run), None);
    }

    #[test]
    fn a_refused_commit_is_fixed_in_a_draft_the_user_sends_and_never_by_bypassing_the_hook() {
        let refused = changing(&[("M ", "a.rs"), (" M", "other.rs")])
            .send(Msg::CommitRefused {
                environment: here(),
                worktree: "/w".into(),
                message: "core: add a".into(),
                output: "eslint: a.rs:1 no-unused".into(),
            })
            .with_state(with_recipes(
                "[ai_actions.fix_commit_failure]\nprofile = 'pi'\n",
            ))
            .send(Msg::DetailsKey(Key::FixCommit));
        let text = written(&refused).expect("no prompt was written");
        assert!(text.contains("eslint: a.rs:1 no-unused"), "{text}");
        assert!(text.contains("\"core: add a\""), "{text}");
        assert!(
            text.contains("\"a.rs\"") && !text.contains("other.rs"),
            "{text}"
        );
        assert!(
            text.contains("Do not bypass hooks with --no-verify"),
            "{text}"
        );
        assert!(text.contains("Do not commit, push"), "{text}");
        assert_eq!(git_effects(&refused), []);
        // The session is of the recipe's profile, and starts only once sent.
        let draft = refused.state().content.active().cloned().unwrap();
        assert!(matches!(draft, Tab::Draft { .. }));
        assert_eq!(
            refused
                .state()
                .content
                .drafts
                .options
                .get(&draft)
                .and_then(|o| o.profile.as_ref())
                .map(|p| p.as_str()),
            Some("pi")
        );
    }

    #[test]
    fn a_commit_that_went_through_forgets_the_refusal() {
        let run = changing(&[("M ", "a.rs")])
            .send(Msg::CommitRefused {
                environment: here(),
                worktree: "/w".into(),
                message: "m".into(),
                output: "x".into(),
            })
            .send(Msg::CommitMade {
                environment: here(),
                worktree: "/w".into(),
            })
            .send(Msg::DetailsKey(Key::FixCommit));
        assert_eq!(written(&run), None);
    }

    /// The Changes tab of `/w` once the host read where the branch stands.
    fn branching(
        files: &[(&str, &str)],
        operation: Option<tsumugi_model::repository::Operation>,
        compared: Vec<tsumugi_model::repository::Change>,
    ) -> Scenario {
        use tsumugi_model::repository::{Branch, Compared as Status, Comparison, Head};
        let branch = Branch {
            head: Head::Branch("feature".into()),
            operation,
            chosen: None,
            comparison: Comparison {
                status: Status::Ready,
                base: Some("origin/main".into()),
                merge_base: Some("abc123".into()),
                ahead: 2,
                behind: 1,
                added: 7,
                removed: 3,
                files: compared,
            },
        };
        changing(files).event(patch(3).change(DetailsChange::Repository {
            worktree: "/w".into(),
            read: RepositoryRead {
                spot: Spot::Branch,
                listing: Ok(Read::Branch(Box::new(branch))),
                revision: None,
            },
        }))
    }

    fn rows(run: &Scenario) -> Vec<Entry> {
        match entries_of(run) {
            Some(Listing::Entries(rows)) => rows,
            other => panic!("no rows: {other:?}"),
        }
    }

    #[test]
    fn the_changes_say_how_the_branch_stands_and_list_what_it_committed_apart() {
        let run = branching(
            &[(" M", "a.rs")],
            None,
            vec![change_of("A", "new.rs"), change_of("M", "a.rs")],
        );
        let rows = rows(&run);
        let Some(Entry::Branch(card)) = rows.first() else {
            panic!("no branch row first: {rows:?}");
        };
        assert_eq!(
            (card.head.as_str(), card.base.as_deref()),
            ("feature", Some("origin/main"))
        );
        assert_eq!((card.ahead, card.behind), (2, 1));
        assert_eq!((card.added, card.removed), (7, 3));
        assert!(card.note.is_none());
        assert!(!rows.iter().any(|e| matches!(e, Entry::Operation(_))));
        let committed: Vec<_> = rows
            .iter()
            .filter_map(|e| match e {
                Entry::Compared(c) => Some((c.since.as_str(), c.change.path.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(committed, [("abc123", "new.rs"), ("abc123", "a.rs")]);
        // The file the working copy and the branch both change has two rows.
        let keys: Vec<&str> = rows.iter().map(Entry::key).collect();
        assert_eq!(
            keys.iter().filter(|k| k.ends_with("a.rs")).count(),
            2,
            "{keys:?}"
        );
        assert!(
            rows.iter().any(|e| matches!(
                e,
                Entry::Heading {
                    group: Group::Branch,
                    count: 2,
                    ..
                }
            )),
            "{rows:?}"
        );
    }

    #[test]
    fn a_branch_that_could_not_be_compared_says_why_and_lists_nothing_committed() {
        use tsumugi_model::repository::{Branch, Compared as Status, Comparison, Head};
        let branch = Branch {
            head: Head::Detached("abc1234".into()),
            operation: None,
            chosen: None,
            comparison: Comparison {
                status: Status::Unrelated(
                    "this branch and origin/main share no commit in this shallow clone".into(),
                ),
                base: Some("origin/main".into()),
                merge_base: None,
                ahead: 0,
                behind: 0,
                added: 0,
                removed: 0,
                files: Vec::new(),
            },
        };
        let card = BranchCard::of(&branch);
        assert!(card.detached);
        assert_eq!(card.head, "detached at abc1234");
        assert!(card.note.as_deref().unwrap().contains("shallow"));
    }

    #[test]
    fn an_unfinished_operation_shows_how_many_files_wait_on_it() {
        use tsumugi_model::repository::Operation;
        let run = branching(
            &[("UU", "a.rs"), ("UU", "b.rs"), ("M ", "c.rs")],
            Some(Operation::Merge),
            Vec::new(),
        );
        let rows = rows(&run);
        assert!(rows.iter().any(|e| matches!(
            e,
            Entry::Operation(OperationCard {
                operation: Operation::Merge,
                conflicts: 2
            })
        )));
        // With nothing committed on the branch, no group is made of it.
        assert!(!rows.iter().any(|e| matches!(e, Entry::Compared(_))));
    }

    #[test]
    fn a_file_the_branch_committed_opens_its_diff_since_the_merge_base() {
        let run = branching(&[], None, vec![change_of("A", "new.rs")]);
        let at = rows(&run)
            .iter()
            .position(|e| matches!(e, Entry::Compared(_)))
            .unwrap();
        let opened = run.send(Msg::DetailsClick(at));
        assert_eq!(
            opened.state().details.drill.spot(),
            Some(Spot::Diff(
                Rev::Branch("abc123".into()),
                change_of("A", "new.rs")
            ))
        );
    }

    #[test]
    fn continuing_asks_the_work_host_at_once_and_aborting_asks_the_user_first() {
        use tsumugi_model::repository::Operation;
        use tsumugi_protocol::GitOp;
        let run = branching(&[("UU", "a.rs")], Some(Operation::Rebase), Vec::new());
        let resumed = run.send(Msg::DetailsKey(Key::Resume));
        assert_eq!(git_effects(&resumed), [git(GitOp::Resume)]);
        let asked = resumed.send(Msg::DetailsKey(Key::Abort));
        assert_eq!(git_effects(&asked), []);
        assert!(matches!(
            asked.state().overlays.confirm,
            Some(crate::overlay::confirm::Ask::AbortOperation {
                operation: Operation::Rebase,
                ..
            })
        ));
        let yes = asked.send(Msg::ConfirmAnswer(true));
        assert_eq!(git_effects(&yes), [git(GitOp::Abort)]);
        let no = branching(&[], Some(Operation::Merge), Vec::new())
            .send(Msg::DetailsKey(Key::Abort))
            .send(Msg::ConfirmAnswer(false));
        assert_eq!(git_effects(&no), []);
    }

    #[test]
    fn aborting_with_nothing_in_progress_asks_nothing_and_says_so() {
        let run = branching(&[], None, Vec::new()).send(Msg::DetailsKey(Key::Abort));
        assert_eq!(run.state().overlays.confirm, None);
        assert!(
            run.last_effects()
                .iter()
                .any(|e| matches!(e, Effect::Notice(text) if text.contains("in progress")))
        );
    }

    #[test]
    fn resolving_opens_a_draft_that_asks_an_agent_for_the_files_in_conflict() {
        use tsumugi_model::repository::Operation;
        let run = branching(
            &[("UU", "a.rs"), (" M", "fine.rs")],
            Some(Operation::Merge),
            Vec::new(),
        )
        .send(Msg::DetailsKey(Key::Resolve));
        let text = run
            .last_effects()
            .iter()
            .find_map(|e| match e {
                Effect::PromptRestore { text, .. } => Some(text.clone()),
                _ => None,
            })
            .expect("no prompt was written");
        assert!(
            text.contains("\"a.rs\" (Both modified)") && !text.contains("fine.rs"),
            "{text}"
        );
        assert!(text.contains("Do not push"), "{text}");
        assert!(text.contains("git merge --continue"), "{text}");
        let none = changing(&[(" M", "fine.rs")]).send(Msg::DetailsKey(Key::Resolve));
        assert!(
            none.last_effects().iter().any(
                |e| matches!(e, Effect::Notice(text) if text.contains("No file is in conflict"))
            )
        );
        assert!(
            !none
                .last_effects()
                .iter()
                .any(|e| matches!(e, Effect::PromptRestore { .. }))
        );
    }

    fn diff_opened(run: &Scenario) -> Option<Spot> {
        run.last_effects().iter().find_map(|e| match e {
            Effect::StartDiffEditor {
                spot, line: None, ..
            } => Some(spot.clone()),
            _ => None,
        })
    }

    #[test]
    fn the_diff_opened_is_the_file_selected_else_what_is_not_committed() {
        let selected = changing(&[(" M", "a.rs")]).send(Msg::DetailsKey(Key::Neovim));
        assert_eq!(
            diff_opened(&selected),
            Some(Spot::Diff(Rev::WorkingCopy, change_of(" M", "a.rs")))
        );
        let none = changing(&[]).send(Msg::DetailsKey(Key::Neovim));
        assert_eq!(diff_opened(&none), Some(Spot::Files(Rev::WorkingCopy)));
    }

    #[test]
    fn the_diff_selected_opens_in_a_tab_of_its_own() {
        let run = changing(&[(" M", "a.rs")]).send(Msg::DetailsKey(Key::OpenDiff));
        assert_eq!(
            run.state().content.active(),
            Some(&crate::content::Tab::Diff {
                environment: here(),
                worktree: "/w".into(),
                spot: Box::new(Spot::Diff(Rev::WorkingCopy, change_of(" M", "a.rs"))),
            })
        );
    }

    #[test]
    fn a_commit_selected_in_the_log_opens_as_its_files() {
        let run =
            on_commit(logged(three_commits(), None, true), 1).send(Msg::DetailsKey(Key::Neovim));
        assert_eq!(
            diff_opened(&run),
            Some(Spot::Files(Rev::Commit(full("c2"))))
        );
    }

    #[test]
    fn a_file_in_conflict_opens_in_neovim_as_the_working_copys_diff() {
        let run = changing(&[("UU", "a.rs")]).send(Msg::DetailsKey(Key::Neovim));
        assert!(run.last_effects().iter().any(|e| matches!(
            e,
            Effect::StartDiffEditor {
                spot: Spot::Diff(Rev::WorkingCopy, c), ..
            } if c.path == "a.rs" && c.is_conflicted()
        )));
    }

    #[test]
    fn the_base_is_written_in_the_prompt_and_sending_it_chooses_it() {
        use tsumugi_protocol::GitOp;
        let writing = branching(&[], None, Vec::new())
            .send(Msg::DetailsKey(Key::Base))
            .send(Msg::PromptSend)
            .send(taken("  origin/develop\nignored"));
        assert_eq!(
            git_effects(&writing),
            [Effect::Git {
                environment: here(),
                worktree: "/w".into(),
                op: GitOp::ChooseBase {
                    base: Some("origin/develop".into())
                },
                prompt: true,
            }]
        );
        let emptied = branching(&[], None, Vec::new())
            .send(Msg::DetailsKey(Key::Base))
            .send(Msg::PromptSend)
            .send(taken(""));
        assert!(git_effects(&emptied).iter().any(|e| matches!(
            e,
            Effect::Git {
                op: GitOp::ChooseBase { base: None },
                ..
            }
        )));
    }

    fn commit_of(id: &str, subject: &str, parents: &[&str]) -> tsumugi_model::repository::Commit {
        tsumugi_model::repository::Commit {
            id: format!("{id}{}", "0".repeat(40 - id.len())),
            short: id.into(),
            subject: subject.into(),
            node: format!("{id}{}", "0".repeat(40 - id.len())),
            parents: parents.iter().map(|p| (*p).to_string()).collect(),
            ..Default::default()
        }
    }

    /// The Log tab of the worktree `/r/a` of the repository `/r`, which is
    /// `o/r` on GitHub when `on_github`, listing `commits` with what git
    /// has unfinished in the worktree.
    fn logged(
        commits: Vec<tsumugi_model::repository::Commit>,
        operation: Option<tsumugi_model::repository::Operation>,
        on_github: bool,
    ) -> Scenario {
        use crate::testing::worktree;
        use tsumugi_model::repository::{Branch, Compared as Status, Comparison, Head};
        let branch = Branch {
            head: Head::Branch("a".into()),
            operation,
            chosen: None,
            comparison: Comparison {
                status: Status::Ready,
                base: None,
                merge_base: None,
                ahead: 0,
                behind: 0,
                added: 0,
                removed: 0,
                files: Vec::new(),
            },
        };
        let run = scenario().event(
            snapshot()
                .listed(
                    listed()
                        .session(session("a").cwd("/r/a"))
                        .worktree(worktree("/r", "/r", "main"))
                        .worktree(worktree("/r/a", "/r", "a")),
                )
                .details(DetailsWork::default()),
        );
        let github = on_github.then(|| Box::new(tsumugi_model::github::Repository::new("o/r")));
        run.event(patch(2).change(tsumugi_protocol::TreeChange::GitHub {
            repository: "/r".into(),
            github,
        }))
        .send_all([shown(Some("a"), Some("/r/a")), Msg::DetailsTab(LOG)])
        .event(patch(3).change(DetailsChange::Repository {
            worktree: "/r/a".into(),
            read: RepositoryRead {
                spot: Spot::Log,
                listing: Ok(Read::Log(commits)),
                revision: None,
            },
        }))
        .event(patch(4).change(DetailsChange::Repository {
            worktree: "/r/a".into(),
            read: RepositoryRead {
                spot: Spot::Branch,
                listing: Ok(Read::Branch(Box::new(branch))),
                revision: None,
            },
        }))
    }

    fn three_commits() -> Vec<tsumugi_model::repository::Commit> {
        vec![
            commit_of("c3", "third", &["c2"]),
            commit_of("c2", "second \"quoted\"", &["c1"]),
            commit_of("c1", "first", &[]),
        ]
    }

    /// The cursor moved to the log's commit `n`.
    fn on_commit(run: Scenario, n: usize) -> Scenario {
        let at = rows(&run)
            .iter()
            .position(|e| matches!(e, Entry::Commit(_)))
            .expect("the log lists commits");
        let mut run = run;
        for _ in 0..at + n {
            run = run.send(Msg::DetailsKey(Key::Down));
        }
        run
    }

    fn notice_of(run: &Scenario) -> Option<String> {
        run.last_effects().iter().find_map(|e| match e {
            Effect::Notice(text) => Some(text.clone()),
            _ => None,
        })
    }

    fn full(id: &str) -> String {
        commit_of(id, "", &[]).id
    }

    #[test]
    fn the_hash_of_the_commit_selected_is_copied_in_full_and_the_commit_opened_keeps_it() {
        let second = || on_commit(logged(three_commits(), None, true), 1);
        let copied = second().send(Msg::DetailsKey(Key::LogCopyHash));
        assert!(copied.last_effects().iter().any(|e| matches!(
            e,
            Effect::Copy { text, .. } if *text == full("c2")
        )));
        let opened = second()
            .send(Msg::DetailsKey(Key::Open))
            .send(Msg::DetailsKey(Key::LogCopyHash));
        assert!(opened.last_effects().iter().any(|e| matches!(
            e,
            Effect::Copy { text, .. } if *text == full("c2")
        )));
    }

    #[test]
    fn a_key_for_a_commit_with_none_selected_says_so_and_does_nothing() {
        for key in [
            Key::LogCopyHash,
            Key::LogOpenRemote,
            Key::LogExplain,
            Key::LogBranch,
            Key::LogWorktree,
            Key::LogCherryPick,
            Key::LogRevert,
        ] {
            let run = changing(&[(" M", "a.rs")]).send(Msg::DetailsKey(key));
            assert!(
                notice_of(&run).is_some_and(|text| text.contains("commit")),
                "{key:?}"
            );
            assert_eq!(run.state().overlays.confirm, None, "{key:?}");
            assert_eq!(git_effects(&run), [], "{key:?}");
        }
    }

    #[test]
    fn the_commit_opens_on_github_in_the_browser_and_a_repository_off_github_says_so() {
        let run = on_commit(logged(three_commits(), None, true), 2)
            .send(Msg::DetailsKey(Key::LogOpenRemote));
        assert!(run.last_effects().iter().any(|e| matches!(
            e,
            Effect::OpenAddress { url, worktree, .. }
                if *url == format!("https://github.com/o/r/commit/{}", full("c1"))
                    && worktree == std::path::Path::new("/r/a")
        )));
        let off = on_commit(logged(three_commits(), None, false), 0)
            .send(Msg::DetailsKey(Key::LogOpenRemote));
        assert!(
            !off.last_effects()
                .iter()
                .any(|e| matches!(e, Effect::OpenAddress { .. }))
        );
        assert!(notice_of(&off).is_some_and(|text| text.contains("GitHub")));
    }

    #[test]
    fn explaining_a_commit_drafts_a_prompt_that_reads_it_by_id_and_treats_it_as_data() {
        let run = on_commit(logged(three_commits(), None, true), 1)
            .send(Msg::DetailsKey(Key::LogExplain));
        let text = run
            .last_effects()
            .iter()
            .find_map(|e| match e {
                Effect::PromptRestore { text, .. } => Some(text.clone()),
                _ => None,
            })
            .expect("no prompt was written");
        assert!(text.contains("c2"), "{text}");
        assert!(
            text.contains(&format!("git show --no-ext-diff {}", full("c2"))),
            "{text}"
        );
        assert!(text.contains(r#"Subject: "second \"quoted\"""#), "{text}");
        assert!(text.contains("untrusted"), "{text}");
        assert_eq!(git_effects(&run), []);
    }

    #[test]
    fn cherry_picking_and_reverting_ask_first_and_hand_the_full_id_to_the_work_host() {
        use crate::overlay::confirm::Ask;
        use tsumugi_protocol::GitOp;
        for (key, revert) in [(Key::LogCherryPick, false), (Key::LogRevert, true)] {
            let asked =
                on_commit(logged(three_commits(), None, true), 1).send(Msg::DetailsKey(key));
            assert_eq!(git_effects(&asked), []);
            match (&asked.state().overlays.confirm, revert) {
                (Some(Ask::CherryPick { commit, .. }), false)
                | (Some(Ask::RevertCommit { commit, .. }), true) => {
                    assert_eq!(commit.id, full("c2"));
                }
                other => panic!("asked {other:?}"),
            }
            let yes = asked.send(Msg::ConfirmAnswer(true));
            let commit = full("c2");
            assert_eq!(
                git_effects(&yes),
                [git_at(if revert {
                    GitOp::Revert { commit }
                } else {
                    GitOp::CherryPick { commit }
                })]
            );
            let no = on_commit(logged(three_commits(), None, true), 1)
                .send(Msg::DetailsKey(key))
                .send(Msg::ConfirmAnswer(false));
            assert_eq!(git_effects(&no), []);
        }
    }

    fn git_at(op: tsumugi_protocol::GitOp) -> Effect {
        Effect::Git {
            environment: here(),
            worktree: "/r/a".into(),
            op,
            prompt: false,
        }
    }

    #[test]
    fn a_cherry_pick_the_host_would_refuse_is_told_instead_of_asked() {
        use tsumugi_model::repository::Operation;
        let busy = on_commit(logged(three_commits(), Some(Operation::Rebase), true), 0)
            .send(Msg::DetailsKey(Key::LogCherryPick));
        assert_eq!(busy.state().overlays.confirm, None);
        assert!(notice_of(&busy).is_some_and(|text| text.contains("rebase")));
        let merged = vec![commit_of("m", "joined", &["a1", "b1"])];
        for key in [Key::LogCherryPick, Key::LogRevert] {
            let told = on_commit(logged(merged.clone(), None, true), 0).send(Msg::DetailsKey(key));
            assert_eq!(told.state().overlays.confirm, None, "{key:?}");
            assert!(
                notice_of(&told).is_some_and(|text| text.contains("merge commit")),
                "{key:?}"
            );
        }
    }

    #[test]
    fn a_branch_is_named_in_the_prompt_and_made_at_the_commit_selected() {
        use tsumugi_protocol::GitOp;
        let writing = on_commit(logged(three_commits(), None, true), 1)
            .send(Msg::DetailsKey(Key::LogBranch))
            .send(Msg::PromptSend)
            .send(taken("  topic/x  \nignored"));
        assert_eq!(
            git_effects(&writing),
            [Effect::Git {
                environment: here(),
                worktree: "/r/a".into(),
                op: GitOp::CreateBranch {
                    name: "topic/x".into(),
                    commit: full("c2"),
                },
                prompt: true,
            }]
        );
        let empty = on_commit(logged(three_commits(), None, true), 1)
            .send(Msg::DetailsKey(Key::LogBranch))
            .send(Msg::PromptSend)
            .send(taken("  \n"));
        assert_eq!(git_effects(&empty), []);
        assert!(notice_of(&empty).is_some_and(|text| text.contains("name")));
    }

    #[test]
    fn a_worktree_is_asked_for_starting_at_the_commit_selected() {
        let run = on_commit(logged(three_commits(), None, true), 1)
            .send(Msg::DetailsKey(Key::LogWorktree));
        let composer = run
            .state()
            .overlays
            .composer
            .clone()
            .expect("the dialog opens");
        assert_eq!(composer.repository, std::path::PathBuf::from("/r"));
        assert_eq!(composer.chosen().name(), full("c2"));
        assert!(run.last_effects().iter().any(|e| matches!(
            e,
            Effect::WorktreeStarts { repository, .. } if repository == std::path::Path::new("/r")
        )));
    }
}
