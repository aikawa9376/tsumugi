//! The agent board: every session as a card in the lane of what it asks of
//! the user, read and moved over by keys.

use std::collections::{BTreeMap, BTreeSet};

use tsumugi_model::conversation::Role;
use tsumugi_model::{Agent, EnvironmentId, Session};

use crate::actions::Action;
use crate::completion::MachineCompletions;
use crate::content::{Opening, Tab};
use crate::effect::Effect;
use crate::host::{Hosts, Readings};
use crate::standing::{self, Asks, Standing, Tone};
use crate::state::ViewState;
use crate::tree;

/// How long a finished session the user has seen stays quiet before the
/// board counts it idle.
pub const IDLE_AFTER_MS: u64 = 30 * 60 * 1000;

/// How much of a message a card keeps.
const SAID: usize = 240;

/// A column of the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lane {
    Backlog,
    /// Waiting on the user, or failed.
    NeedsYou,
    Working,
    /// Finished.
    Done,
    /// Quiet, with nothing left to look at.
    Idle,
}

impl Lane {
    pub const ALL: [Lane; 4] = [Lane::NeedsYou, Lane::Working, Lane::Done, Lane::Idle];

    pub const fn label(self) -> &'static str {
        match self {
            Lane::Backlog => "Open / Queued",
            Lane::NeedsYou => "Needs You",
            Lane::Working => "Working",
            Lane::Done => "Done",
            Lane::Idle => "Idle",
        }
    }
}

/// The lane a session standing as `standing` is in, `quiet_ms` after its
/// state last changed or the user last wrote to it; 0 where that is not known.
/// `ended` says that its turn ended, which stands in the Done lane while the
/// user has not seen it and for a while after, and `unread` that it was not
/// seen.
pub fn lane_of(standing: &Standing, ended: bool, unread: bool, quiet_ms: u64) -> Lane {
    match standing.tone {
        Tone::Attention => Lane::NeedsYou,
        Tone::Error if standing.word == "failed" => Lane::NeedsYou,
        Tone::Working => Lane::Working,
        // A program that exited, a session asleep or one with nothing to say
        // asks nothing; one whose turn ended is seen to first.
        Tone::Error | Tone::Idle | Tone::Done | Tone::Dropped => {
            if ended && standing.word == "idle" && (unread || quiet_ms < IDLE_AFTER_MS) {
                Lane::Done
            } else {
                Lane::Idle
            }
        }
    }
}

/// How long ago, in the largest whole unit.
fn age(ms: u64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0 => "just now".into(),
        1..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 1440),
    }
}

/// What a card stands for: a session of some environment.
pub type Key = (EnvironmentId, String);

/// A session another opened, under the card of its opener.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Child {
    pub environment: EnvironmentId,
    pub id: String,
    pub name: String,
    pub standing: Standing,
    pub lane: Lane,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub environment: EnvironmentId,
    pub id: String,
    pub name: String,
    pub agent: Option<Agent>,
    /// How it is marked.
    pub standing: Standing,
    pub lane: Lane,
    pub unread: bool,
    pub progress: String,
    /// Project or unassigned repository.
    pub project: String,
    /// The worktree it runs in: its branch, or else its directory.
    pub worktree: String,
    pub last_user: Option<String>,
    pub last_agent: Option<String>,
    /// What it says it waits on, while it waits.
    pub ask: Option<String>,
    /// How long it has stood as it does; 0 where that is not known.
    pub quiet_ms: u64,
    /// The sessions its opener's family holds under it, while grouped.
    pub children: Vec<Child>,
    /// How many of them ask for the user.
    pub asking: usize,
    /// When its state last changed, as far as the board knows, for order.
    since: u64,
}

impl Card {
    pub fn tone(&self) -> Tone {
        match self.lane {
            Lane::Done => Tone::Done,
            Lane::NeedsYou if self.standing.tone != Tone::Error => Tone::Attention,
            _ => self.standing.tone,
        }
    }

    /// How long ago it came to stand as it does.
    pub fn age(&self) -> String {
        age(self.quiet_ms)
    }

    /// How long it has been quiet.
    pub fn quiet(&self) -> String {
        format!("{} idle", age(self.quiet_ms))
    }

