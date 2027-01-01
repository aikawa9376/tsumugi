//! The sheets of the details panel.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tsumugi_model::links::{Kind as LinkKind, Link, Peer, Touch};
use tsumugi_model::subagents::{Agent, Standing};
use tsumugi_model::time::ago;
use tsumugi_model::usage::{Limit, Severity, ShownLimits, Window};
use tsumugi_model::{Session, State};

use tsumugi_model::repository::{Change, Commit, DiffLine, Head, Operation, Rev, Spot};
use tsumugi_protocol::RepositoryRead;

use crate::standing::{self, Replies};

pub use tsumugi_model::Note;

mod clock;
mod commits;
mod conflicts;
mod environment;
mod layout;
mod overview;
pub use overview::{OverviewRow, belongs};
pub(crate) mod panel;
mod readiness;
mod rows;
pub mod subagent;
mod system;
mod timeline;

pub use clock::told_again_after;
pub(crate) use commits::press as press_on_commit;
pub use commits::selected_commit;
pub(crate) use conflicts::open_diff;
pub use environment::*;
pub use layout::*;
pub use panel::*;
pub use readiness::*;
pub use rows::*;
pub use system::*;
pub use timeline::*;

/// What was read for a spot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listing {
    Files(Vec<Change>),
    Log(Vec<Commit>),
    Diff(Vec<DiffLine>),
    Error(String),
    /// Where the branch of the worktree stands.
    Branch(Box<tsumugi_model::repository::Branch>),
    /// The rows a sheet lists of the session shown, in the order it shows
    /// them.
    Entries(Vec<Entry>),
}

impl Listing {
    /// Whether it lists rows to select and open.
    pub fn is_list(&self) -> bool {
        matches!(
            self,
            Listing::Files(_) | Listing::Log(_) | Listing::Entries(_)
        )
    }

    /// The group whose heading row `at` is under, or is.
    pub fn group_at(&self, at: usize) -> Option<Group> {
        let Listing::Entries(entries) = self else {
            return None;
        };
        entries.get(..=at)?.iter().rev().find_map(|e| match e {
            Entry::Heading { group, .. } => Some(*group),
            _ => None,
        })
    }

    /// The entry that heads `group`.
    pub fn heading(&self, group: Group) -> Option<usize> {
        let Listing::Entries(entries) = self else {
            return None;
        };
        entries
            .iter()
            .position(|e| matches!(e, Entry::Heading { group: g, .. } if *g == group))
    }

    /// What tells each row apart, for a list; nothing for the rest.
    fn keys(&self) -> Vec<&str> {
        match self {
            Listing::Files(files) => files.iter().map(|f| f.path.as_str()).collect(),
            Listing::Log(commits) => commits.iter().map(|c| c.id.as_str()).collect(),
            Listing::Entries(entries) => entries.iter().map(Entry::key).collect(),
            Listing::Diff(_) | Listing::Error(_) | Listing::Branch(_) => Vec::new(),
        }
    }
}

/// A group of entries, shown under a heading of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Profiles,
    BotSetup,
    BotFiles,
    BotConnectors,
    BotSchedules,
    /// The schedules of the session, or of the bot whose Home Chat it is.
    Schedules,
    ProjectSessions,
    ProjectTasks,
    ProjectRepositories,
    ProjectBots,
    ProjectReports,
    Sessions,
    Messages,
    Agents,
    Running,
    About,
    Artifacts,
    Images,
    Links,
    Files,
    /// What the user keeps in the project as its resources.
    Pinned,
    Timeline,
    TurnSnapshots,
    /// The files the working copy changes.
    Changed,
    /// The files the branch committed since it parted from its base.
    Branch,
    /// The changes leading to the worktree.
    Log,
    Prompts,
    /// The conversations the agents kept in the worktree shown.
    History,
    /// The live processes the session started.
    Processes,
    /// The TCP ports the processes listen on.
    Ports,
}

