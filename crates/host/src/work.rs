//! The work host: the work it holds, and how it answers the requests of
//! each window that shows it.

use std::collections::{BTreeMap, BTreeSet};

use std::path::PathBuf;
use std::time::Instant;

use tokio::sync::{mpsc, watch};
use tsumugi_model::{Agent, Session, State, TerminalProgram, TerminalSession};
use tsumugi_protocol::{
    AgentFacts, AgentsWork, Change, ConfigWork, DetailsChange, DetailsWork, Event, HomeChatAddress,
    ISSUE_HIDE, PULL_REQUEST_COMMENTS, PastChange, PickChange, PlaceChange, PromptChange,
    QUESTION_STATES, RepositoryRead, Request, SESSION_STATES, SPOKEN, SUGGESTIONS, SessionRead,
    SessionState, Sight, TIDY_SCHEDULE, TRANSCRIPT_APPEND, TreeChange, TreeWork, Version,
    WorkPatch, WorkSnapshot, agree,
};

mod reading;
mod session_questions;
use crate::processes::Target;
use session_questions::SessionQuestion;

/// Everything the host holds of the work.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Work(WorkSnapshot);

impl Work {
    /// The work as a window is first shown it.
    pub fn snapshot(&self) -> WorkSnapshot {
        self.0.clone()
    }

    /// The work before anything is read but the configuration, with what
    /// the agents' adapters tell of them.
    pub fn configured(config: ConfigWork) -> Self {
        Self(WorkSnapshot {
            agents: agent_facts(),
            config,
            ..WorkSnapshot::default()
        })
    }

    pub fn details(&self) -> &DetailsWork {
        &self.0.details
    }

    pub(crate) fn session_read(&self, id: &str) -> Option<&SessionRead> {
        self.details().sessions.get(id)
    }

    fn active(&self) -> bool {
        self.tree().listed.as_ref().is_some_and(|listed| {
            listed.tree.sessions().any(|(_, session)| {
                session.rest.is_none()
                    && matches!(
                        session.state,
                        State::Starting | State::Working | State::Background
                    )
            })
        })
    }

    pub fn tree(&self) -> &TreeWork {
        &self.0.tree
    }

    pub(crate) fn pick(&self) -> &tsumugi_protocol::PickWork {
        &self.0.pick
    }

    pub(crate) fn profile_models(&self) -> &[tsumugi_model::ProfileModels] {
        &self.0.profile_models
    }

    /// The work with `change` made; whether that changed it.
    fn apply(&mut self, change: Change) -> bool {
        self.0.apply(change)
    }

    /// The work a window that shows nothing yet is first sent: what every
    /// window is sent whatever it shows, and nothing read for what another
    /// window shows or asked.
    fn common(&self) -> Work {
        // What is read for one window can be large: it is not even copied.
        let (details, tree) = (&self.0.details, &self.0.tree);
        Work(WorkSnapshot {
            seq: self.0.seq,
            agents: self.0.agents.clone(),
            profile_models: self.0.profile_models.clone(),
            pull_request_inbox: self.0.pull_request_inbox.clone(),
            details: DetailsWork {
                estimates: details.estimates.clone(),
                sessions: BTreeMap::new(),
                repositories: BTreeMap::new(),
                task_usage: BTreeMap::new(),
                usage: details.usage.clone(),
                unavailable: details.unavailable.clone(),
                system: None,
            },
            tree: TreeWork {
                shell_busy: tree.shell_busy.clone(),
                local_issues: tree.local_issues.clone(),
                linked_pulls: tree.linked_pulls.clone(),
                projects: tree.projects.clone(),
                syncs: tree.syncs.clone(),
                resources: tree.resources.clone(),
                saved_commands: tree.saved_commands.clone(),
                layout_templates: tree.layout_templates.clone(),
                checkpoints: tree.checkpoints.clone(),
                schedules: tree.schedules.clone(),
                reports: tree.reports.clone(),
                notices: tree.notices.clone(),
                waits: tree.waits.clone(),
                replies: tree.replies.clone(),
                held_starts: tree.held_starts.clone(),
                listed: tree.listed.clone(),
                failing: tree.failing.clone(),
                marks: BTreeMap::new(),
                standings: tree.standings.clone(),
                entries: BTreeMap::new(),
                github: tree.github.clone(),
            },
            config: self.0.config.clone(),
            ..WorkSnapshot::default()
        })
    }

    fn pull_request_comment_states(&self) -> Vec<tsumugi_protocol::PullRequestCommentSummary> {
        self.0
            .pull_request_inbox
            .iter()
            .filter(|row| row.pending > 0)
            .cloned()
            .collect()
    }

    fn home_chat(&self, session: &Session) -> Option<HomeChatAddress> {
        let bot = session.home_chat.as_deref()?;
        self.0
            .tree
            .projects
            .iter()
            .filter(|project| !project.archived)
            .find(|project| project.bots.iter().any(|b| b.id == bot))
            .map(|project| HomeChatAddress {
                project: project.id.clone(),
                bot: bot.into(),
            })
    }

    fn session_states(&self) -> Option<Vec<SessionState>> {
        let listed = self.0.tree.listed.as_ref()?;
        let mut sessions: Vec<_> = listed
            .tree
            .sessions()
            .map(|(_, session)| SessionState {
                auto_nudge_notice: tsumugi_model::Notice::auto_nudge_id(
                    &self.0.tree.notices,
                    &session.id,
                ),
                id: session.id.clone(),
                name: session.name.clone(),
                state: session.state.clone(),
                rest: session.rest,
                wait: self
                    .0
                    .tree
                    .waits
                    .get(&session.id)
                    .copied()
                    .filter(|_| session.rest.is_none()),
                reply: self.0.tree.replies.as_ref().and_then(|replies| {
                    (session.state == State::Done && session.rest.is_none())
                        .then(|| replies.contains(&session.id))
                }),
                parent: if session.home_chat.is_some() {
                    None
                } else {
                    listed
                        .tree
                        .holder(session)
                        .or_else(|| listed.tree.opener(session))
                        .map(|parent| parent.id.clone())
                },
                consulting_for: listed.tree.consulting_for(session).map(|s| s.id.clone()),
                requester: session.requester.clone(),
                question: None,
                question_agent: None,
                home_chat: self.home_chat(session),
                started_as: session.started_as.clone(),
            })
            .collect();
        sessions.sort_by(|a, b| a.id.cmp(&b.id));
        Some(sessions)
    }
}

/// What each agent's adapter tells of it.
fn agent_facts() -> AgentsWork {
    let agents = Agent::ALL
        .into_iter()
        .map(|agent| {
            let adapter = tsumugi_agents::adapter(agent);
            AgentFacts {
                agent,
                program: adapter.program(),
                usage_url: adapter.usage_url().map(String::from),
                usage_limits: adapter.capabilities().usage_limits,
            }
        })
        .collect();
    AgentsWork { agents }
}

/// A window the host serves, by the number its connection was given.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(pub u64);

/// An event, with the window it is for.
pub type Sent = (WindowId, Event);

/// A window's request for the prompts an agent kept as sent in a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryAsk {
    pub window: WindowId,
    pub asked: u64,
    pub agent: Agent,
    pub home: Option<PathBuf>,
    pub project: PathBuf,
}

/// A window drew the screen of `session`, whose prompt goes to `agent`,
/// anew.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redrawn {
    pub window: WindowId,
    pub session: String,
    pub agent: Agent,
}

/// What a window shows, with the session it shows as the host lists it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    /// What the ports are read of for a window that lists every one's.
    pub port_targets: Vec<Target>,
    /// Shells to sample even when no window has the process list open.
    pub shells: Vec<Target>,
    pub sight: Sight,
    pub session: Option<Session>,
    /// Distinguishes new or reopened views of data a watcher already read.
    pub conversation_sight: u64,
    pub repository_sight: u64,
    pub picker_sight: u64,
}