    pub fn key(&self) -> Key {
        (self.environment.clone(), self.id.clone())
    }

    fn text(&self) -> String {
        [
            Some(self.name.as_str()),
            self.agent.map(|a| a.label()),
            self.agent.map(|a| a.key()),
            Some(self.project.as_str()),
            Some(&self.progress),
            Some(self.worktree.as_str()),
            Some(self.standing.word),
            self.last_user.as_deref(),
            self.last_agent.as_deref(),
            self.ask.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
    }
}

/// The cards of one lane, the newest change first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneCards {
    pub lane: Lane,
    pub cards: Vec<Card>,
}

/// A project the board can be narrowed to, with what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoardView {
    pub tasks: bool,
    /// Whether the lane of idle sessions is shown.
    pub show_idle: bool,
    pub query: String,
    /// The projects the board is narrowed to; every project when empty.
    pub projects: BTreeSet<String>,
    /// The lanes the board is narrowed to; every lane when empty.
    pub states: BTreeSet<Lane>,
    /// Whether the sessions an opener opened fold under its card.
    pub group: bool,
    /// The cards whose children are listed.
    pub expanded: BTreeSet<Key>,
    /// Whether the search field has the keys.
    pub searching: bool,
    now_ms: u64,
    /// The state each session was last seen in, and when it was seen to
    /// change into it; none for one that stood so when first seen.
    seen: BTreeMap<Key, (&'static str, Option<u64>)>,
    selected: Option<Key>,
    /// Where the cursor was, for when its card is gone.
    fallback: (usize, usize),
}

impl BoardView {
    pub fn columns(&self) -> Vec<Lane> {
        if self.tasks {
            return vec![Lane::Backlog, Lane::Working, Lane::NeedsYou, Lane::Done];
        }
        Lane::ALL
            .into_iter()
            .filter(|l| *l != Lane::Idle || self.show_idle)
            .collect()
    }
    pub(crate) fn switch(&mut self, tasks: bool) {
        self.tasks = tasks;
        self.states.clear();
        self.selected = None;
        self.fallback = (0, 0);
    }
    pub fn selected(&self) -> Option<&Key> {
        self.selected.as_ref()
    }

    /// Know what time it is.
    pub(crate) fn tick(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
    }

    /// When the session was last quiet or changed, in milliseconds since the
    /// Unix epoch; 0 where nothing says.
    fn since(&self, key: &Key, session: &Session) -> u64 {
        let seen = self.seen.get(key).and_then(|(_, at)| *at);
        [seen, session.last_input_ms, session.started_ms]
            .into_iter()
            .flatten()
            .max()
            .unwrap_or(0)
    }

    fn all(
        &self,
        hosts: &Hosts,
        readings: Option<&Readings>,
        completions: &MachineCompletions,
    ) -> Vec<Card> {
        let mut cards = Vec::new();
        for (environment, host) in hosts.each() {
            let Some(work) = host.work.as_ref() else {
                continue;
            };
            if self.tasks {
                cards.extend(task_cards(environment, &work.tree));
                continue;
            }
            let listed = tree::listed(Some(work));
            let replies = tree::replies(Some(work));
            for workspace in &listed.workspaces {
                for worktree in &workspace.worktrees {
                    for session in &worktree.sessions {
                        let key = (environment.clone(), session.id.clone());
                        let since = self.since(&key, session);
                        let quiet_ms = if since == 0 || self.now_ms == 0 {
                            0
                        } else {
                            self.now_ms.saturating_sub(since)
                        };
                        let unread = completions.on(environment).unread(session);
                        let standing = standing::of(session, replies);
                        let facts = &work.tree;
                        let path = &worktree.worktree.path;
                        let task = facts
                            .local_issues
                            .iter()
                            .find(|t| t.session.as_ref() == Some(&session.id))
                            .or_else(|| {
                                facts
                                    .local_issues
                                    .iter()
                                    .filter(|t| {
                                        !t.dir.as_os_str().is_empty()
                                            && session.cwd.starts_with(&t.dir)
                                    })
                                    .max_by_key(|t| t.dir.components().count())
                            });
                        let (project, location) =
                            labels(facts, environment, workspace, worktree, session, task);
                        let details = readings
                            .and_then(|r| r.get(environment))
                            .unwrap_or(&work.details);
                        let progress = progress(facts, details, path, session);
                        let tab = Tab::Session(environment.clone(), session.id.clone());
                        let read = match readings {
                            Some(r) => crate::content::conversation_read_joined(hosts, r, &tab),
                            None => crate::content::conversation_read(hosts, &tab),
                        };
                        let said = said(read);
                        let ask = reasons(session, &standing, task, read);
                        cards.push(Card {
                            environment: environment.clone(),
                            id: session.id.clone(),
                            name: session.name.clone(),
                            agent: Some(session.agent),
                            lane: if task.is_some_and(|t| t.is_orphan()) {
                                Lane::NeedsYou
                            } else {
                                lane_of(
                                    &standing,
                                    session.state == tsumugi_model::State::Done,
                                    unread,
                                    quiet_ms,
                                )
                            },
                            ask,
                            standing,
                            unread,
                            project,
                            worktree: location,
                            progress,
                            last_user: said.0,
                            last_agent: said.1,
                            quiet_ms,
                            children: Vec::new(),
                            asking: 0,
                            since,
                        });
                    }
                }
            }
        }
        cards
    }