impl Group {
    pub fn of(kind: &LinkKind) -> Group {
        match kind {
            LinkKind::Artifact => Group::Artifacts,
            LinkKind::Url => Group::Links,
            LinkKind::File(_) => Group::Files,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Group::Sessions => "Sessions",
            Group::Messages => "Messages",
            Group::Agents => "Subagents",
            Group::Running => "Running",
            Group::About => "About",
            Group::Artifacts => "Artifacts",
            Group::Images => "Images",
            Group::Links => "Links",
            Group::Files => "Files",
            Group::Pinned => "Pinned",
            Group::Timeline => "Timeline",
            Group::TurnSnapshots => "Turn snapshots",
            Group::Changed => "Changes",
            Group::Branch => "Committed on Branch",
            Group::Log => "Log",
            Group::Prompts => "Prompts",
            Group::History => "History",
            Group::Processes => "Processes",
            Group::ProjectSessions => "Sessions",
            Group::ProjectTasks => "Tasks",
            Group::ProjectRepositories => "Repositories",
            Group::ProjectBots => "Bots",
            Group::ProjectReports => "Reports",
            Group::BotSetup => "Setup",
            Group::BotFiles => "Files",
            Group::BotConnectors => "Connectors",
            Group::BotSchedules | Group::Schedules => "Schedules",
            Group::Profiles => "Profiles",
            Group::Ports => "Ports",
        }
    }
}

/// The session or terminal a listening port belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortOwner {
    /// The daemon's id, which the work host reads and kills by.
    pub id: String,
    pub name: String,
}

impl PortOwner {
    /// The owner as a request to kill one of its processes names it, of
    /// which the work host takes the id alone.
    pub fn session(&self) -> Session {
        Session {
            id: self.id.clone(),
            name: self.name.clone(),
            ..Session::default()
        }
    }
}

impl From<&Session> for PortOwner {
    fn from(session: &Session) -> Self {
        Self {
            id: session.id.clone(),
            name: session.name.clone(),
        }
    }
}

impl From<&tsumugi_model::TerminalSession> for PortOwner {
    fn from(terminal: &tsumugi_model::TerminalSession) -> Self {
        Self {
            id: tsumugi_model::daemon::hex(terminal.id),
            name: terminal.name.clone(),
        }
    }
}

/// An entry: the heading of a group, or one of its rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Overview(Box<OverviewRow>),
    Heading {
        group: Group,
        count: usize,
        folded: bool,
    },
    Session(Related),
    Message(Note),
    Agent(Agent),
    Process(tsumugi_model::Process),
    /// A port a process of the session listens on.
    Port(tsumugi_model::Port),
    /// A port listed among every one's, with what it belongs to.
    Listener(tsumugi_model::Port, PortOwner),
    Fact(Fact),
    Link(Link),
    /// A resource the user keeps in the project.
    Pinned(tsumugi_model::Resource),
    Image(Shot),
    /// A tree of the timeline, heading its tasks.
    Tree(TreeCard),
    Completed {
        count: usize,
        open: bool,
    },
    /// A task of a tree, which opens its history.
    Task(TaskLine),
    /// A row of the work below the session shown.
    Below(Below),
    /// Enter the controls for comparing or rewinding turn snapshots.
    TurnSnapshots,
    /// A file the working copy changes, which opens its diff.
    Changed(Change),
    /// A file the branch committed since it parted from its base, which opens
    /// its diff.
    Compared(Compared),
    /// Where the branch stands against its base.
    Branch(BranchCard),
    /// The operation Git has not finished in the worktree.
    Operation(OperationCard),
    /// A change of the log, which opens the files it changed.
    Commit(Commit),
    /// What was said to the session in a turn, which opens it whole.
    Prompt(PromptRow),
    /// A conversation an agent kept in the worktree, which is resumed.
    Past(PastRow),
    /// A schedule of the session or the bot, which opens where it is kept.
    Schedule(Box<ScheduleRow>),
    /// The row standing for a group's links not shown, which shows them all.
    More {
        group: Group,
        hidden: usize,
    },
}