/// What the host holds for one window: the work as that window was sent
/// it, what it shows, and when it last saw the user type into each
/// session.
#[derive(Debug, Clone, Default)]
struct Shown {
    declares_commands: bool,
    accepts_layout: bool,
    work: Work,
    seen: Seen,
    inputs: BTreeMap<u128, u64>,
    /// Whether the window can read a memory tidy among the schedules.
    reads_tidy: bool,
    reads_bot_schedules: bool,
    reads_layout_templates: bool,
    reads_once_schedules: bool,
    /// Whether the window can tell the issues taken off the lists, which are
    /// left out of what it is sent when it cannot.
    reads_hidden: bool,
    /// Whether the window can take in what a transcript gained instead of
    /// the transcript whole.
    reads_appends: bool,
    /// Whether the window can read the suggested prompts of a session, which
    /// are left out of what it is sent when it cannot.
    reads_suggestions: bool,
    reads_turn_snapshots: bool,
    /// Whether the window can read the rollup of a session's timeline, which
    /// is left out of what it is sent when it cannot.
    reads_rollup: bool,
    /// Whether the window can read the request of a session's permission
    /// dialog, which is left out of what it is sent when it cannot.
    reads_permission: bool,
    reads_session_usage: bool,
    reads_estimates: bool,
    reads_shell_activity: bool,
    reads_question: bool,
    reads_linked_pulls: bool,
    reads_pull_request_comments: bool,
    reads_held_starts: bool,
    reads_ended_codes: bool,
}

impl Shown {
    /// What a window that speaks `version` is first sent.
    fn new(mut work: Work, version: Version) -> Self {
        let reads_shell_activity = version >= tsumugi_protocol::SHELL_ACTIVITY;
        if !reads_shell_activity {
            work.0.tree.shell_busy.clear();
        }
        let reads_estimates = version >= tsumugi_protocol::USAGE_ESTIMATES;
        if !reads_estimates {
            work.0.details.estimates.clear();
        }
        let reads_pull_request_comments = version >= PULL_REQUEST_COMMENTS;
        if !reads_pull_request_comments {
            work.0.pull_request_inbox.clear();
        }
        let reads_linked_pulls = version >= tsumugi_protocol::PULL_REQUEST_HANDOFF;
        if !reads_linked_pulls {
            work.0.tree.linked_pulls.clear();
        }
        let reads_held_starts = version >= tsumugi_protocol::HELD_STARTS;
        if !reads_held_starts {
            work.0.tree.held_starts.clear();
        }
        let reads_tidy = version >= TIDY_SCHEDULE;
        let reads_bot_schedules = version >= tsumugi_protocol::BOT_SCHEDULE;
        let reads_layout_templates = version >= tsumugi_protocol::LAYOUT_TEMPLATES;
        if !reads_layout_templates {
            work.0.tree.layout_templates.clear();
        }
        let reads_once_schedules = version >= tsumugi_protocol::ONCE_SCHEDULE;
        readable_schedules(
            &mut work.0.tree.schedules,
            reads_tidy,
            reads_bot_schedules,
            reads_once_schedules,
        );
        let reads_hidden = version >= ISSUE_HIDE;
        if !reads_hidden {
            unlist_hidden(&mut work.0.tree.local_issues);
        }
        let reads_suggestions = version >= SUGGESTIONS;
        let reads_turn_snapshots = version >= tsumugi_protocol::TURN_SNAPSHOTS;
        let reads_permission = version >= tsumugi_protocol::PERMISSION_ANSWER;
        let reads_question = version >= tsumugi_protocol::QUESTION_DETAILS;
        let reads_ended_codes = version >= tsumugi_protocol::ENDED_SESSIONS;
        for read in work.0.details.sessions.values_mut() {
            if !reads_question {
                read.question = None;
            }
            if !reads_permission {
                read.permission = None;
            }
            if !reads_suggestions {
                read.suggestions = None;
            }
            if !reads_turn_snapshots {
                read.turn_snapshots = None;
            }
            if !reads_ended_codes {
                read.ended_codes.clear();
            }
        }
        Self {
            work,
            accepts_layout: version >= tsumugi_protocol::WINDOW_LAYOUT,
            declares_commands: version >= tsumugi_protocol::WINDOW_COMMANDS,
            reads_tidy,
            reads_bot_schedules,
            reads_layout_templates,
            reads_once_schedules,
            reads_hidden,
            reads_appends: version >= TRANSCRIPT_APPEND,
            reads_suggestions,
            reads_turn_snapshots,
            reads_rollup: version >= tsumugi_protocol::TIMELINE_ROLLUP,
            reads_permission,
            reads_estimates,
            reads_shell_activity,
            reads_session_usage: version >= tsumugi_protocol::SESSION_USAGE,
            reads_question,
            reads_linked_pulls,
            reads_pull_request_comments,
            reads_held_starts,
            reads_ended_codes,
            ..Self::default()
        }
    }
}

/// Keep only the schedules whose target and cadence the peer can decode.
fn readable_schedules(
    schedules: &mut Vec<tsumugi_model::Schedule>,
    reads_tidy: bool,
    reads_bot_schedules: bool,
    reads_once_schedules: bool,
) {
    schedules.retain(|s| {
        (reads_once_schedules || !matches!(s.cadence, tsumugi_model::Cadence::Once { .. }))
            && match s.target {
                tsumugi_model::ScheduleTarget::Tidy { .. } => reads_tidy,
                tsumugi_model::ScheduleTarget::Bot { .. } => reads_bot_schedules,
                _ => true,
            }
    });
}

/// Take from `issues` the ones taken off the lists. A window older than
/// [`ISSUE_HIDE`] cannot tell them by their flag, and would list them.
fn unlist_hidden(issues: &mut Vec<tsumugi_model::LocalIssue>) {
    issues.retain(|issue| !issue.hidden);
}

#[derive(Debug)]
pub struct Host {
    pub(crate) idle_since: Option<Instant>,
    /// What every window is sent, and what was read for what any window
    /// shows.
    work: Work,
    /// What became of the terminals since the reading that runs began.
    since: Option<reading::Since>,
    /// Each window the host serves.
    windows: BTreeMap<WindowId, Shown>,
    session_watchers: BTreeMap<WindowId, Version>,
    session_questions: BTreeMap<String, SessionQuestion>,
    question_reads: watch::Sender<u64>,
    /// What every window shows, in the order the windows came, which the
    /// host keeps read.
    seen: watch::Sender<Vec<Seen>>,
    sight_revision: u64,
    /// Raised each time a window asks for everything read again.
    again: watch::Sender<u64>,
    /// Raised each time a window asks for the sessions listed again.
    relist: watch::Sender<u64>,
    /// Raised each time a window asks for the commands `/` offers again.
    commands: watch::Sender<u64>,
    /// When the user last typed into each session any window shows, by its
    /// terminal.
    inputs: watch::Sender<BTreeMap<u128, u64>>,
    /// The histories windows ask for, and where they wait until the host's
    /// watchers start.
    history: mpsc::UnboundedSender<HistoryAsk>,
    histories: Option<mpsc::UnboundedReceiver<HistoryAsk>>,
    /// The screens windows drew anew, and where they wait until the host's
    /// watchers start.
    redrawn: mpsc::UnboundedSender<Redrawn>,
    redraws: Option<mpsc::UnboundedReceiver<Redrawn>>,
    /// What windows asked carried out in the background, each with the
    /// window that asked, and where they wait until the host's watchers
    /// start.
    jobs: mpsc::UnboundedSender<(WindowId, Request)>,
    queued: Option<mpsc::UnboundedReceiver<(WindowId, Request)>>,
    /// The terminals of the Neovims to ask to quit, and where they wait
    /// until the host's watchers start.
    quit: mpsc::UnboundedSender<u128>,
    quits: Option<mpsc::UnboundedReceiver<u128>>,
    /// The commands agents gave the browser, which windows have not answered.
    browser: std::sync::Arc<crate::browser::Relay>,
    pub(crate) layout: std::sync::Arc<crate::browser::Relay<Result<(), String>>>,
    pub(crate) pull_request_comments: std::sync::Arc<crate::pull_request_comments::Watch>,
    pub(crate) issue_publications:
        std::sync::Arc<tokio::sync::Mutex<Option<crate::local_issues::Published>>>,
    pub(crate) publications: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub(crate) usage_readings: std::sync::Arc<crate::usage_guard::Readings>,
    pub(crate) task_overlaps: BTreeMap<PathBuf, Vec<tsumugi_protocol::TaskOverlap>>,
}