    /// The card of every session that has one, apart or grouped, narrowed
    /// by the filters, each in the lane it stands in.
    fn cards(
        &self,
        hosts: &Hosts,
        readings: Option<&Readings>,
        completions: &MachineCompletions,
    ) -> Vec<Card> {
        let all = self.all(hosts, readings, completions);
        let families = if self.group && !self.tasks {
            group(hosts, all)
        } else {
            all.into_iter().map(|c| (c, Vec::new())).collect()
        };
        let query = self.query.trim().to_lowercase();
        families
            .into_iter()
            .filter(|(root, members)| {
                let family = || std::iter::once(root).chain(members);
                (query.is_empty() || family().any(|c| c.text().contains(&query)))
                    && (self.projects.is_empty()
                        || family().any(|c| self.projects.contains(&c.project)))
                    && (self.states.is_empty() || self.states.contains(&root.lane))
            })
            .map(|(mut root, members)| {
                root.asking = members.iter().filter(|c| c.lane == Lane::NeedsYou).count();
                root.children = members
                    .into_iter()
                    .map(|c| Child {
                        environment: c.environment,
                        id: c.id,
                        name: c.name,
                        standing: c.standing,
                        lane: c.lane,
                    })
                    .collect();
                root
            })
            .collect()
    }

    /// The lanes the board shows, the idle one only on request and only
    /// those a state filter names, each with its cards.
    pub fn lanes(&self, hosts: &Hosts, completions: &MachineCompletions) -> Vec<LaneCards> {
        self.lanes_with(hosts, None, completions)
    }

    pub fn lanes_with(
        &self,
        hosts: &Hosts,
        readings: Option<&Readings>,
        completions: &MachineCompletions,
    ) -> Vec<LaneCards> {
        let cards = self.cards(hosts, readings, completions);
        self.columns()
            .into_iter()
            .filter(|lane| self.states.is_empty() || self.states.contains(lane))
            .map(|lane| {
                let mut cards: Vec<Card> =
                    cards.iter().filter(|c| c.lane == lane).cloned().collect();
                cards.sort_by(|a, b| {
                    b.since
                        .cmp(&a.since)
                        .then_with(|| a.name.cmp(&b.name))
                        .then_with(|| a.id.cmp(&b.id))
                });
                LaneCards { lane, cards }
            })
            .collect()
    }

    /// The projects of the sessions the board holds, with how many cards
    /// each has, before any filter.
    pub fn projects(&self, hosts: &Hosts, completions: &MachineCompletions) -> Vec<Project> {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for card in self.all(hosts, None, completions) {
            *counts.entry(card.project).or_default() += 1;
        }
        counts
            .into_iter()
            .map(|(name, count)| Project { name, count })
            .collect()
    }