impl Entry {
    fn key(&self) -> &str {
        match self {
            // No address, path or session name starts with a NUL, so no row
            // takes a heading's place.
            Entry::Heading { group, .. } => match group {
                Group::Sessions => "\0sessions",
                Group::Messages => "\0messages",
                Group::Agents => "\0agents",
                Group::Running => "\0running",
                Group::About => "\0about",
                Group::Artifacts => "\0artifacts",
                Group::Images => "\0images",
                Group::Links => "\0links",
                Group::Files => "\0files",
                Group::Pinned => "\0pinned",
                Group::Timeline => "\0timeline",
                Group::TurnSnapshots => "\0turn snapshots",
                Group::Changed => "\0changed",
                Group::Branch => "\0branch",
                Group::Log => "\0log",
                Group::Prompts => "\0prompts",
                Group::History => "\0history",
                Group::Processes => "\0processes",
                Group::ProjectSessions => "\0ProjectSessions",
                Group::ProjectTasks => "\0ProjectTasks",
                Group::ProjectRepositories => "\0ProjectRepositories",
                Group::ProjectBots => "\0ProjectBots",
                Group::ProjectReports => "\0ProjectReports",
                Group::BotSetup => "\0BotSetup",
                Group::BotFiles => "\0BotFiles",
                Group::BotConnectors => "\0BotConnectors",
                Group::BotSchedules => "\0BotSchedules",
                Group::Schedules => "\0schedules",
                Group::Profiles => "\0profiles",
                Group::Ports => "\0ports",
            },
            Entry::Overview(r) => &r.key,
            Entry::Session(r) => r.name.as_str(),
            Entry::Message(n) => n.id.as_str(),
            Entry::Agent(a) => a.call.as_str(),
            Entry::Process(p) => &p.key,
            Entry::Port(p) | Entry::Listener(p, _) => &p.key,
            Entry::Fact(f) => f.label,
            Entry::Link(l) => l.target.as_str(),
            Entry::Pinned(r) => r.id.as_str(),
            Entry::Image(s) => s.key.as_str(),
            Entry::Completed { .. } => COMPLETED,
            Entry::Tree(card) => card.key.as_str(),
            Entry::Task(line) => line.id.as_str(),
            Entry::Below(below) => below.key(),
            Entry::TurnSnapshots => "\0snapshot controls",
            Entry::Changed(c) => c.path.as_str(),
            Entry::Compared(c) => c.key.as_str(),
            Entry::Branch(_) => "\0branch card",
            Entry::Operation(_) => "\0operation",
            Entry::Commit(c) => c.id.as_str(),
            Entry::Prompt(p) => p.key.as_str(),
            Entry::Past(p) => p.key.as_str(),
            Entry::Schedule(row) => &row.id,
            Entry::More { group, .. } => match group {
                Group::Sessions => "\0more sessions",
                Group::Messages => "\0more messages",
                Group::Agents => "\0more agents",
                Group::Running => "\0more running",
                Group::About => "\0more about",
                Group::Artifacts => "\0more artifacts",
                Group::Images => "\0more images",
                Group::Links => "\0more links",
                Group::Files => "\0more files",
                Group::Pinned => "\0more pinned",
                Group::Timeline => "\0more timeline",
                Group::TurnSnapshots => "\0more snapshots",
                Group::Changed => "\0more changed",
                Group::Branch => "\0more branch",
                Group::Log => "\0more log",
                Group::Prompts => "\0more prompts",
                Group::History => "\0more history",
                Group::Processes => "\0more processes",
                Group::ProjectSessions => "\0more ProjectSessions",
                Group::ProjectTasks => "\0more ProjectTasks",
                Group::ProjectRepositories => "\0more ProjectRepositories",
                Group::ProjectBots => "\0more ProjectBots",
                Group::ProjectReports => "\0more ProjectReports",
                Group::BotSetup => "\0more BotSetup",
                Group::BotFiles => "\0more BotFiles",
                Group::BotConnectors => "\0more BotConnectors",
                Group::BotSchedules => "\0more BotSchedules",
                Group::Schedules => "\0more schedules",
                Group::Profiles => "\0more profiles",
                Group::Ports => "\0more ports",
            },
        }
    }

    /// The group the row is in.
    pub fn group(&self) -> Group {
        match self {
            Entry::Heading { group, .. } => *group,
            Entry::Overview(r) => r.group,
            Entry::Session(_) => Group::Sessions,
            Entry::Message(_) => Group::Messages,
            Entry::Agent(_) => Group::Agents,
            Entry::Process(_) => Group::Running,
            Entry::Port(_) | Entry::Listener(..) => Group::Ports,
            Entry::Fact(_) => Group::About,
            Entry::Link(l) => Group::of(&l.kind),
            Entry::Pinned(_) => Group::Pinned,
            Entry::Image(_) => Group::Images,
            Entry::Completed { .. } | Entry::Tree(_) | Entry::Task(_) | Entry::Below(_) => {
                Group::Timeline
            }
            Entry::TurnSnapshots => Group::TurnSnapshots,
            Entry::Changed(_) | Entry::Branch(_) | Entry::Operation(_) => Group::Changed,
            Entry::Compared(_) => Group::Branch,
            Entry::Commit(_) => Group::Log,
            Entry::Prompt(_) => Group::Prompts,
            Entry::Past(_) => Group::History,
            // A bot's component lists the same rows, under a heading of its own.
            Entry::Schedule(_) => Group::Schedules,
            Entry::More { group, .. } => *group,
        }
    }
}