impl Default for Host {
    fn default() -> Self {
        Self::new(Work::default())
    }
}

impl Host {
    pub fn new(work: Work) -> Self {
        let (jobs, queued) = mpsc::unbounded_channel();
        let (history, histories) = mpsc::unbounded_channel();
        let (redrawn, redraws) = mpsc::unbounded_channel();
        let (quit, quits) = mpsc::unbounded_channel();
        Self {
            idle_since: (!work.active()).then(Instant::now),
            work,
            since: None,
            windows: BTreeMap::new(),
            session_watchers: BTreeMap::new(),
            session_questions: BTreeMap::new(),
            question_reads: watch::Sender::new(0),
            seen: watch::Sender::new(Vec::new()),
            sight_revision: 0,
            again: watch::Sender::new(0),
            relist: watch::Sender::new(0),
            commands: watch::Sender::new(0),
            inputs: watch::Sender::new(BTreeMap::new()),
            history,
            histories: Some(histories),
            redrawn,
            redraws: Some(redraws),
            jobs,
            queued: Some(queued),
            quit,
            quits: Some(quits),
            browser: Default::default(),
            layout: Default::default(),
            pull_request_comments: Default::default(),
            usage_readings: Default::default(),
            issue_publications: Default::default(),
            publications: Default::default(),
            task_overlaps: BTreeMap::new(),
        }
    }

    /// The windows the host serves, by their numbers.
    pub(crate) fn windows(&self) -> Vec<WindowId> {
        self.windows.keys().copied().collect()
    }

    pub(crate) fn command_window(&self) -> Option<WindowId> {
        crate::window_choice::choose(self.windows.iter().map(|(&id, shown)| {
            (
                id,
                shown.declares_commands.then_some(shown.seen.sight.carries),
            )
        }))
    }

    pub(crate) fn layout_window(
        &self,
        prefers: impl Fn(&Sight) -> bool,
    ) -> Result<WindowId, String> {
        let preferred =
            crate::window_choice::choose(self.windows.iter().filter_map(|(&id, shown)| {
                let sight = &shown.seen.sight;
                (shown.declares_commands && prefers(sight)).then_some((id, Some(sight.carries)))
            }));
        let id = preferred
            .or_else(|| self.command_window())
            .ok_or("no desktop window is open")?;
        if !self.windows[&id].accepts_layout {
            return Err("please update the window to use terminal layout commands".into());
        }
        Ok(id)
    }

    pub(crate) fn browser(&self) -> std::sync::Arc<crate::browser::Relay> {
        self.browser.clone()
    }

    pub fn work(&self) -> &Work {
        &self.work
    }

    /// What every window shows, as it changes.
    pub fn seen(&self) -> watch::Receiver<Vec<Seen>> {
        self.seen.subscribe()
    }

    /// Each time a window asks for everything read again.
    pub fn again(&self) -> watch::Receiver<u64> {
        self.again.subscribe()
    }

    /// Each time a window asks for the sessions listed again.
    pub fn relist(&self) -> watch::Receiver<u64> {
        self.relist.subscribe()
    }

    /// Each time a window asks for the commands `/` offers again.
    pub fn commands_wanted(&self) -> watch::Receiver<u64> {
        self.commands.subscribe()
    }

    /// When the user last typed into each session, the latest any window
    /// said.
    pub fn inputs(&self) -> watch::Receiver<BTreeMap<u128, u64>> {
        self.inputs.subscribe()
    }

    /// The requests to carry out in the background, each with the window
    /// that asked, taken once by what carries them out.
    pub(crate) fn take_jobs(&mut self) -> Option<mpsc::UnboundedReceiver<(WindowId, Request)>> {
        self.queued.take()
    }

    /// The histories windows ask for, taken once by what reads them.
    pub(crate) fn take_histories(&mut self) -> Option<mpsc::UnboundedReceiver<HistoryAsk>> {
        self.histories.take()
    }

    /// The screens windows draw anew, taken once by what looks at them.
    pub(crate) fn take_redraws(&mut self) -> Option<mpsc::UnboundedReceiver<Redrawn>> {
        self.redraws.take()
    }

    /// The terminals of the Neovims to ask to quit, once.
    pub(crate) fn take_quits(&mut self) -> Option<mpsc::UnboundedReceiver<u128>> {
        self.quits.take()
    }

    /// List the sessions again now, as after one was ended or renamed.
    pub(crate) fn ask_relist(&self) {
        self.relist.send_modify(|n| *n += 1);
    }

    /// Read again now what the windows show, as after a process was killed.
    pub(crate) fn ask_again(&self) {
        self.again.send_modify(|n| *n += 1);
    }

    /// What the host tells the windows for `request`, which `window` asked.
    pub fn handle(&mut self, window: WindowId, request: Request) -> Vec<Sent> {
        if self.session_watchers.contains_key(&window) {
            return match request {
                Request::Ping => vec![(window, Event::Pong)],
                _ => Vec::new(),
            };
        }
        if !matches!(
            request,
            Request::Hello { .. } | Request::HelloSessionStates { .. } | Request::Ping
        ) {
            // A window that asks before it says hello is served all the
            // same, as one that shows nothing yet.
            self.shown(window);
        }
        match request {
            Request::HelloSessionStates { versions } => {
                let Some(version) =
                    agree(SPOKEN, &versions).filter(|version| *version >= SESSION_STATES)
                else {
                    return vec![(
                        window,
                        Event::Refused {
                            versions: vec![SESSION_STATES],
                        },
                    )];
                };
                self.leave(window);
                self.session_watchers.insert(window, version);
                if version >= QUESTION_STATES {
                    self.refresh_session_questions();
                }
                let mut sent = vec![
                    (window, Event::Welcome { version }),
                    (
                        window,
                        Event::SessionStates {
                            sessions: self.session_states(version),
                        },
                    ),
                ];
                if version >= PULL_REQUEST_COMMENTS {
                    sent.push((
                        window,
                        Event::PullRequestCommentStates {
                            pulls: self.work.pull_request_comment_states(),
                        },
                    ));
                }
                sent
            }
            Request::Ping => Vec::new(),
            Request::Hello { versions } => match agree(SPOKEN, &versions) {
                Some(version) => {
                    let shown = Shown::new(self.work.common(), version);
                    let snapshot = shown.work.snapshot();
                    self.windows.insert(window, shown);
                    self.publish();
                    vec![
                        (window, Event::Welcome { version }),
                        (window, Event::Snapshot(Box::new(snapshot))),
                    ]
                }
                None => vec![(
                    window,
                    Event::Refused {
                        versions: SPOKEN.to_vec(),
                    },
                )],
            },
            Request::Snapshot => {
                let snapshot = self.shown(window).work.snapshot();
                vec![(window, Event::Snapshot(Box::new(snapshot)))]
            }
            Request::Watch(sight) => self.watch(window, *sight),
            Request::WatchBarrier { asked } => vec![(
                window,
                Event::WatchBarrierAck {
                    asked,
                    seq: self.shown(window).work.0.seq,
                },
            )],
            Request::ReadAgain => {
                self.ask_again();
                Vec::new()
            }
            Request::Relist => {
                self.ask_relist();
                Vec::new()
            }
            // The connection keeps the name, knowing its environment.
            Request::Call { .. } => Vec::new(),
            job @ (Request::Stop { .. }
            | Request::Kill { .. }
            | Request::Rename { .. }
            | Request::HandBackName { .. }
            | Request::Release { .. }
            | Request::EndIdleShell { .. }
            | Request::EndTerminal { .. }
            | Request::RenameTerminal { .. }
            | Request::SetTerminalFloating { .. }
            | Request::KeepWorkspace { .. }
            | Request::DropWorkspace { .. }) => {
                // Carried out by the host's watchers; the window that
                // asked has gone when nothing takes it.
                let _ = self.jobs.send((window, job));
                Vec::new()
            }
            Request::Redrawn { session, agent } => {
                let _ = self.redrawn.send(Redrawn {
                    window,
                    session,
                    agent,
                });
                Vec::new()
            }
            Request::CommandsWanted => {
                self.commands.send_modify(|n| *n += 1);
                Vec::new()
            }
            Request::Compose {
                asked,
                agent,
                text,
                images,
            } => {
                let composed = crate::compose::compose(asked, agent, &text, &images);
                let composed = PromptChange::Composed { composed };
                self.record_for(window, [composed]).into_iter().collect()
            }
            Request::Typed { inputs } => {
                self.shown(window).inputs = inputs;
                self.publish_inputs();
                Vec::new()
            }
            Request::TerminalOpened { terminal } => self.terminal_opened(terminal),
            Request::TerminalClosed { id } => self.terminal_closed(id),
            Request::History {
                asked,
                agent,
                home,
                project,
            } => {
                let _ = self.history.send(HistoryAsk {
                    window,
                    asked,
                    agent,
                    home,
                    project,
                });
                Vec::new()
            }
            // Answered by the connection it came on, which waits for it.
            Request::Ask { .. } => Vec::new(),
        }
    }