    /// Take in the states the hosts list: one seen to change counts from
    /// now, and the cursor stays on its card, or near where it was.
    pub(crate) fn sync(&mut self, hosts: &Hosts, completions: &MachineCompletions) {
        let now = (self.now_ms > 0).then_some(self.now_ms);
        let mut listed = BTreeSet::new();
        for (environment, host) in hosts.each() {
            let Some(work) = host.work.as_ref() else {
                continue;
            };
            for (_, session) in tree::listed(Some(work)).sessions() {
                let key = (environment.clone(), session.id.clone());
                let word = standing::of(session, tree::replies(Some(work))).word;
                match self.seen.get(&key) {
                    Some((was, _)) if *was == word => {}
                    Some(_) => {
                        self.seen.insert(key.clone(), (word, now));
                    }
                    None => {
                        self.seen.insert(key.clone(), (word, None));
                    }
                }
                listed.insert(key);
            }
        }
        self.seen.retain(|key, _| listed.contains(key));
        let lanes = self.lanes(hosts, completions);
        match self.selected.as_ref().and_then(|key| locate(&lanes, key)) {
            Some(at) => self.fallback = at,
            None => {
                self.selected = near(&lanes, self.fallback).map(|(key, at)| {
                    self.fallback = at;
                    key
                });
            }
        }
    }
}

fn task_cards(environment: &EnvironmentId, facts: &tsumugi_protocol::TreeWork) -> Vec<Card> {
    use tsumugi_model::{LocalIssueState as Issue, State, Wait};
    facts
        .local_issues
        .iter()
        .filter(|t| !t.hidden)
        .filter_map(|t| {
            let project = facts
                .projects
                .iter()
                .find(|p| !p.archived && Some(&p.id) == t.project.as_ref())?;
            let (lane, state) = match t.state {
                Issue::Failed => (Lane::NeedsYou, State::Failed),
                Issue::Waiting => (Lane::NeedsYou, State::Waiting(Wait::Input)),
                _ if t.is_orphan() => (
                    Lane::NeedsYou,
                    State::Waiting(Wait::Other("worktree".into())),
                ),
                Issue::Open | Issue::Queued => (Lane::Backlog, State::Idle),
                Issue::Starting | Issue::Running => (Lane::Working, State::Working),
                Issue::Done | Issue::Closed | Issue::Cancelled => (Lane::Done, State::Done),
            };
            let bot = t.bot.as_deref().and_then(|id| project.bot(id));
            Some(Card {
                environment: environment.clone(),
                id: t.id.clone(),
                name: format!("#{} {}", t.number, t.title),
                agent: None,
                standing: standing::of_state(&state),
                lane,
                unread: false,
                project: project.name.clone(),
                worktree: bot.map(|b| b.name.clone()).unwrap_or_default(),
                progress: t.standing().into(),
                ask: t.error.as_deref().map(short),
                last_user: None,
                last_agent: None,
                quiet_ms: 0,
                children: Vec::new(),
                asking: 0,
                since: 0,
            })
        })
        .collect()
}

pub fn review(
    environment: &EnvironmentId,
    issue: &tsumugi_model::LocalIssue,
) -> Option<crate::msg::Msg> {
    use tsumugi_model::repository::{Rev, Spot};
    if let Some(m) = issue
        .members
        .iter()
        .find(|m| !m.base.is_empty() && (m.kept.is_some() || (issue.state.is_active() && m.ready)))
    {
        return Some(crate::msg::Msg::OpenDiff {
            environment: environment.clone(),
            worktree: m.path.clone(),
            spot: Spot::Stream(Rev::Base(m.base.clone())),
            neovim: false,
            line: None,
        });
    }
    issue
        .attempts
        .iter()
        .rev()
        .find_map(|a| crate::attempts::change(environment, a))
}

pub(crate) fn inspect(
    state: &mut ViewState,
    environment: EnvironmentId,
    id: String,
) -> Vec<Effect> {
    let Some((member, why)) = state
        .hosts
        .work(&environment)
        .and_then(|w| w.tree.local_issues.iter().find(|t| t.id == id && !t.hidden))
        .and_then(|t| t.orphaned().into_iter().next())
    else {
        return Vec::new();
    };
    if tsumugi_model::project::kept_unmerged(why) {
        crate::worktree::merge(state, &tree::nav::Item::Task(environment, id))
    } else {
        vec![Effect::WorktreeInspect {
            environment,
            path: member.path.clone(),
        }]
    }
}