/// A file the branch committed since it parted from its base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compared {
    /// The commit it parted at, which the file's diff is read from.
    pub since: String,
    pub change: Change,
    /// What tells the row apart from the working copy's row of the same file.
    key: String,
}

impl Compared {
    pub fn new(since: String, change: Change) -> Self {
        let key = format!("\0branch\0{}", change.path);
        Self { since, change, key }
    }
}

/// Where the branch stands against its base, as a row says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchCard {
    /// The branch, or the commit when none is checked out.
    pub head: String,
    pub detached: bool,
    /// The base it is compared with.
    pub base: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub added: usize,
    pub removed: usize,
    /// Why it could not be compared, when it could not.
    pub note: Option<String>,
}

impl BranchCard {
    /// What `branch` says of how the branch stands.
    pub fn of(branch: &tsumugi_model::repository::Branch) -> Self {
        use tsumugi_model::repository::{Compared as Status, Head};
        let c = &branch.comparison;
        let (head, detached) = match &branch.head {
            Head::Branch(name) => (name.clone(), false),
            Head::Detached(short) => (format!("detached at {short}"), true),
        };
        let note = match &c.status {
            Status::Ready => None,
            Status::Unborn => Some("No commit yet, so there is nothing to compare".to_string()),
            Status::NoBase(why) | Status::Unrelated(why) | Status::Failed(why) => {
                Some(format!("Cannot compare: {why}"))
            }
        };
        Self {
            head,
            detached,
            base: c.base.clone(),
            ahead: c.ahead,
            behind: c.behind,
            added: c.added,
            removed: c.removed,
            note,
        }
    }
}

/// What Git began in the worktree and has not finished, and how many files
/// it waits on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationCard {
    pub operation: Operation,
    /// The files still in conflict.
    pub conflicts: usize,
}

/// How many of each kind run for the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunningSummary {
    pub sessions: usize,
    pub agents: usize,
    pub processes: usize,
}

impl RunningSummary {
    /// What it counts, in words: each kind that runs, by how many.
    pub fn said(&self) -> String {
        [
            (self.agents, "subagent", "subagents"),
            (self.processes, "process", "processes"),
            (self.sessions, "session", "sessions"),
        ]
        .into_iter()
        .filter(|(n, ..)| *n > 0)
        .map(|(n, one, many)| plural(n as u64, one, many))
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

/// A prompt as a row lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptRow {
    /// What tells it apart from every other row.
    pub key: String,
    pub prompt: tsumugi_model::links::Prompt,
}

impl PromptRow {
    pub fn new(prompt: tsumugi_model::links::Prompt) -> Self {
        // No address, path or session name starts with a NUL.
        Self {
            key: format!("\0prompt {}", prompt.turn),
            prompt,
        }
    }

    /// The turn the row of `key` is of.
    fn turn_of(key: &str) -> Option<u64> {
        key.strip_prefix("\0prompt ")?.parse().ok()
    }

    /// Its first line.
    pub fn summary(&self) -> &str {
        self.prompt.text.lines().next().unwrap_or_default()
    }
}

/// How another session is tied to the one shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tie {
    /// It opened the one shown.
    OpenedBy,
    /// The one shown opened it.
    Opened,
    /// The one shown messaged it.
    Sent,
    /// It messaged the one shown.
    Received,
}

impl Tie {
    pub fn word(self) -> &'static str {
        match self {
            Tie::OpenedBy => "opened this",
            Tie::Opened => "opened",
            Tie::Sent => "messaged",
            Tie::Received => "heard from",
        }
    }
}

/// A conversation an agent kept, and the session of this window that holds
/// it, if one does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastRow {
    /// Which row it is, as no other row of the panel is named.
    pub key: String,
    pub past: tsumugi_model::Past,
    pub session: Option<String>,
}