    /// The window `window` is gone: nothing more is read for what it showed
    /// alone, and what it typed no longer counts.
    pub fn leave(&mut self, window: WindowId) {
        if self
            .session_watchers
            .remove(&window)
            .is_some_and(|v| v >= QUESTION_STATES)
            && !self.reads_session_questions()
        {
            self.session_questions.clear();
        }
        self.browser.window_left(window);
        self.layout.window_left(window);
        if self.windows.remove(&window).is_none() {
            return;
        }
        self.publish();
        self.publish_inputs();
        self.prune();
    }

    /// What the host holds for `window`, which a window that asks before it
    /// says hello comes to hold too.
    fn shown(&mut self, window: WindowId) -> &mut Shown {
        let work = &self.work;
        self.windows
            .entry(window)
            .or_insert_with(|| Shown::new(work.common(), *SPOKEN.last().unwrap()))
    }

    /// `window` shows `sight` now: what it no longer shows is dropped from
    /// its work, and from the host's once no window shows it.
    fn watch(&mut self, window: WindowId, mut sight: Sight) -> Vec<Sent> {
        let before = self.terminals_shown();
        let session = self.listed(sight.session.as_deref());
        self.sight_revision += 1;
        let revision = self.sight_revision;
        let shown = self.shown(window);
        if !shown.reads_session_usage {
            sight.task_usage = None;
        }
        if !shown.reads_linked_pulls {
            sight.linked_pulls = Default::default();
        }
        let was = &shown.seen.sight;
        if was.session != sight.session
            || was.overview != sight.overview
            || was.subagents != sight.subagents
            || was.conversations != sight.conversations
            || was.tails != sight.tails
            || was.questions != sight.questions
        {
            shown.seen.conversation_sight = revision;
        }
        if was.repositories != sight.repositories {
            shown.seen.repository_sight = revision;
        }
        if was.pick != sight.pick {
            shown.seen.picker_sight = revision;
        }
        let opened_task = sight
            .task_usage
            .as_ref()
            .filter(|_| was.task_usage != sight.task_usage)
            .cloned();
        let opened_system = !wants_system(was) && wants_system(&sight);
        if opened_system {
            // Reopening a meter needs a reading even if the value has not moved.
            shown.work.0.details.system = None;
        }
        let previous = std::mem::replace(&mut shown.seen.sight, sight);
        shown.seen.session = session;
        let mut left = left(&shown.work, &[&shown.seen.sight]);
        let sight = &self.windows[&window].seen.sight;
        if previous.pick != sight.pick
            && let Some(pick) = &sight.pick
        {
            replay_picker(&mut left, self.work.pick(), previous.pick.as_ref(), pick);
        }
        let sessions = &self.work.details().sessions;
        if previous.session != sight.session
            && let Some(id) = &sight.session
            && let Some(read) = sessions.get(id)
        {
            if let Some(context) = &read.context {
                left.push(
                    DetailsChange::Context {
                        session: id.clone(),
                        context: context.clone(),
                    }
                    .into(),
                );
            }
            let held = self.windows[&window].work.session_read(id);
            if let Some(entries) = &read.timeline
                && held.and_then(|r| r.timeline.as_ref()) != Some(entries)
            {
                left.push(
                    DetailsChange::Timeline {
                        session: id.clone(),
                        entries: entries.clone(),
                    }
                    .into(),
                );
            }
            // A window may still hold a previous rollup for a conversation.
            if held.and_then(|r| r.rollup.as_ref()) != read.rollup.as_ref() {
                left.push(
                    DetailsChange::TimelineRollup {
                        session: id.clone(),
                        rollup: read.rollup.clone(),
                    }
                    .into(),
                );
            }
        }
        for id in sight.suggestions.difference(&previous.suggestions) {
            if let Some(suggestions) = sessions.get(id).and_then(|read| read.suggestions.as_ref()) {
                left.push(
                    DetailsChange::Suggestions {
                        session: id.clone(),
                        suggestions: Some(suggestions.clone()),
                    }
                    .into(),
                );
            }
        }
        if let Some(task) = opened_task
            && let Some(usage) = self.work.details().task_usage.get(&task)
        {
            left.push(
                DetailsChange::TaskUsage {
                    task,
                    usage: Some(usage.clone()),
                }
                .into(),
            );
        }
        if opened_system && let Some(usage) = &self.work.0.details.system {
            left.push(
                DetailsChange::System {
                    usage: usage.clone(),
                }
                .into(),
            );
        }
        let sent = self.patch_window(window, left).into_iter().collect();
        self.quit_unshown(&before);
        self.publish();
        self.prune();
        sent
    }

    /// The terminals any window shows.
    fn terminals_shown(&self) -> BTreeSet<u128> {
        self.windows
            .values()
            .flat_map(|s| s.seen.sight.terminals.iter().copied())
            .collect()
    }

    /// Ask each Neovim started on a file that a window of `before` showed,
    /// and none shows now, to quit. Neither a window going nor a Neovim
    /// started on no file ends one: the user ends those.
    fn quit_unshown(&self, before: &BTreeSet<u128>) {
        let now = self.terminals_shown();
        let on_file =
            |id: &u128| {
                self.work.tree().terminals().iter().any(|t| {
                    t.id == *id && t.program == TerminalProgram::Neovim && t.file.is_some()
                })
            };
        for id in before.difference(&now).filter(|id| on_file(id)) {
            // None takes it once the watchers are gone with the host.
            let _ = self.quit.send(*id);
        }
    }

    /// Tell the watchers what every window shows now.
    fn publish(&self) {
        let mut now: Vec<Seen> = self.windows.values().map(|s| s.seen.clone()).collect();
        if let Some(window) = now.first_mut()
            && self.windows.values().any(|w| w.reads_shell_activity)
        {
            window.shells = self
                .work
                .tree()
                .terminals()
                .iter()
                .filter(|t| t.program == TerminalProgram::Shell && t.running() && !t.floating)
                .map(Target::from)
                .collect();
        }
        if let Some(window) = now.iter_mut().find(|w| every_port(&w.sight)) {
            let tree = self.work.tree();
            let running = tree.terminals().iter().filter(|t| t.running());
            window.port_targets = tree
                .sessions()
                .iter()
                .map(Target::from)
                .chain(running.map(Target::from))
                .collect();
        }
        self.seen.send_if_modified(|was| {
            let changed = *was != now;
            *was = now;
            changed
        });
    }