fn labels(
    facts: &tsumugi_protocol::TreeWork,
    environment: &EnvironmentId,
    workspace: &tsumugi_model::WorkspaceNode,
    worktree: &tsumugi_model::WorktreeNode,
    session: &Session,
    task: Option<&tsumugi_model::LocalIssue>,
) -> (String, String) {
    let path = &worktree.worktree.path;
    let bot = tsumugi_model::bot::running_as(&facts.projects, &facts.local_issues, session)
        .or_else(|| {
            facts
                .projects
                .iter()
                .flat_map(|p| &p.bots)
                .find(|b| !b.home.as_os_str().is_empty() && path.starts_with(&b.home))
        });
    let owner = task
        .and_then(|t| t.project.as_ref())
        .or_else(|| bot.map(|b| &b.project));
    let project = facts
        .projects
        .iter()
        .find(|p| match owner {
            Some(id) => &p.id == id,
            None => p
                .repositories
                .iter()
                .any(|r| r.path == workspace.root && r.is_in(environment, environment)),
        })
        .map(|p| p.name.clone())
        .unwrap_or_else(|| {
            if owner.is_some() || task.is_some() {
                "Project".into()
            } else {
                workspace.name.clone()
            }
        });
    let mut labels = Vec::new();
    if let Some(b) = bot {
        labels.push(b.name.clone());
    }
    if let Some(t) = task {
        labels.push(format!("#{} {}", t.number, t.title));
    }
    if labels.is_empty() {
        labels.push(
            worktree
                .worktree
                .branch
                .clone()
                .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_default(),
        );
    }
    (project, labels.join(" · "))
}

fn progress(
    facts: &tsumugi_protocol::TreeWork,
    details: &tsumugi_protocol::DetailsWork,
    path: &std::path::Path,
    session: &Session,
) -> String {
    let mut progress = Vec::new();
    if let Some(entries) = details
        .sessions
        .get(&session.id)
        .and_then(|r| r.timeline.as_ref())
    {
        let timeline = tsumugi_model::timeline::Timeline::replay(entries);
        if let Some(top) = timeline.current() {
            progress.push(short(&timeline.working(&top.id).unwrap_or(top).title));
        }
    }
    use tsumugi_model::repository::{Listing, Rev, Spot};
    if let Some(Ok(Listing::Files(files))) = details
        .repository(path, &Spot::Files(Rev::WorkingCopy))
        .map(|r| &r.listing)
    {
        progress.push(format!("{} changed", files.len()));
    }
    if let Some(diff) = facts.standings.get(path) {
        progress.push(format!("+{} −{}", diff.added, diff.removed));
    }
    progress.join(" · ")
}

fn reasons(
    session: &Session,
    standing: &Standing,
    task: Option<&tsumugi_model::LocalIssue>,
    read: Option<&tsumugi_protocol::TranscriptRead>,
) -> Option<String> {
    let mut reasons = Vec::new();
    let status = session
        .status_message
        .as_deref()
        .filter(|m| !m.trim().is_empty());
    match standing.asks {
        Some(Asks::Dialog(_)) => reasons.push(short(status.unwrap_or(&standing.tip))),
        Some(Asks::Reply) => reasons.push(standing.tip.clone()),
        None if standing.word == "failed" => {
            let error = read
                .and_then(|r| {
                    r.messages
                        .iter()
                        .rev()
                        .take_while(|m| m.role != Role::User)
                        .find(|m| m.turn_error)
                })
                .map(|m| m.text.as_str());
            reasons.push(short(
                error
                    .or(status)
                    .or_else(|| task.and_then(|t| t.error.as_deref()))
                    .unwrap_or(&standing.tip),
            ));
        }
        None => {}
    }
    let orphan = task.filter(|t| t.is_orphan());
    if let Some(t) = orphan {
        reasons.push(t.standing().into());
    }
    (!reasons.is_empty()).then(|| reasons.join(" · "))
}