impl PastRow {
    pub fn new(past: tsumugi_model::Past, session: Option<String>) -> Self {
        Self {
            key: format!("\0past:{}:{}", past.agent.label(), past.id),
            past,
            session,
        }
    }
}

/// Another session the one shown worked with.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Related {
    pub name: String,
    /// Which session it is, while one runs under its name.
    pub id: Option<String>,
    pub ties: Vec<Tie>,
    /// How a session the one shown opened stands, in one word.
    pub state: Option<String>,
    /// What that session last said of its work.
    pub message: Option<String>,
}

/// The sessions `shown` worked with, among `sessions`: the one that opened
/// it, those it opened, then those it messaged or heard from, newest
/// first, as `peers` gives them.
pub fn related(shown: &Session, sessions: &[&Session], peers: &[Peer]) -> Vec<Related> {
    let mut out: Vec<Related> = Vec::new();
    let mut tie = |name: &str, id: Option<&str>, tie: Tie| {
        let at = out.iter().position(|r| match (&r.id, id) {
            (Some(a), Some(b)) => a == b,
            _ => r.name == name,
        });
        match at {
            Some(at) => out[at].ties.push(tie),
            None => out.push(Related {
                name: name.to_string(),
                id: id.map(str::to_string),
                ties: vec![tie],
                ..Default::default()
            }),
        }
    };
    let others = || sessions.iter().filter(|s| s.id != shown.id);
    if let Some(parent) = shown.parent
        && let Some(s) = others().find(|s| s.delegation == Some(parent))
    {
        tie(&s.name, Some(&s.id), Tie::OpenedBy);
    }
    if let Some(own) = shown.delegation {
        // The ones waiting on the user first: a leader's questions come
        // before the work in hand.
        let mut opened: Vec<&Session> = others()
            .filter(|s| s.parent == Some(own))
            .copied()
            .collect();
        opened.sort_by_key(|s| !matches!(s.state, tsumugi_model::State::Waiting(_)));
        for s in opened {
            tie(&s.name, Some(&s.id), Tie::Opened);
        }
    }
    for p in peers.iter().filter(|p| p.name != shown.name) {
        let id = others().find(|s| s.name == p.name).map(|s| s.id.as_str());
        if p.sent {
            tie(&p.name, id, Tie::Sent);
        }
        if p.received {
            tie(&p.name, id, Tie::Received);
        }
    }
    for related in out.iter_mut().filter(|r| r.ties.contains(&Tie::Opened)) {
        if let Some(worker) = others().find(|s| Some(&s.id) == related.id.as_ref()) {
            related.state = Some(worker.state.word().to_string());
            related.message = worker.status_message.clone().filter(|m| !m.is_empty());
        }
    }
    out
}

/// `links`, which come grouped and newest first, keeping up to `kept` of each
/// group.
pub fn capped(links: &[Link], kept: usize) -> Vec<Link> {
    links
        .chunk_by(|a, b| Group::of(&a.kind) == Group::of(&b.kind))
        .flat_map(|run| run.iter().take(kept).cloned())
        .collect()
}

/// The Agents sheet's rows: the `related` sessions, the `notes`, newest
/// first, and the `agents`, each group under its heading; a `folded` group
/// shows its heading alone, and the messages show their `first` and a row
/// for the rest unless the group is among those `opened`.
pub fn agents(
    related: &[Related],
    notes: &[Note],
    agents: &[Agent],
    folded: &HashSet<Group>,
    opened: &HashSet<Group>,
    first: usize,
) -> Vec<Entry> {
    let sessions = related.iter().cloned().map(Entry::Session).collect();
    let messages = notes.iter().cloned().map(Entry::Message).collect();
    let subagents = agents.iter().cloned().map(Entry::Agent).collect();
    [
        grouped(Group::Sessions, sessions, folded, opened, usize::MAX),
        grouped(Group::Messages, messages, folded, opened, first),
        grouped(Group::Agents, subagents, folded, opened, usize::MAX),
    ]
    .concat()
}