    /// Tell the lister the latest typing any window saw into each session.
    fn publish_inputs(&self) {
        let mut now = BTreeMap::new();
        for (id, at) in self.windows.values().flat_map(|s| &s.inputs) {
            let latest = now.entry(*id).or_insert(*at);
            *latest = (*latest).max(*at);
        }
        self.inputs.send_if_modified(|was| {
            let changed = *was != now;
            *was = now;
            changed
        });
    }

    /// Drop from the host's work what was read for what no window shows.
    fn prune(&mut self) {
        let sights: Vec<&Sight> = self.windows.values().map(|s| &s.seen.sight).collect();
        for (id, read) in &mut self.work.0.details.sessions {
            if !sights.iter().any(|s| s.session.as_ref() == Some(id)) {
                read.context = None;
            }
        }
        let pick = &mut self.work.0.pick;
        let picks = || sights.iter().filter_map(|s| s.pick.as_ref());
        pick.files
            .retain(|path, _| picks().any(|p| p.files.contains(path)));
        pick.branches
            .retain(|path, _| picks().any(|p| p.branches.contains(path)));
        pick.conversations
            .retain(|words, _| picks().any(|p| p.conversations.as_ref() == Some(words)));
        let left = left(&self.work, &sights);
        self.patch_shared(left);
    }

    /// The session listed by `id`.
    fn listed(&self, id: Option<&str>) -> Option<Session> {
        let id = id?;
        self.work
            .tree()
            .sessions()
            .iter()
            .find(|s| s.id == id)
            .cloned()
    }

    /// The window `window` opened `terminal`, which every window sees in
    /// its tree at once rather than when the sessions are next listed.
    pub fn terminal_opened(&mut self, terminal: TerminalSession) -> Vec<Sent> {
        let id = terminal.id;
        if let Some(since) = &mut self.since {
            since.opened(&terminal);
        }
        self.terminals(|terminals| {
            if !terminals.iter().any(|t| t.id == id) {
                terminals.push(terminal.clone());
            }
        })
    }

    /// The terminal `id` ended, which every window's tree leaves out at
    /// once.
    pub fn terminal_closed(&mut self, id: u128) -> Vec<Sent> {
        if let Some(since) = &mut self.since {
            since.closed(id);
        }
        self.terminals(|terminals| terminals.retain(|t| t.id != id))
    }

    /// The terminals listed as `change` leaves them, placed in every
    /// window's tree.
    fn terminals(&mut self, change: impl Fn(&mut Vec<TerminalSession>)) -> Vec<Sent> {
        let placed = |work: &Work| {
            let mut listed = work.tree().listed.clone().unwrap_or_default();
            change(&mut listed.terminals);
            listed.tree = listed.tree.with_terminals(&listed.terminals);
            Change::from(TreeChange::Listed { listed })
        };
        let shared = placed(&self.work);
        self.patch_shared(vec![shared]);
        self.publish();
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        ids.into_iter()
            .filter_map(|id| {
                let change = placed(&self.windows[&id].work);
                self.patch_window(id, vec![change])
            })
            .collect()
    }

    /// The host read `changes`: each window is sent, as its next patch,
    /// those of what it shows that change its work. What was read for a
    /// session or worktree no window shows any longer is dropped.
    pub fn record<C: Into<Change>>(&mut self, changes: impl IntoIterator<Item = C>) -> Vec<Sent> {
        self.record_to(changes, |_| true)
    }

    /// As [`Host::record`], for the windows whose sight `to` takes alone.
    pub fn record_to<C: Into<Change>>(
        &mut self,
        changes: impl IntoIterator<Item = C>,
        to: impl Fn(&Sight) -> bool,
    ) -> Vec<Sent> {
        let changes: Vec<Change> = changes
            .into_iter()
            .map(Into::into)
            .inspect(|change| {
                if matches!(
                    change,
                    Change::Tree(
                        TreeChange::Projects { .. }
                            | TreeChange::Resources { .. }
                            | TreeChange::SavedCommands { .. }
                            | TreeChange::LayoutTemplates { .. }
                            | TreeChange::Checkpoints { .. }
                            | TreeChange::Schedules { .. }
                    )
                ) {
                    self.publications
                        .fetch_add(1, std::sync::atomic::Ordering::Release);
                }
            })
            .collect();
        let shared: Vec<Change> = changes
            .iter()
            .filter(|c| {
                common(c)
                    || self
                        .windows
                        .values()
                        .any(|w| to(&w.seen.sight) && in_sight(c, &w.seen.sight))
            })
            .cloned()
            .collect();
        let relisted = shared
            .iter()
            .any(|c| matches!(c, Change::Tree(TreeChange::Listed { .. })));
        let waits_changed = shared
            .iter()
            .any(|c| matches!(c, Change::Tree(TreeChange::Waits { .. })));
        let held_changed = shared
            .iter()
            .any(|c| matches!(c, Change::Tree(TreeChange::HeldStarts { .. })));
        let questions_changed = self.reads_session_questions()
            && changes
                .iter()
                .any(|change| matches!(change, Change::Details(DetailsChange::Question { .. })));
        let notices_changed = shared
            .iter()
            .any(|c| matches!(c, Change::Tree(TreeChange::Notices { .. })));
        let previous_states = (!self.session_watchers.is_empty()
            && (relisted || waits_changed || questions_changed || held_changed || notices_changed))
            .then(|| self.session_states(tsumugi_protocol::AUTO_NUDGE));
        let before_comments = (self
            .session_watchers
            .values()
            .any(|v| *v >= PULL_REQUEST_COMMENTS)
            && shared
                .iter()
                .any(|c| matches!(c, Change::PullRequestInbox(_))))
        .then(|| self.work.pull_request_comment_states());
        self.patch_shared(shared);
        if (relisted || waits_changed) && self.reads_session_questions() {
            self.refresh_session_questions();
        }
        if questions_changed {
            for change in &changes {
                if let Change::Details(DetailsChange::Question { session, question }) = change {
                    self.reuse_session_question(session, question.as_ref());
                }
            }
        }
        if relisted {
            self.relisted();
        }
        let ids: Vec<WindowId> = self
            .windows
            .iter()
            .filter(|(_, w)| to(&w.seen.sight))
            .map(|(id, _)| *id)
            .collect();
        let mut sent: Vec<_> = ids
            .into_iter()
            .filter_map(|id| {
                let sight = &self.windows[&id].seen.sight;
                let shown = changes
                    .iter()
                    .filter(|c| in_sight(c, sight))
                    .cloned()
                    .collect();
                self.patch_window(id, shown)
            })
            .collect();
        if let Some(before) = previous_states {
            sent.extend(self.session_state_updates(before));
        }
        if let Some(before) = before_comments {
            let pulls = self.work.pull_request_comment_states();
            if pulls != before {
                sent.extend(
                    self.session_watchers
                        .iter()
                        .filter(|(_, v)| **v >= PULL_REQUEST_COMMENTS)
                        .map(|(&window, _)| {
                            (
                                window,
                                Event::PullRequestCommentStates {
                                    pulls: pulls.clone(),
                                },
                            )
                        }),
                );
            }
        }
        sent
    }

    /// `changes` read for what `window` alone asked, as its next patch.
    pub fn record_for<C: Into<Change>>(
        &mut self,
        window: WindowId,
        changes: impl IntoIterator<Item = C>,
    ) -> Option<Sent> {
        self.patch_window(window, changes.into_iter().map(Into::into).collect())
    }

    /// The session each window shows, as the sessions are listed now.
    fn relisted(&mut self) {
        if self.work.active() {
            self.idle_since = None;
        } else {
            self.idle_since.get_or_insert_with(Instant::now);
        }
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        for id in ids {
            let shows = self.windows[&id].seen.sight.session.clone();
            let session = self.listed(shows.as_deref());
            if let Some(shown) = self.windows.get_mut(&id) {
                shown.seen.session = session;
            }
        }
        self.publish();
    }