/// The last words of the user and of the agent in what its conversation
/// read, where the host reads it.
fn said(read: Option<&tsumugi_protocol::TranscriptRead>) -> (Option<String>, Option<String>) {
    let Some(read) = read else {
        return (None, None);
    };
    let last = |role: Role| {
        read.messages
            .iter()
            .rev()
            .find(|m| {
                m.role == role
                    && !m.turn_error
                    && !m.thinking
                    && m.tool.is_none()
                    && !m.text.trim().is_empty()
            })
            .map(|m| short(&m.text))
    };
    (last(Role::User), last(Role::Assistant))
}

/// `text` on one line, cut to what a card keeps.
fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(SAID) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

/// `cards` with each opened session under the card of the session that
/// opened it, however far back: the cards left, each with its family. One
/// whose opener is not listed keeps a card of its own.
fn group(hosts: &Hosts, cards: Vec<Card>) -> Vec<(Card, Vec<Card>)> {
    let mut opener: BTreeMap<Key, Key> = BTreeMap::new();
    let mut delegated: BTreeMap<(EnvironmentId, tsumugi_model::SessionId), Key> = BTreeMap::new();
    let mut parents: BTreeMap<Key, tsumugi_model::SessionId> = BTreeMap::new();
    for (environment, host) in hosts.each() {
        let Some(work) = host.work.as_ref() else {
            continue;
        };
        for (_, session) in tree::listed(Some(work)).sessions() {
            let key = (environment.clone(), session.id.clone());
            if let Some(id) = session.delegation {
                delegated.insert((environment.clone(), id), key.clone());
            }
            if let Some(parent) = session.grouping_parent() {
                parents.insert(key, parent);
            }
        }
    }
    for (key, parent) in &parents {
        if let Some(from) = delegated.get(&(key.0.clone(), *parent))
            && from != key
        {
            opener.insert(key.clone(), from.clone());
        }
    }
    let root_of = |key: &Key| {
        let mut at = key.clone();
        for _ in 0..opener.len() {
            let Some(up) = opener.get(&at) else { return at };
            at = up.clone();
        }
        if opener.contains_key(&at) {
            key.clone()
        } else {
            at
        }
    };
    let mut families: BTreeMap<Key, Vec<Card>> = BTreeMap::new();
    let mut roots = Vec::new();
    for card in cards {
        let key = card.key();
        let root = root_of(&key);
        if root == key || !opener.contains_key(&key) {
            roots.push(card);
        } else {
            families.entry(root).or_default().push(card);
        }
    }
    roots
        .into_iter()
        .map(|card| {
            let members = families.remove(&card.key()).unwrap_or_default();
            (card, members)
        })
        .collect()
}

/// Where the card by `key` is: its lane's place among `lanes`, and its row.
fn locate(lanes: &[LaneCards], key: &Key) -> Option<(usize, usize)> {
    lanes.iter().enumerate().find_map(|(lane, l)| {
        l.cards
            .iter()
            .position(|c| &c.key() == key)
            .map(|row| (lane, row))
    })
}

/// The card nearest `at`: in its lane at its row or the last before it, or
/// else in the lane nearest to it that holds any.
fn near(lanes: &[LaneCards], at: (usize, usize)) -> Option<(Key, (usize, usize))> {
    let lane = (0..lanes.len())
        .filter(|l| !lanes[*l].cards.is_empty())
        .min_by_key(|l| l.abs_diff(at.0))?;
    let row = at.1.min(lanes[lane].cards.len() - 1);
    Some((lanes[lane].cards[row].key(), (lane, row)))
}

/// `set` without `value`, or with it where it was not in.
pub(crate) fn toggle<T: Ord>(set: &mut BTreeSet<T>, value: T) {
    if !set.remove(&value) {
        set.insert(value);
    }
}

impl BoardView {
    /// Put the cursor on the card of the session, where it is listed.
    pub(crate) fn select(&mut self, environment: EnvironmentId, id: String) {
        self.selected = Some((environment, id));
    }
}

/// `values` with the one after `current` chosen alone, going round to none.
fn cycle<T: Ord + Clone>(values: &[T], current: &BTreeSet<T>) -> BTreeSet<T> {
    let at = match current.iter().next() {
        Some(first) if current.len() == 1 => values.iter().position(|v| v == first),
        _ => return values.first().cloned().into_iter().collect(),
    };
    at.and_then(|at| values.get(at + 1))
        .cloned()
        .into_iter()
        .collect()
}