/// The Resources sheet's rows: the artifacts of `links`, the `shots`, then
/// the other addresses and the files, each group under its heading; a
/// `folded` group shows its heading alone, and one not among those `opened`
/// shows its `first` and a row for the rest.
pub fn resources(
    links: &[Link],
    shots: &[Shot],
    folded: &HashSet<Group>,
    opened: &HashSet<Group>,
    first: usize,
) -> Vec<Entry> {
    let of = |group| {
        let rows = links
            .iter()
            .filter(|l| Group::of(&l.kind) == group)
            .cloned()
            .map(Entry::Link)
            .collect();
        grouped(group, rows, folded, opened, first)
    };
    let images = shots.iter().cloned().map(Entry::Image).collect();
    [
        of(Group::Artifacts),
        grouped(Group::Images, images, folded, opened, first),
        of(Group::Links),
        of(Group::Files),
    ]
    .concat()
}

/// What works for the session shown right now, under one heading: the
/// `related` sessions that still run, the `agents` still at work and its
/// `processes`, showing their `first` and a row for the rest unless the
/// group is among those `opened`; a `folded` group shows its heading alone.
pub fn running(
    related: &[Related],
    agents: &[Agent],
    processes: &[tsumugi_model::Process],
    folded: &HashSet<Group>,
    opened: &HashSet<Group>,
    first: usize,
) -> Vec<Entry> {
    let rows: Vec<Entry> = related
        .iter()
        .filter(|r| r.id.is_some())
        .cloned()
        .map(Entry::Session)
        .chain(
            agents
                .iter()
                .filter(|a| a.standing == Standing::Running)
                .cloned()
                .map(Entry::Agent),
        )
        .chain(processes.iter().cloned().map(Entry::Process))
        .collect();
    grouped(Group::Running, rows, folded, opened, first)
}

/// The `facts` that change little, under their heading; a `folded` group
/// shows its heading alone.
pub fn about(facts: &[Fact], folded: &HashSet<Group>) -> Vec<Entry> {
    let rows = facts.iter().cloned().map(Entry::Fact).collect();
    grouped(Group::About, rows, folded, &HashSet::new(), usize::MAX)
}

/// `rows` under the heading of `group`, none while there are no rows: a
/// `folded` group shows its heading alone, and one not among those `opened`
/// shows its `first` rows and a row for the rest.
pub(crate) fn grouped(
    group: Group,
    rows: Vec<Entry>,
    folded: &HashSet<Group>,
    opened: &HashSet<Group>,
    first: usize,
) -> Vec<Entry> {
    if rows.is_empty() {
        return Vec::new();
    }
    let shut = folded.contains(&group);
    let mut out = vec![Entry::Heading {
        group,
        count: rows.len(),
        folded: shut,
    }];
    if !shut {
        let shown = if opened.contains(&group) {
            rows.len()
        } else {
            first.min(rows.len())
        };
        let hidden = rows.len() - shown;
        out.extend(rows.into_iter().take(shown));
        if hidden > 0 {
            out.push(Entry::More { group, hidden });
        }
    }
    out
}