    /// `changes` made to the host's work.
    fn patch_shared(&mut self, changes: Vec<Change>) {
        let mut changed = false;
        for change in changes {
            changed |= self.work.apply(change);
        }
        if changed {
            self.work.0.seq = self.work.0.seq.next();
        }
    }

    /// `changes` made to the work `window` was sent, those that change it
    /// as its next patch.
    fn patch_window(&mut self, window: WindowId, changes: Vec<Change>) -> Option<Sent> {
        let shown = self.windows.get_mut(&window)?;
        let reads_tidy = shown.reads_tidy;
        let reads_bot_schedules = shown.reads_bot_schedules;
        let reads_layout_templates = shown.reads_layout_templates;
        let reads_once_schedules = shown.reads_once_schedules;
        let reads_hidden = shown.reads_hidden;
        let reads_appends = shown.reads_appends;
        let reads_suggestions = shown.reads_suggestions;
        let reads_turn_snapshots = shown.reads_turn_snapshots;
        let reads_rollup = shown.reads_rollup;
        let reads_permission = shown.reads_permission;
        let reads_estimates = shown.reads_estimates;
        let reads_shell_activity = shown.reads_shell_activity;
        let reads_session_usage = shown.reads_session_usage;
        let reads_question = shown.reads_question;
        let reads_linked_pulls = shown.reads_linked_pulls;
        let reads_pull_request_comments = shown.reads_pull_request_comments;
        let reads_held_starts = shown.reads_held_starts;
        let reads_ended_codes = shown.reads_ended_codes;
        let tails = &shown.seen.sight.tails;
        let work = &mut shown.work;
        let changes: Vec<Change> = changes
            .into_iter()
            .filter(|change| {
                reads_layout_templates
                    || !matches!(change, Change::Tree(TreeChange::LayoutTemplates { .. }))
            })
            .filter(|change| {
                reads_pull_request_comments || !matches!(change, Change::PullRequestInbox(_))
            })
            .filter(|change| {
                reads_shell_activity
                    || !matches!(change, Change::Tree(TreeChange::ShellActivity { .. }))
            })
            .filter(|change| {
                reads_held_starts || !matches!(change, Change::Tree(TreeChange::HeldStarts { .. }))
            })
            .filter(|change| {
                reads_linked_pulls
                    || !matches!(change, Change::Tree(TreeChange::LinkedPulls { .. }))
            })
            .filter(|change| {
                reads_suggestions
                    || !matches!(change, Change::Details(DetailsChange::Suggestions { .. }))
            })
            .filter(|change| {
                reads_turn_snapshots
                    || !matches!(change, Change::Details(DetailsChange::TurnSnapshots { .. }))
            })
            .filter(|change| {
                reads_ended_codes
                    || !matches!(change, Change::Details(DetailsChange::EndedCodes { .. }))
            })
            .filter(|change| {
                reads_permission
                    || !matches!(change, Change::Details(DetailsChange::Permission { .. }))
            })
            .filter(|change| {
                reads_question || !matches!(change, Change::Details(DetailsChange::Question { .. }))
            })
            .filter(|change| {
                reads_rollup
                    || !matches!(
                        change,
                        Change::Details(DetailsChange::TimelineRollup { .. })
                    )
            })
            .filter(|change| {
                reads_estimates
                    || !matches!(change, Change::Details(DetailsChange::UsageEstimate { .. }))
            })
            .filter(|change| {
                reads_session_usage
                    || !matches!(change, Change::Details(DetailsChange::TaskUsage { .. }))
            })
            .map(|mut change| {
                if !reads_session_usage
                    && let Change::Details(DetailsChange::Conversation { conversation, .. }) =
                        &mut change
                {
                    conversation.stats.token_pricing = None;
                    if let Some(tokens) = &mut conversation.stats.tokens {
                        tokens.cached = Some(tokens.cached.unwrap_or_default());
                        tokens.cache_write = None;
                    }
                }
                if let Change::Tree(TreeChange::Schedules { schedules, .. }) = &mut change {
                    readable_schedules(
                        schedules,
                        reads_tidy,
                        reads_bot_schedules,
                        reads_once_schedules,
                    );
                }
                if let (false, Change::Tree(TreeChange::LocalIssues { issues })) =
                    (reads_hidden, &mut change)
                {
                    unlist_hidden(issues);
                }
                change
            })
            .filter_map(|mut change| {
                if let Change::Details(DetailsChange::Transcript {
                    session,
                    transcript,
                }) = &mut change
                    && let Some(&tail) = tails.get(session)
                {
                    let held = work.0.details.sessions.get(session);
                    let held = held.and_then(|s| s.transcript.as_ref());
                    *transcript = tailed(session, held, transcript, tail);
                }
                // What the window is sent is what it needs of the change to
                // hold the same as the host does.
                if let Change::Details(DetailsChange::Transcript {
                    session,
                    transcript,
                }) = &change
                    && let Some(held) = work
                        .0
                        .details
                        .sessions
                        .get(session)
                        .and_then(|s| s.transcript.as_ref())
                {
                    if held == transcript {
                        return None;
                    }
                    if reads_appends && let Some(append) = appended(session, held, transcript) {
                        return work.apply(change).then_some(Change::Details(append));
                    }
                }
                work.apply(change.clone()).then_some(change)
            })
            .collect();
        if changes.is_empty() {
            return None;
        }
        work.0.seq = work.0.seq.next();
        Some((
            window,
            Event::Patch(WorkPatch {
                seq: work.0.seq,
                changes,
            }),
        ))
    }
}

/// How many of the last messages a transcript may change in, and still be
/// gone on from: a call finishes after the ones asked beside it.
const REWRITTEN: usize = 64;

/// `read` as a window is told it that wants its last `tail` messages at
/// least: from where what the window holds begins, while the conversation
/// goes on from that, so that it is sent only what was added.
fn tailed(
    session: &str,
    held: Option<&tsumugi_protocol::TranscriptRead>,
    read: &tsumugi_protocol::TranscriptRead,
    tail: usize,
) -> tsumugi_protocol::TranscriptRead {
    if let Some(held) = held
        && held.before <= read.messages.len()
        && (held.before == 0 || held.messages.len() >= tail)
    {
        let going_on = read.since(held.before);
        if *held == going_on || appended(session, held, &going_on).is_some() {
            return going_on;
        }
    }
    read.since(read.tail_from(tail))
}

fn appended(
    session: &str,
    held: &tsumugi_protocol::TranscriptRead,
    read: &tsumugi_protocol::TranscriptRead,
) -> Option<DetailsChange> {
    if held.id != read.id || held.before != read.before {
        return None;
    }
    let keep = held
        .messages
        .iter()
        .zip(&read.messages)
        .take_while(|(held, read)| held == read)
        .count();
    // A transcript that shrank, or changed anywhere but at its end, was
    // compacted or rewound and not gone on from: it is told whole. Calls
    // finishing change messages near the end.
    if read.messages.len() < held.messages.len() || keep + REWRITTEN < held.messages.len() {
        return None;
    }
    Some(DetailsChange::TranscriptAppend {
        session: session.to_owned(),
        id: read.id.clone(),
        keep,
        messages: read.messages[keep..].to_vec(),
        pictures: read.pictures.clone(),
        queued: read.queued.clone(),
        queued_ids: read.queued_ids.clone(),
    })
}