/// Do what a board action asks; none for an action that is not one.
pub(crate) fn act(state: &mut ViewState, action: &Action) -> Option<Vec<Effect>> {
    if !matches!(
        action,
        Action::BoardOpen
            | Action::BoardLeft
            | Action::BoardRight
            | Action::BoardDown
            | Action::BoardUp
            | Action::BoardFirst
            | Action::BoardLast
            | Action::BoardEnter
            | Action::BoardIdle
            | Action::BoardGroup
            | Action::BoardExpand
            | Action::BoardProject
            | Action::BoardState
            | Action::BoardClear
            | Action::BoardSearch
    ) {
        return None;
    }
    let mut effects = Vec::new();
    match action {
        Action::BoardOpen => {
            let environment = state.hosts.environment.clone();
            state.content.windows.open(Tab::Board(environment));
            state.content.focus = crate::content::Area::Console;
        }
        Action::BoardIdle => state.board.show_idle = !state.board.show_idle,
        Action::BoardGroup => state.board.group = !state.board.group,
        Action::BoardExpand if state.board.tasks => {
            if let Some((environment, id)) = state.board.selected.clone()
                && let Some(msg) = state
                    .hosts
                    .work(&environment)
                    .and_then(|w| w.tree.local_issues.iter().find(|t| t.id == id))
                    .and_then(|t| review(&environment, t))
            {
                return Some(crate::update::update(state, msg));
            }
        }
        Action::BoardExpand => {
            if let Some(key) = state.board.selected.clone()
                && !state.board.expanded.remove(&key)
            {
                state.board.expanded.insert(key);
            }
        }
        Action::BoardProject => {
            let names: Vec<_> = state
                .board
                .projects(&state.hosts, &state.tree.completions)
                .into_iter()
                .map(|p| p.name)
                .collect();
            state.board.projects = cycle(&names, &state.board.projects);
        }
        Action::BoardState => {
            let lanes = state.board.columns();
            state.board.states = cycle(&lanes, &state.board.states);
        }
        Action::BoardClear => {
            state.board.query.clear();
            state.board.projects.clear();
            state.board.states.clear();
        }
        Action::BoardSearch => effects.push(Effect::BoardSearch(true)),
        Action::BoardEnter => {
            if let Some((environment, id)) = state.board.selected.clone() {
                if state.board.tasks {
                    return Some(crate::local_issues::show_issue(state, environment, id));
                }
                return Some(crate::content::open_row(
                    state,
                    tree::nav::Item::Session(environment, id),
                    Some(Opening::Existing),
                    true,
                ));
            }
        }
        _ => {
            let lanes = state.board.lanes(&state.hosts, &state.tree.completions);
            let at = state
                .board
                .selected
                .as_ref()
                .and_then(|key| locate(&lanes, key))
                .unwrap_or(state.board.fallback);
            let to = match action {
                Action::BoardDown | Action::BoardUp | Action::BoardFirst | Action::BoardLast => {
                    lanes.get(at.0).filter(|l| !l.cards.is_empty()).map(|l| {
                        let last = l.cards.len() - 1;
                        let row = match action {
                            Action::BoardDown => (at.1 + 1).min(last),
                            Action::BoardUp => at.1.saturating_sub(1),
                            Action::BoardLast => last,
                            _ => 0,
                        };
                        (at.0, row)
                    })
                }
                // The next lane that holds a card, at the row the cursor
                // is on or the last it has.
                _ => {
                    let towards: Vec<usize> = if *action == Action::BoardRight {
                        (at.0 + 1..lanes.len()).collect()
                    } else {
                        (0..at.0).rev().collect()
                    };
                    towards
                        .into_iter()
                        .find(|l| !lanes[*l].cards.is_empty())
                        .map(|l| (l, at.1.min(lanes[l].cards.len() - 1)))
                }
            };
            if let Some((lane, row)) = to
                && let Some(card) = lanes.get(lane).and_then(|l| l.cards.get(row))
            {
                state.board.selected = Some(card.key());
                state.board.fallback = (lane, row);
            }
        }
    }
    let (hosts, completions) = (&state.hosts, &state.tree.completions);
    state.board.sync(hosts, completions);
    Some(effects)
}

#[cfg(test)]
mod tests;