/// What the `rows` of `group` come to, in a line, as the line that folds
/// them says it: how many there are, and the first of them or how they
/// stand.
pub fn said(group: Group, rows: &[Entry]) -> String {
    let n = rows
        .iter()
        .filter(|e| !matches!(e, Entry::Heading { .. } | Entry::More { .. }))
        .count();
    let first = |names: Vec<String>| {
        let mut names: Vec<String> = names
            .into_iter()
            .filter(|s| !s.is_empty())
            .take(3)
            .collect();
        names.dedup();
        names.join(", ")
    };
    let line = |what: String, rest: String| match rest.is_empty() {
        true => what,
        false => format!("{what} · {rest}"),
    };
    let link_name = |l: &Link| match (&l.kind, &l.title) {
        (LinkKind::File(_), _) => Path::new(&l.target)
            .file_name()
            .map_or_else(|| l.target.clone(), |f| f.to_string_lossy().into_owned()),
        (_, Some(title)) => title.clone(),
        (_, None) => l
            .target
            .split_once("://")
            .map_or(l.target.as_str(), |(_, r)| r)
            .split('/')
            .next()
            .unwrap_or_default()
            .to_owned(),
    };
    let names = |f: &dyn Fn(&Entry) -> Option<String>| first(rows.iter().filter_map(f).collect());
    match group {
        Group::Running => {
            let summary = RunningSummary {
                sessions: rows
                    .iter()
                    .filter(|e| matches!(e, Entry::Session(_)))
                    .count(),
                agents: rows.iter().filter(|e| matches!(e, Entry::Agent(_))).count(),
                processes: rows
                    .iter()
                    .filter(|e| matches!(e, Entry::Process(_)))
                    .count(),
            };
            summary.said()
        }
        Group::About => rows
            .iter()
            .filter_map(|e| match e {
                Entry::Fact(f) => Some(f.value.clone()),
                _ => None,
            })
            .take(2)
            .collect::<Vec<_>>()
            .join(" · "),
        Group::Agents => {
            let of = |s: Standing| {
                rows.iter()
                    .filter(|e| matches!(e, Entry::Agent(a) if a.standing == s))
                    .count()
            };
            [
                (of(Standing::Running), "running"),
                (of(Standing::Done), "done"),
                (of(Standing::Failed) + of(Standing::Stopped), "stopped"),
            ]
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, w)| format!("{n} {w}"))
            .collect::<Vec<_>>()
            .join(" · ")
        }
        Group::Sessions => line(
            plural(n as u64, "session", "sessions"),
            names(&|e| match e {
                Entry::Session(r) => Some(r.name.clone()),
                _ => None,
            }),
        ),
        Group::History => line(
            plural(n as u64, "conversation", "conversations"),
            names(&|e| match e {
                Entry::Past(p) => Some(p.past.title.clone()),
                _ => None,
            }),
        ),
        Group::Messages => line(
            plural(n as u64, "message", "messages"),
            names(&|e| match e {
                Entry::Message(m) => Some(m.other.clone()),
                _ => None,
            }),
        ),
        Group::Processes => line(
            plural(n as u64, "process", "processes"),
            names(&|e| match e {
                Entry::Process(p) => Some(p.name.clone()),
                _ => None,
            }),
        ),
        Group::Schedules | Group::BotSchedules => schedules_summary(rows),
        Group::BotSetup | Group::BotFiles | Group::BotConnectors => {
            overview::bot_summary(group, rows)
        }
        Group::ProjectSessions
        | Group::ProjectTasks
        | Group::ProjectBots
        | Group::ProjectRepositories => overview::summary(group, rows),
        Group::ProjectReports => overview::reports_summary(rows),
        Group::Ports => line(
            plural(n as u64, "port", "ports"),
            names(&|e| match e {
                Entry::Port(p) | Entry::Listener(p, _) => Some(p.port.to_string()),
                _ => None,
            }),
        ),
        Group::Artifacts | Group::Links | Group::Files => {
            let (one, many) = match group {
                Group::Artifacts => ("artifact", "artifacts"),
                Group::Links => ("link", "links"),
                _ => ("file", "files"),
            };
            line(
                plural(n as u64, one, many),
                names(&|e| match e {
                    Entry::Link(l) => Some(link_name(l)),
                    _ => None,
                }),
            )
        }
        Group::Pinned => line(
            plural(n as u64, "resource", "resources"),
            names(&|e| match e {
                Entry::Pinned(r) => Some(r.title()),
                _ => None,
            }),
        ),
        Group::Images => plural(n as u64, "image", "images"),
        Group::Prompts => line(
            plural(n as u64, "prompt", "prompts"),
            rows.iter()
                .find_map(|e| match e {
                    Entry::Prompt(p) => Some(format!("latest: {}", p.summary())),
                    _ => None,
                })
                .unwrap_or_default(),
        ),
        Group::Changed => plural(n as u64, "file changed", "files changed"),
        Group::Branch => plural(n as u64, "file changed", "files changed"),
        Group::Log => line(
            plural(n as u64, "change", "changes"),
            rows.iter()
                .find_map(|e| match e {
                    Entry::Commit(c) => Some(format!("latest: {}", c.subject)),
                    _ => None,
                })
                .unwrap_or_default(),
        ),
        Group::Profiles | Group::TurnSnapshots => group.title().into(),
        Group::Timeline => rows
            .iter()
            .find_map(|e| match e {
                Entry::Below(Below::Summary(bar)) => Some(bar.line()),
                Entry::Tree(t) => Some(t.title.clone()),
                _ => None,
            })
            .unwrap_or_default(),
    }
}

mod facts;
pub use facts::*;

mod drill;
pub use drill::*;

#[cfg(test)]
mod tests;