fn replay_picker(
    changes: &mut Vec<Change>,
    held: &tsumugi_protocol::PickWork,
    was: Option<&tsumugi_protocol::PickSight>,
    now: &tsumugi_protocol::PickSight,
) {
    if was.is_none() {
        if let Some(offers) = &held.offers {
            changes.push(
                PickChange::Offers {
                    offers: offers.clone(),
                }
                .into(),
            );
        }
        if let Some(owners) = &held.accounts {
            changes.push(
                PickChange::Accounts {
                    owners: owners.clone(),
                }
                .into(),
            );
        }
        for (owner, repositories) in &held.owned {
            changes.push(
                PickChange::Owned {
                    owner: owner.clone(),
                    repositories: repositories.clone(),
                }
                .into(),
            );
        }
    }
    let empty = Default::default();
    let was = was.unwrap_or(&empty);
    for worktree in now.files.difference(&was.files) {
        if let Some(files) = held.files.get(worktree) {
            changes.push(
                PickChange::Files {
                    worktree: worktree.clone(),
                    files: files.clone(),
                }
                .into(),
            );
        }
    }
    for worktree in now.branches.difference(&was.branches) {
        if let Some(branches) = held.branches.get(worktree) {
            changes.push(
                PickChange::Branches {
                    worktree: worktree.clone(),
                    branches: branches.clone(),
                }
                .into(),
            );
        }
    }
    if now.conversations != was.conversations
        && let Some(words) = &now.conversations
        && let Some(found) = held.conversations.get(words)
    {
        changes.push(
            PickChange::Conversations {
                words: words.clone(),
                found: found.clone(),
            }
            .into(),
        );
    }
}

/// What `work` holds of sessions and worktrees none of `sights` shows, to
/// drop.
fn left(work: &Work, sights: &[&Sight]) -> Vec<Change> {
    let work = &work.0;
    let shown = |c: &Change| sights.iter().any(|s| in_sight(c, s));
    let sessions = work
        .details
        .sessions
        .keys()
        .cloned()
        .map(|session| DetailsChange::SessionLeft { session });
    // A list of every port keeps a session for its ports alone: what else was
    // read of it while a window showed it goes, and its ports are told again.
    let ports_only = work
        .details
        .sessions
        .iter()
        .filter(|(id, read)| {
            sights.iter().any(|s| every_port(s))
                && !sights.iter().any(|s| shows_session(s, id))
                && **read
                    != SessionRead {
                        ports: read.ports.clone(),
                        ..SessionRead::default()
                    }
        })
        .flat_map(|(id, read)| {
            let left = DetailsChange::SessionLeft {
                session: id.clone(),
            };
            let ports = read.ports.clone().map(|ports| DetailsChange::Ports {
                session: id.clone(),
                ports,
            });
            std::iter::once(left).chain(ports)
        })
        .map(Change::from);
    let suggestions = work
        .details
        .sessions
        .iter()
        .filter(|(id, read)| {
            read.suggestions.is_some() && sights.iter().any(|s| shows_session(s, id))
        })
        .map(|(id, _)| DetailsChange::Suggestions {
            session: id.clone(),
            suggestions: None,
        });
    let tasks = work
        .details
        .task_usage
        .keys()
        .cloned()
        .map(|task| DetailsChange::TaskUsage { task, usage: None });
    let repositories = work
        .details
        .repositories
        .iter()
        .flat_map(|(worktree, reads)| {
            reads.iter().map(|r| DetailsChange::RepositoryLeft {
                worktree: worktree.clone(),
                spot: r.spot.clone(),
            })
        });
    let marks = work
        .tree
        .marks
        .keys()
        .cloned()
        .map(|worktree| TreeChange::MarksLeft { worktree });
    let entries = work
        .tree
        .entries
        .keys()
        .cloned()
        .map(|dir| TreeChange::EntriesLeft { dir });
    let past = work
        .past
        .listed
        .as_ref()
        .filter(|(of, _)| !sights.iter().any(|s| s.past.as_ref() == Some(of)))
        .map(|_| Change::Past(PastChange::Left));
    let listed = work.pick != tsumugi_protocol::PickWork::default();
    let pick = (listed && sights.iter().all(|s| s.pick.is_none()))
        .then_some(Change::Pick(PickChange::Left));
    let place = work
        .place
        .read
        .as_ref()
        .filter(|r| !sights.iter().any(|s| s.place.as_ref() == Some(&r.worktree)))
        .map(|_| Change::Place(PlaceChange::Left));
    sessions
        .chain(suggestions)
        .chain(tasks)
        .chain(repositories)
        .map(Change::from)
        .chain(marks.chain(entries).map(Change::from))
        .filter(|c| !shown(c))
        .chain(ports_only)
        .chain(past)
        .chain(pick)
        .chain(place)
        .collect()
}

/// Whether `change` is of what every window is sent, whatever it shows.
fn common(change: &Change) -> bool {
    matches!(
        change,
        Change::Tree(
            TreeChange::Listed { .. }
                | TreeChange::ShellActivity { .. }
                | TreeChange::Failing { .. }
                | TreeChange::GitHub { .. }
                | TreeChange::LocalIssues { .. }
                | TreeChange::LinkedPulls { .. }
                | TreeChange::Projects { .. }
                | TreeChange::Syncs { .. }
                | TreeChange::Resources { .. }
                | TreeChange::SavedCommands { .. }
                | TreeChange::LayoutTemplates { .. }
                | TreeChange::Checkpoints { .. }
                | TreeChange::Schedules { .. }
                | TreeChange::Notices { .. }
                | TreeChange::Waits { .. }
                | TreeChange::HeldStarts { .. }
                | TreeChange::Standings { .. }
        ) | Change::Details(
            DetailsChange::UsageEstimate { .. }
                | DetailsChange::Usage { .. }
                | DetailsChange::UsageUnavailable { .. }
                | DetailsChange::System { .. },
        ) | Change::Config(_)
            | Change::ProfileModels(_)
            | Change::PullRequestInbox(_)
    )
}

/// Whether `change` is of something `sight` shows; one of nothing shown in
/// particular always is.
fn in_sight(change: &Change, sight: &Sight) -> bool {
    match change {
        Change::Details(change) => details_in_sight(change, sight),
        Change::Tree(
            TreeChange::Listed { .. }
            | TreeChange::ShellActivity { .. }
            | TreeChange::Failing { .. }
            | TreeChange::GitHub { .. }
            | TreeChange::LocalIssues { .. }
            | TreeChange::LinkedPulls { .. }
            | TreeChange::Projects { .. }
            | TreeChange::Syncs { .. }
            | TreeChange::Resources { .. }
            | TreeChange::SavedCommands { .. }
            | TreeChange::LayoutTemplates { .. }
            | TreeChange::Checkpoints { .. }
            | TreeChange::Schedules { .. }
            | TreeChange::Notices { .. }
            | TreeChange::Waits { .. }
            | TreeChange::HeldStarts { .. }
            | TreeChange::Standings { .. },
        ) => true,
        Change::Tree(TreeChange::Marks { worktree, .. } | TreeChange::MarksLeft { worktree }) => {
            sight.tree.marked.contains(worktree)
        }
        Change::Tree(TreeChange::Entries { dir, .. } | TreeChange::EntriesLeft { dir }) => {
            sight.listed_dirs().contains(dir)
        }
        Change::Past(PastChange::Listed { sight: of, .. }) => sight.past.as_ref() == Some(of),
        Change::Past(PastChange::Left) => true,
        Change::Pick(
            PickChange::Offers { .. } | PickChange::Owned { .. } | PickChange::Accounts { .. },
        ) => sight.pick.is_some(),
        Change::Pick(PickChange::Files { worktree, .. }) => sight
            .pick
            .as_ref()
            .is_some_and(|pick| pick.files.contains(worktree)),
        Change::Pick(PickChange::Branches { worktree, .. }) => sight
            .pick
            .as_ref()
            .is_some_and(|pick| pick.branches.contains(worktree)),
        Change::Pick(PickChange::Conversations { words, .. }) => sight
            .pick
            .as_ref()
            .is_some_and(|pick| pick.conversations.as_ref() == Some(words)),
        Change::Pick(PickChange::Left) => true,
        Change::Place(PlaceChange::Read { read }) => sight.place.as_ref() == Some(&read.worktree),
        Change::Place(PlaceChange::Left) => true,
        Change::Prompt(PromptChange::History { .. } | PromptChange::Composed { .. }) => true,
        Change::Prompt(PromptChange::Commands { read }) => {
            sight.commands.as_ref().is_some_and(|s| read.is_for(s))
        }
        Change::Config(_)
        | Change::Console(_)
        | Change::ProfileModels(_)
        | Change::PullRequestInbox(_) => true,
    }
}

/// Whether `sight` lists every listening port of every session and terminal.
/// Any other lists the web servers of the session it shows.
pub(crate) fn every_port(sight: &Sight) -> bool {
    sight.details && sight.all_ports
}

/// Whether `sight` shows something of `session` besides its ports.
fn shows_session(sight: &Sight, session: &str) -> bool {
    sight.session.as_deref() == Some(session)
        || sight.conversations.contains(session)
        || sight.questions.contains(session)
        || sight.suggestions.contains(session)
}

fn wants_system(sight: &Sight) -> bool {
    sight.details && (sight.host_processes || sight.system.is_none_or(|settings| settings.any()))
}

fn details_in_sight(change: &DetailsChange, sight: &Sight) -> bool {
    match change {
        DetailsChange::Transcript { session, .. }
        | DetailsChange::TranscriptAppend { session, .. }
        | DetailsChange::EndedCodes { session, .. } => sight.conversations.contains(session),
        // A console shows the card above its prompt too.
        DetailsChange::Permission { session, .. } | DetailsChange::Question { session, .. } => {
            sight.conversations.contains(session) || sight.questions.contains(session)
        }
        DetailsChange::Ports { .. } if every_port(sight) => true,
        DetailsChange::Processes { .. } if sight.ports && !sight.overview => false,
        DetailsChange::Conversation { session, .. }
        | DetailsChange::Context { session, .. }
        | DetailsChange::Links { session, .. }
        | DetailsChange::Thumbs { session, .. }
        | DetailsChange::Notes { session, .. }
        | DetailsChange::Processes { session, .. }
        | DetailsChange::Ports { session, .. }
        | DetailsChange::Timeline { session, .. }
        | DetailsChange::TimelineRollup { session, .. } => sight.session.as_ref() == Some(session),
        DetailsChange::TaskUsage { task, .. } => sight.task_usage.as_ref() == Some(task),
        DetailsChange::Suggestions { session, .. } => sight.suggestions.contains(session),
        DetailsChange::TurnSnapshots { session, .. } => {
            sight.turn_snapshots && sight.session.as_ref() == Some(session)
        }
        DetailsChange::SessionLeft { session } => {
            every_port(sight) || shows_session(sight, session)
        }
        DetailsChange::Repository {
            worktree,
            read: RepositoryRead { spot, .. },
        }
        | DetailsChange::RepositoryLeft { worktree, spot } => sight
            .repositories
            .iter()
            .any(|r| r.worktree == *worktree && r.spot == *spot),
        DetailsChange::UsageEstimate { .. }
        | DetailsChange::Usage { .. }
        | DetailsChange::UsageUnavailable { .. } => true,
        DetailsChange::System { .. } => wants_system(sight),
    }
}

#[cfg(test)]
mod tests;

#[test]
fn all_ports_only_reaches_windows_that_ask_for_it() {
    let change = DetailsChange::Ports {
        session: "other".into(),
        ports: vec![],
    };
    for details in [false, true] {
        for all_ports in [false, true] {
            let sight = Sight {
                details,
                all_ports,
                session: Some("shown".into()),
                ..Default::default()
            };
            assert_eq!(details_in_sight(&change, &sight), details && all_ports);
        }
    }
}

#[test]
fn a_second_picker_gets_retained_lists_and_search_without_another_read() {
    let mut host = Host::default();
    let sight = Sight {
        pick: Some(tsumugi_protocol::PickSight {
            files: ["/repo".into()].into(),
            branches: ["/repo".into()].into(),
            accounts: true,
            owners: ["org".into()].into(),
            conversations: Some("hello".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let changes = [
        PickChange::Files {
            worktree: "/repo".into(),
            files: vec!["README".into()],
        },
        PickChange::Branches {
            worktree: "/repo".into(),
            branches: vec![],
        },
        PickChange::Accounts {
            owners: vec!["org".into()],
        },
        PickChange::Owned {
            owner: "org".into(),
            repositories: vec!["repo".into()],
        },
        PickChange::Conversations {
            words: "hello".into(),
            found: vec![],
        },
    ];
    host.watch(WindowId(1), sight.clone());
    host.record(changes.clone());
    let sent = host.watch(WindowId(2), sight.clone());
    let [(WindowId(2), Event::Patch(patch))] = sent.as_slice() else {
        panic!("{sent:?}")
    };
    assert_eq!(patch.changes.len(), changes.len());
    for change in changes {
        assert!(patch.changes.contains(&Change::Pick(change)));
    }
    assert!(host.watch(WindowId(2), sight).is_empty());
    host.leave(WindowId(1));
    host.watch(
        WindowId(2),
        Sight {
            pick: Some(Default::default()),
            ..Default::default()
        },
    );
    let pick = &host.work.0.pick;
    assert!(pick.files.is_empty() && pick.branches.is_empty() && pick.conversations.is_empty());
    host.leave(WindowId(2));
    assert_eq!(host.work.0.pick, Default::default());
}

#[test]
fn a_second_window_gets_unchanged_context_and_suggestions() {
    let mut host = Host::default();
    let sight = Sight {
        session: Some("a".into()),
        details: true,
        suggestions: ["a".into()].into(),
        ..Default::default()
    };
    let readings = [
        DetailsChange::Context {
            session: "a".into(),
            context: tsumugi_protocol::ContextRead {
                conversation: "c".into(),
                context: (10, 100),
            },
        },
        DetailsChange::Suggestions {
            session: "a".into(),
            suggestions: Some(tsumugi_protocol::SuggestionsRead {
                conversation: "c".into(),
                turn: 1,
                own: Some("continue".into()),
                generated: vec![],
            }),
        },
    ];
    host.watch(WindowId(1), sight.clone());
    host.record(readings.clone());
    let sent = host.watch(WindowId(2), sight.clone());
    let [(WindowId(2), Event::Patch(patch))] = sent.as_slice() else {
        panic!("{sent:?}")
    };
    assert_eq!(patch.changes, readings.map(Change::Details));
    assert!(host.watch(WindowId(2), sight).is_empty());
    host.leave(WindowId(1));
    host.watch(
        WindowId(2),
        Sight {
            conversations: ["a".into()].into(),
            ..Default::default()
        },
    );
    let held = &host.work.details().sessions["a"];
    assert!(held.context.is_none() && held.suggestions.is_none());
}

#[test]
fn a_second_window_gets_the_unchanged_timeline_and_rollup_immediately() {
    let mut host = Host::default();
    let sight = Sight {
        session: Some("a".into()),
        details: true,
        ..Default::default()
    };
    let readings = [
        DetailsChange::Timeline {
            session: "a".into(),
            entries: vec![tsumugi_model::timeline::Entry {
                order: None,
                at_ms: 1,
                ops: vec![],
            }],
        },
        DetailsChange::TimelineRollup {
            session: "a".into(),
            rollup: Some(Default::default()),
        },
    ];
    host.watch(WindowId(1), sight.clone());
    host.record(readings.clone());
    let sent = host.watch(WindowId(2), sight.clone());
    let [(WindowId(2), Event::Patch(patch))] = sent.as_slice() else {
        panic!("{sent:?}")
    };
    assert_eq!(patch.changes, readings.map(Change::Details));
    assert!(host.watch(WindowId(2), sight.clone()).is_empty());

    host.watch(
        WindowId(2),
        Sight {
            conversations: ["a".into()].into(),
            ..Default::default()
        },
    );
    let clear = DetailsChange::TimelineRollup {
        session: "a".into(),
        rollup: None,
    };
    host.record([clear.clone()]);
    let sent = host.watch(WindowId(2), sight);
    let [(WindowId(2), Event::Patch(patch))] = sent.as_slice() else {
        panic!("{sent:?}")
    };
    assert_eq!(patch.changes, [Change::Details(clear)]);
}
