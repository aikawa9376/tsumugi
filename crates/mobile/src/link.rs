//! The phone's connection to a work machine's work host, through the
//! gateway and over TLS that pins the machine's key: the hello and the
//! versions, the work watched as snapshot and patches, and a reply applied
//! once under its own stamp.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadHalf, WriteHalf};
use tokio::net::TcpStream;
use tokio::sync::watch::Receiver;
use tokio_rustls::client::TlsStream;
use tsumugi_model::config::UsageSettings;
use tsumugi_model::github::PullKey;
use tsumugi_model::{Agent, Session};
use tsumugi_net::{Channel, Remote};
use tsumugi_protocol::client::Frames;
use tsumugi_protocol::{
    Account, Answer, Ask, BotLatestReply, Change, CommandsSight, DISPLAY_WATCH_BARRIER,
    DetailsChange, Event, Hello, KEEP_FILE, MAX_KEPT_FILE_BYTES, MutationStamp, MutationState,
    PERMISSION_ANSWER, PHONE_LOGIN, PROFILE_USAGE, PermissionAnswer, PhoneLoginAsk, PromptChange,
    QUESTION_ANSWER, QUESTIONS_ANSWER, QUEUE_NOW, QuestionAnswer, QuestionReply, RemoteInfo,
    Request, SESSION_STATES, SPOKEN, Seq, SessionState, Sight, Version, WorkSnapshot, agree,
    decode, encode,
};

pub(crate) mod catch_up;
pub(crate) mod connector_login;
pub(crate) mod console;
pub(crate) mod ended;
mod issues;
pub(crate) mod lessons;
pub(crate) mod manage;
pub(crate) mod mcp_servers;
pub(crate) mod readiness;
pub(crate) mod reports;
pub(crate) mod review;
pub(crate) mod settings;
pub(crate) mod skills;
pub(crate) mod voice_input;
pub(crate) mod widget;

pub use issues::{create_issue, edit_issue, hide_issue, move_issue, order_issue, set_predecessors};

use tsumugi_model::references::with_references;

use crate::issues::{Board, PullRequest};
use crate::pull_comments::{
    CommentArrivals, PullFeedback, PullFeedbackDelivery, PullFeedbackSelection,
};
use crate::reply::{Outcome, settled};
use crate::sessions::{self, SessionDetail, SessionEntry};
use crate::{OutgoingPrompt, PromptFile};

/// How long a work host has to say hello, or to answer what it is asked.
const STEP: Duration = Duration::from_secs(10);
/// Probe a quiet notification stream to detect a silently dropped route.
const NOTIFICATION_IDLE: Duration = Duration::from_secs(300);
/// How long a reply's outcome is asked after, before it is told unknown.
const OUTCOME: Duration = Duration::from_secs(30);
/// How long the patches after one told are gathered before they are told
/// together. Each telling hands the phone its whole view, which it draws anew,
/// and a session at work sends many patches a second.
const GATHER: Duration = Duration::from_millis(100);
// Base64 and the inner request envelope must fit the host's 1 MiB mutation limit.
pub(crate) const MAX_PROMPT_IMAGE_BYTES: u32 = 750 * 1024;
/// The most bytes of a file one upload carries: what the work host keeps.
pub(crate) const MAX_PROMPT_FILE_BYTES: u32 = MAX_KEPT_FILE_BYTES;

/// Why the phone is not connected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    /// The machine answered and refused this phone: revoked, or never
    /// paired. Connecting again does not help.
    #[error("the work machine does not know this phone; pair it again")]
    NotPaired,
    #[error("the machine at this address is not the one paired")]
    OtherMachine,
    #[error("this app is too old for Tsumugi on the work machine; update the app")]
    AppTooOld,
    #[error("Tsumugi on the work machine is too old for this app; update it there")]
    HostTooOld,
    #[error(
        "The Tsumugi gateway answered, but the work host did not. Check the work and terminal hosts in Tsumugi on the PC"
    )]
    WorkUnavailable,
    /// Nothing answered, or the connection was lost: it may come back.
    #[error("{0}")]
    Lost(String),
}

impl LinkError {
    /// Whether connecting again may help.
    pub fn passing(&self) -> bool {
        matches!(self, LinkError::Lost(_) | LinkError::WorkUnavailable)
    }
}

impl From<tsumugi_net::Error> for LinkError {
    fn from(error: tsumugi_net::Error) -> Self {
        match error {
            tsumugi_net::Error::NotPaired => LinkError::NotPaired,
            tsumugi_net::Error::OtherServer => LinkError::OtherMachine,
            tsumugi_net::Error::Unreachable(address) => LinkError::Lost(format!(
                "Nothing answered at {address}. Check that the Tsumugi gateway is running and reachable"
            )),
            error => LinkError::Lost(error.to_string()),
        }
    }
}

impl From<std::io::Error> for LinkError {
    fn from(error: std::io::Error) -> Self {
        tsumugi_net::Error::from(error).into()
    }
}

/// Which side is to update, for versions that share none.
pub fn versions(ours: &[Version], theirs: &[Version]) -> Result<Version, LinkError> {
    agree(ours, theirs).ok_or_else(|| {
        if theirs.iter().max() > ours.iter().max() {
            LinkError::AppTooOld
        } else {
            LinkError::HostTooOld
        }
    })
}

type Stream = TlsStream<TcpStream>;

fn hello(
    read: Result<std::io::Result<Option<String>>, tokio::time::error::Elapsed>,
) -> Result<Hello, LinkError> {
    use std::io::ErrorKind;
    match read {
        Ok(Ok(Some(line))) => decode(line).map_err(|error| LinkError::Lost(error.to_string())),
        Ok(Err(error))
            if !matches!(
                error.kind(),
                ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset
            ) =>
        {
            Err(error.into())
        }
        Ok(Ok(None)) | Ok(Err(_)) | Err(_) => Err(LinkError::WorkUnavailable),
    }
}

/// A connection to the work host, welcomed in a version both speak.
pub struct Work<R = ReadHalf<Stream>, W = WriteHalf<Stream>> {
    events: Frames<BufReader<R>>,
    requests: W,
    version: Version,
}

impl Work {
    pub async fn open(remote: &Remote) -> Result<(Self, Hello), LinkError> {
        Self::open_watch(remote, false).await
    }

    pub(crate) async fn open_ask(remote: &Remote) -> Result<(Self, Hello), LinkError> {
        Self::open_watch(remote, true).await
    }

    async fn open_watch(
        remote: &Remote,
        notifications_only: bool,
    ) -> Result<(Self, Hello), LinkError> {
        let stream = remote.open(Channel::Work).await?;
        let (read, requests) = tokio::io::split(stream);
        let mut work = Self {
            events: Frames::new(BufReader::new(read)),
            requests,
            version: Version(0),
        };
        let hello = hello(tokio::time::timeout(STEP, work.events.next()).await)?;
        versions(SPOKEN, &hello.speaks)?;
        work.send(&greeting(notifications_only, &hello.speaks))
            .await?;
        loop {
            match work.next_timed().await? {
                Event::Welcome { version } => {
                    work.version = version;
                    return Ok((work, hello));
                }
                Event::Refused { versions: theirs } => {
                    return Err(versions(SPOKEN, &theirs)
                        .err()
                        .unwrap_or(LinkError::HostTooOld));
                }
                _ => {}
            }
        }
    }
}

impl<R: AsyncRead + Unpin, W: AsyncWrite + Unpin> Work<R, W> {
    pub async fn send(&mut self, request: &Request) -> Result<(), LinkError> {
        let line = encode(request);
        tokio::time::timeout(STEP, async {
            self.requests.write_all(line.as_bytes()).await?;
            self.requests.flush().await
        })
        .await
        .map_err(|_| LinkError::Lost("writing to the work host timed out".into()))?
        .map_err(LinkError::from)
    }

    /// The next event the host tells; an error once it hangs up.
    pub async fn next(&mut self) -> Result<Event, LinkError> {
        loop {
            match self.events.next().await? {
                Some(line) => {
                    if let Some(event) = read(&line)? {
                        return Ok(event);
                    }
                }
                None => return Err(LinkError::Lost("the work host hung up".into())),
            }
        }
    }

    async fn next_timed(&mut self) -> Result<Event, LinkError> {
        tokio::time::timeout(STEP, self.next())
            .await
            .map_err(|_| LinkError::Lost("the work host did not answer".into()))?
    }

    async fn next_with_keepalive(&mut self) -> Result<Event, LinkError> {
        match tokio::time::timeout(NOTIFICATION_IDLE, self.next()).await {
            Ok(event) => event,
            Err(_) => {
                self.send(&Request::Ping).await?;
                self.next_timed().await
            }
        }
    }

    /// What the host answers `ask`, asked as the only ask on this
    /// connection.
    async fn ask(&mut self, ask: Ask) -> Result<Answer, LinkError> {
        self.ask_with_timeout(ask, STEP).await
    }

    async fn ask_with_timeout(&mut self, ask: Ask, timeout: Duration) -> Result<Answer, LinkError> {
        self.send(&Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        })
        .await?;
        loop {
            if let Event::Answer { asked: 1, answer } = tokio::time::timeout(timeout, self.next())
                .await
                .map_err(|_| LinkError::Lost("the work host did not answer".into()))??
            {
                return Ok(answer);
            }
        }
    }
}

/// The event `line` tells, or none for one of a kind this app does not know,
/// which a newer host may send. The work itself is not skippable: an app that
/// cannot read a snapshot or a patch would wait for work that never comes, and
/// one that cannot read an answer would wait for it while the work flows on.
fn read(line: &str) -> Result<Option<Event>, LinkError> {
    if let Ok(event) = decode(line) {
        return Ok(Some(event));
    }
    let carries_work = serde_json::from_str::<serde_json::Value>(line)
        .ok()
        .and_then(|value| {
            value
                .get("type")?
                .as_str()
                .map(|t| matches!(t, "snapshot" | "patch" | "answer"))
        })
        .unwrap_or(false);
    if carries_work {
        Err(LinkError::AppTooOld)
    } else {
        Ok(None)
    }
}

fn greeting(notifications_only: bool, versions: &[Version]) -> Request {
    if notifications_only
        && agree(SPOKEN, versions).is_some_and(|version| version >= SESSION_STATES)
    {
        Request::HelloSessionStates {
            versions: SPOKEN.to_vec(),
        }
    } else {
        Request::Hello {
            versions: SPOKEN.to_vec(),
        }
    }
}

fn same_hosts(hello: &Hello, info: &RemoteInfo) -> bool {
    hello.endpoint.as_ref() == Some(&info.work) && hello.terminal.as_ref() == Some(&info.terminal)
}

pub(crate) async fn prompt_history(
    remote: &Remote,
    identity: &RemoteInfo,
    context: &CommandsSight,
    still_current: impl Fn() -> bool,
) -> Result<Vec<String>, LinkError> {
    tokio::time::timeout(STEP, async {
        // The history patch goes to the window that asked. A dedicated Work
        // connection gives each read its own window and request number space.
        let (mut work, hello) = Work::open(remote).await?;
        let changed =
            || LinkError::Lost("The session or connection changed while reading history".into());
        if !same_hosts(&hello, identity) || !still_current() {
            return Err(changed());
        }
        let asked = 1;
        work.send(&history_request(asked, context)).await?;
        loop {
            let reply = history_reply(work.next().await?, asked, &context.dir);
            if !still_current() {
                return Err(changed());
            }
            if let Some(sent) = reply {
                return Ok(sent);
            }
        }
    })
    .await
    .map_err(|_| LinkError::Lost("The work machine took too long to read history".into()))?
}

fn history_request(asked: u64, context: &CommandsSight) -> Request {
    Request::History {
        asked,
        agent: context.agent,
        home: context.home.clone(),
        // Like the desktop session prompt, use the session's current cwd.
        project: context.dir.clone(),
    }
}

fn history_reply(event: Event, asked: u64, project: &Path) -> Option<Vec<String>> {
    let Event::Patch(patch) = event else {
        return None;
    };
    let read = patch.changes.into_iter().find_map(|change| match change {
        Change::Prompt(PromptChange::History { read })
            if read.asked == asked && read.project == project =>
        {
            Some(read)
        }
        _ => None,
    })?;
    let mut seen = HashSet::new();
    Some(
        read.sent
            .iter()
            .rev()
            .filter(|text| seen.insert(text.as_str()))
            .take(200)
            .cloned()
            .collect(),
    )
}

/// What the work host shows, as the phone keeps it.
#[derive(Debug, Default)]
pub struct Shown {
    pub(crate) review_supported: bool,
    pub(crate) bot_edit_supported: bool,
    pub(crate) connector_login_supported: bool,
    pub(crate) slack_supported: bool,
    pub(crate) secrets_supported: bool,
    pub(crate) cross_project_read_supported: bool,
    pub(crate) bot_mcp_supported: bool,
    pub(crate) event_triggers_supported: bool,
    pub(crate) effort_supported: bool,
    pub(crate) console_supported: bool,
    pub(crate) reads_linked_pulls: bool,
    pub(crate) reads_pull_feedback: bool,
    pub(crate) can_edit_predecessors: bool,
    pub(crate) new_pull_feedback: Vec<PullRequest>,
    work: WorkSnapshot,
    session_states: Option<Vec<SessionState>>,
    session: Option<String>,
    /// How many of its last messages are wanted of a conversation scrolled
    /// back in, by its session, while that is open.
    earlier: Option<(String, usize)>,
    asked: Option<Sight>,
    /// Whether the Overview is in sight, with its usage and linked pull requests.
    usage: bool,
    issue_pulls: BTreeSet<String>,
    /// Whether the open session's details sheet shows its account's usage.
    session_usage: bool,
    pub(crate) machine_ports: bool,
    task_usage: Option<String>,
    reads_task_usage: bool,
    notifications_only: bool,
    reads_questions: bool,
    side_chat_supported: bool,
    syncing: bool,
    paused: bool,
    detail_changed: bool,
    board_changed: bool,
}

#[derive(Debug, PartialEq)]
pub enum Next {
    Nothing,
    Tell,
    Ask(Box<Request>),
}

impl Shown {
    pub fn take(&mut self, event: Event) -> Next {
        match event {
            Event::Snapshot(work) => {
                self.work = *work;
                self.syncing = false;
                self.board_changed = true;
                self.detail_changed = true;
            }
            Event::Patch(_) if self.syncing => return Next::Nothing,
            Event::Patch(patch) if patch.seq == self.work.seq.next() => {
                let before = self.conversation_id().map(str::to_owned);
                let standing = self.selected_session().map(sessions::detail_standing);
                let command_context = self.selected_session().map(sessions::command_sight);
                for change in patch.changes {
                    self.board_changed |= matches!(
                        &change,
                        Change::Tree(_)
                            | Change::PullRequestInbox(_)
                            | Change::Details(DetailsChange::TaskUsage { .. })
                    );
                    self.detail_changed |= match &change {
                        Change::Details(
                            DetailsChange::Transcript { session, .. }
                            | DetailsChange::TranscriptAppend { session, .. }
                            | DetailsChange::Context { session, .. }
                            | DetailsChange::Ports { session, .. }
                            | DetailsChange::Timeline { session, .. }
                            | DetailsChange::TimelineRollup { session, .. }
                            | DetailsChange::Suggestions { session, .. }
                            | DetailsChange::EndedCodes { session, .. }
                            | DetailsChange::SessionLeft { session },
                        ) => self.session.as_ref() == Some(session),
                        Change::Details(DetailsChange::Conversation {
                            session,
                            conversation,
                        }) => {
                            self.session.as_ref() == Some(session)
                                && self
                                    .work
                                    .details
                                    .sessions
                                    .get(session)
                                    .and_then(|read| read.conversation.as_ref())
                                    .is_none_or(|read| {
                                        read.id != conversation.id
                                            || read.stats.tokens != conversation.stats.tokens
                                            || read.stats.context != conversation.stats.context
                                            || read.stats.context_used
                                                != conversation.stats.context_used
                                            || read.stats.model != conversation.stats.model
                                            || read.stats.effort != conversation.stats.effort
                                            || read.stats.token_pricing
                                                != conversation.stats.token_pricing
                                    })
                        }
                        Change::Details(DetailsChange::Links { session, links }) => {
                            self.session.as_ref() == Some(session)
                                && links.agents
                                    != self
                                        .work
                                        .details
                                        .sessions
                                        .get(session)
                                        .and_then(|read| read.links.as_ref())
                                        .map(|links| links.agents.as_slice())
                                        .unwrap_or_default()
                        }
                        Change::Prompt(PromptChange::Commands { .. }) => self.session.is_some(),
                        _ => false,
                    };
                    self.work.apply(change);
                }
                self.detail_changed |=
                    standing != self.selected_session().map(sessions::detail_standing);
                self.detail_changed |= before.as_deref() != self.conversation_id();
                self.detail_changed |=
                    command_context != self.selected_session().map(sessions::command_sight);
                self.work.seq = patch.seq;
            }
            Event::Patch(patch) if patch.seq <= self.work.seq => return Next::Nothing,
            Event::Patch(_) => return self.resync(),
            _ => return Next::Nothing,
        }
        self.update_sight()
    }

    fn resync(&mut self) -> Next {
        self.syncing = true;
        Next::Ask(Box::new(Request::Snapshot))
    }

    pub fn select(&mut self, session: Option<String>) -> Next {
        if self.session == session {
            return Next::Nothing;
        }
        self.session = session;
        self.detail_changed = true;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    /// Declare whether the Overview is reading agent and system usage.
    pub fn show_usage(&mut self, shown: bool) -> Next {
        if self.usage == shown {
            return Next::Nothing;
        }
        self.usage = shown;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    fn show_issue_pulls(&mut self, issues: BTreeSet<String>) -> Next {
        if !self.reads_linked_pulls || self.issue_pulls == issues {
            return Next::Nothing;
        }
        self.issue_pulls = issues;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    /// Declare whether the open session's details sheet is reading the usage
    /// of the account the session runs in.
    pub fn show_session_usage(&mut self, shown: bool) -> Next {
        if self.session_usage == shown {
            return Next::Nothing;
        }
        self.session_usage = shown;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    /// Read a conversation from further back: how many of its last messages
    /// are wanted, with its session.
    fn show_earlier(&mut self, earlier: Option<(String, usize)>) -> Next {
        if self.earlier == earlier {
            return Next::Nothing;
        }
        self.earlier = earlier;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    fn show_task_usage(&mut self, task: Option<String>) -> Next {
        if !self.reads_task_usage || self.task_usage == task {
            return Next::Nothing;
        }
        self.task_usage = task;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    /// The account the open session runs in, when its agent has usage limits
    /// to tell.
    pub(crate) fn session_account(&self) -> Option<Account> {
        let session = self.selected_session()?;
        self.work
            .agents
            .of(session.agent)
            .is_some_and(|facts| facts.usage_limits)
            .then(|| Account {
                agent: session.agent,
                home: session.home.clone(),
            })
    }

    fn set_paused(&mut self, paused: bool) -> Next {
        self.paused = paused;
        self.board_changed |= !paused;
        self.detail_changed = true;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    fn update_sight(&mut self) -> Next {
        if self.notifications_only {
            return Next::Tell;
        }
        if self.paused {
            return self.watch_sight(Sight::default());
        }
        let mut wanted = sight(
            self.session.clone(),
            sessions::conversations(&self.work),
            self.usage,
        );
        if self.machine_ports {
            wanted.all_ports = true;
            wanted.details = true;
            wanted.system.get_or_insert(UsageSettings::NONE);
        }
        if let Some((session, messages)) = &self.earlier
            && let Some(tail) = wanted.tails.get_mut(session)
            && self.session.as_ref() == Some(session)
        {
            *tail = *messages.max(tail);
        }
        wanted.commands = self.selected_session().map(sessions::command_sight);
        if self.reads_task_usage {
            wanted.task_usage.clone_from(&self.task_usage);
        }
        if self.reads_linked_pulls {
            wanted.linked_pulls.overview = self.usage;
            wanted.linked_pulls.pulls = self
                .issue_pulls
                .iter()
                .filter_map(|id| self.work.tree.linked_pulls.get(id))
                .flatten()
                .map(|pull| pull.key.clone())
                .collect();
        }
        // Only this account is read, not every login the Overview lists.
        wanted.usage = self.session_usage.then(|| self.session_account()).flatten();
        self.watch_sight(wanted)
    }

    fn watch_sight(&mut self, wanted: Sight) -> Next {
        if self.asked.as_ref() == Some(&wanted) {
            return Next::Tell;
        }
        self.asked = Some(wanted.clone());
        Next::Ask(Box::new(Request::Watch(Box::new(wanted))))
    }

    pub(crate) fn selected_session(&self) -> Option<&Session> {
        self.session
            .as_deref()
            .and_then(|id| sessions::find(&self.work, id))
    }

    fn conversation_id(&self) -> Option<&str> {
        self.selected_session()
            .map(|session| session.session_id.as_str())
    }

    pub fn work(&self) -> &WorkSnapshot {
        &self.work
    }

    pub(crate) fn entries(&self) -> Vec<SessionEntry> {
        sessions::sessions_with_questions(&self.work, self.reads_questions)
    }

    pub fn notification_sessions(&self) -> Option<Vec<SessionEntry>> {
        if let Some(states) = &self.session_states {
            Some(sessions::notification_sessions(states))
        } else {
            self.work.tree.listed.as_ref().map(|_| self.entries())
        }
    }

    pub(crate) fn board(&self) -> Board {
        crate::issues::board(
            &self.work,
            self.reads_linked_pulls,
            self.reads_pull_feedback,
            self.can_edit_predecessors,
        )
    }

    pub(crate) fn take_board(&mut self) -> Option<Board> {
        std::mem::take(&mut self.board_changed).then(|| self.board())
    }

    /// An absent detail after a change clears a session no longer listed.
    pub fn take_detail(&mut self) -> Option<Option<SessionDetail>> {
        std::mem::take(&mut self.detail_changed).then(|| {
            self.session
                .as_deref()
                .and_then(|id| sessions::detail(&self.work, id, self.side_chat_supported))
        })
    }
}

/// How many of the last messages of a conversation the phone first reads.
pub(crate) const TAIL: usize = 200;

fn sight(session: Option<String>, mut conversations: BTreeSet<String>, usage: bool) -> Sight {
    conversations.extend(session.iter().cloned());
    // Suggested prompts are asked for the sessions whose conversation is read;
    // a host that does not know them reads the sight as it did before.
    let suggestions = conversations.clone();
    // Hosts sample system usage only with details open. A session alone
    // needs its details without sampling the machine's resources.
    let details = session.is_some() || usage;
    Sight {
        details,
        ports: session.is_some(),
        subagents: session.is_some(),
        session,
        tails: conversations.iter().map(|id| (id.clone(), TAIL)).collect(),
        conversations,
        suggestions,
        agents: usage,
        system: details.then(|| {
            if usage {
                UsageSettings::default()
            } else {
                UsageSettings::NONE
            }
        }),
        ..Sight::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DisplayPhase {
    pub revision: u64,
    pub foreground: bool,
}

impl Default for DisplayPhase {
    fn default() -> Self {
        Self {
            revision: 0,
            foreground: true,
        }
    }
}

#[derive(Default)]
struct ResumeBarrier {
    asked: u64,
    pending: Option<u64>,
}

impl ResumeBarrier {
    fn request(&mut self) -> Request {
        self.asked += 1;
        self.pending = Some(self.asked);
        Request::WatchBarrier { asked: self.asked }
    }

    fn confirm(&mut self, shown: &mut Shown, asked: u64, seq: Seq) -> Next {
        if self.pending != Some(asked) || shown.syncing {
            return Next::Nothing;
        }
        if seq != shown.work.seq {
            return shown.resync();
        }
        self.pending = None;
        Next::Tell
    }
}

async fn read_until(
    deadline: Option<tokio::time::Instant>,
    event: impl Future<Output = Result<Event, LinkError>>,
) -> Result<Event, LinkError> {
    if let Some(deadline) = deadline {
        if tokio::time::Instant::now() >= deadline {
            return Err(LinkError::Lost("the work host did not answer".into()));
        }
        tokio::time::timeout_at(deadline, event)
            .await
            .map_err(|_| LinkError::Lost("the work host did not answer".into()))?
    } else {
        event.await
    }
}

/// Watch the work at `remote` until the connection fails. A sequence gap
/// invalidates the last view until the host sends a new snapshot.
pub async fn watch(
    remote: &Remote,
    identity: &RemoteInfo,
    selection: Receiver<Option<String>>,
    usage: Receiver<bool>,
    session_usage: Receiver<bool>,
    mut tell: impl FnMut(Option<&mut Shown>),
) -> LinkError {
    watch_with_mode(
        remote,
        identity,
        Views {
            selection,
            usage,
            session_usage,
            machine_ports: None,
            task_usage: None,
            earlier: None,
            issue_pulls: None,
            display: None,
        },
        false,
        |shown, _| tell(shown),
    )
    .await
}

pub(crate) struct Views {
    pub selection: Receiver<Option<String>>,
    pub usage: Receiver<bool>,
    pub session_usage: Receiver<bool>,
    pub machine_ports: Option<Receiver<bool>>,
    pub task_usage: Option<Receiver<Option<String>>>,
    pub earlier: Option<Receiver<Option<(String, usize)>>>,
    pub issue_pulls: Option<Receiver<BTreeSet<String>>>,
    pub display: Option<Receiver<DisplayPhase>>,
}

pub(crate) async fn watch_with_mode(
    remote: &Remote,
    identity: &RemoteInfo,
    mut views: Views,
    notifications_only: bool,
    mut tell: impl FnMut(Option<&mut Shown>, u64),
) -> LinkError {
    let opened = async {
        if let Some(display) = views.display.as_mut() {
            tokio::select! {
                biased;
                _ = display.wait_for(|phase| !phase.foreground) => {
                    Err(LinkError::Lost("the display stopped watching".into()))
                }
                opened = Work::open_watch(remote, notifications_only) => opened,
            }
        } else {
            Work::open_watch(remote, notifications_only).await
        }
    }
    .await;
    let (mut work, hello) = match opened {
        Ok(opened) => opened,
        Err(error) => return error,
    };
    if !same_hosts(&hello, identity) {
        return LinkError::Lost("the work or terminal host changed".into());
    }
    if notifications_only && work.version >= SESSION_STATES {
        return watch_session_states(&mut work, |shown| tell(shown, 0)).await;
    }
    watch_patches(&mut work, &hello.speaks, views, notifications_only, tell).await
}

async fn watch_patches(
    work: &mut Work<impl AsyncRead + Unpin, impl AsyncWrite + Unpin>,
    speaks: &[Version],
    views: Views,
    notifications_only: bool,
    mut tell: impl FnMut(Option<&mut Shown>, u64),
) -> LinkError {
    let supports_barrier =
        work.version >= DISPLAY_WATCH_BARRIER && speaks.contains(&DISPLAY_WATCH_BARRIER);
    let Views {
        mut selection,
        mut usage,
        mut session_usage,
        mut machine_ports,
        mut task_usage,
        mut earlier,
        mut issue_pulls,
        mut display,
    } = views;
    let mut phase = display
        .as_mut()
        .map(|phase| *phase.borrow_and_update())
        .unwrap_or_default();
    let mut barrier = ResumeBarrier::default();
    let mut deadline = Some(tokio::time::Instant::now() + STEP);
    let mut shown = Shown {
        paused: !phase.foreground,
        review_supported: review::supported(work.version),
        bot_edit_supported: work.version >= tsumugi_protocol::BOT_EDIT_CHECKED,
        secrets_supported: work.version >= tsumugi_protocol::PROJECT_SECRETS,
        slack_supported: crate::bots::slack::supported(work.version),
        connector_login_supported: work.version >= tsumugi_protocol::BOT_CONNECTOR_LOGIN
            && speaks.contains(&tsumugi_protocol::BOT_CONNECTOR_LOGIN),
        // The rule of `Hello::supports_bot_cross_project_read`: 76 is
        // advertised explicitly.
        cross_project_read_supported: work.version >= tsumugi_protocol::BOT_CROSS_PROJECT_READ
            && speaks.contains(&tsumugi_protocol::BOT_CROSS_PROJECT_READ),
        // The rule of `Hello::supports_bot_mcp_servers`: 91 is advertised
        // explicitly.
        bot_mcp_supported: work.version >= tsumugi_protocol::BOT_MCP_SERVERS
            && speaks.contains(&tsumugi_protocol::BOT_MCP_SERVERS),
        // The rule of `Hello::supports_event_triggers`: 78 is advertised
        // explicitly.
        event_triggers_supported: work.version >= tsumugi_protocol::EVENT_TRIGGERS
            && speaks.contains(&tsumugi_protocol::EVENT_TRIGGERS),
        // The rule of `Hello::supports_mobile_effort`: 68 is advertised
        // explicitly.
        effort_supported: work.version >= tsumugi_protocol::MOBILE_EFFORT
            && speaks.contains(&tsumugi_protocol::MOBILE_EFFORT),
        // The rule of `Hello::supports_session_console`: 69 is advertised
        // explicitly.
        console_supported: work.version >= tsumugi_protocol::SESSION_CONSOLE
            && speaks.contains(&tsumugi_protocol::SESSION_CONSOLE),
        session: selection.borrow_and_update().clone(),
        usage: *usage.borrow_and_update(),
        machine_ports: machine_ports
            .as_mut()
            .is_some_and(|v| *v.borrow_and_update()),
        session_usage: *session_usage.borrow_and_update(),
        task_usage: task_usage
            .as_mut()
            .and_then(|wanted| wanted.borrow_and_update().clone()),
        reads_task_usage: work.version >= tsumugi_protocol::SESSION_USAGE,
        earlier: earlier
            .as_mut()
            .and_then(|wanted| wanted.borrow_and_update().clone()),
        reads_linked_pulls: work.version >= tsumugi_protocol::PULL_REQUEST_HANDOFF,
        reads_pull_feedback: work.version >= tsumugi_protocol::PULL_REQUEST_COMMENTS,
        // The rule of `Hello::supports_issue_after_edit`: 61 is advertised
        // explicitly, as the barrier above is.
        can_edit_predecessors: work.version >= tsumugi_protocol::ISSUE_AFTER_EDIT
            && speaks.contains(&tsumugi_protocol::ISSUE_AFTER_EDIT),
        issue_pulls: issue_pulls
            .as_mut()
            .map(|wanted| wanted.borrow_and_update().clone())
            .unwrap_or_default(),
        notifications_only,
        side_chat_supported: work.version >= tsumugi_protocol::BOT_SIDE_CHAT
            && speaks.contains(&tsumugi_protocol::BOT_SIDE_CHAT),
        reads_questions: work.version >= tsumugi_protocol::QUESTION_DETAILS,
        syncing: true,
        ..Shown::default()
    };
    let mut probe = false;
    // When the patches gathered since `told_at` are told; none while none are.
    let mut due: Option<tokio::time::Instant> = None;
    let mut told_at: Option<tokio::time::Instant> = None;
    loop {
        let mut patched = false;
        let next = tokio::select! {
            biased;
            changed = async {
                match display.as_mut() {
                    Some(display) => display.changed().await,
                    None => std::future::pending().await,
                }
            } => {
                if changed.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                phase = *display.as_mut().unwrap().borrow_and_update();
                barrier.pending = None;
                probe = phase.foreground;
                if phase.foreground {
                    if !supports_barrier {
                        return LinkError::Lost("the work host needs a fresh display watch".into());
                    }
                    shown.session = selection.borrow_and_update().clone();
                    shown.usage = *usage.borrow_and_update();
                    shown.machine_ports = machine_ports.as_mut().is_some_and(|v| *v.borrow_and_update());
                    shown.session_usage = *session_usage.borrow_and_update();
                    shown.task_usage = task_usage.as_mut().and_then(|wanted| wanted.borrow_and_update().clone());
                    shown.earlier = earlier.as_mut().and_then(|wanted| wanted.borrow_and_update().clone());
                    shown.issue_pulls = issue_pulls.as_mut().map(|wanted| wanted.borrow_and_update().clone()).unwrap_or_default();
                }
                if !shown.syncing {
                    deadline = None;
                }
                shown.set_paused(!phase.foreground)
            }
            selected = selection.changed() => {
                if selected.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                shown.select(selection.borrow_and_update().clone())
            }
            shown_usage = usage.changed() => {
                if shown_usage.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                shown.show_usage(*usage.borrow_and_update())
            }
            shown_session_usage = session_usage.changed() => {
                if shown_session_usage.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                shown.show_session_usage(*session_usage.borrow_and_update())
            }
            ports_changed = async {
                match machine_ports.as_mut() {
                    Some(wanted) => wanted.changed().await,
                    None => std::future::pending().await,
                }
            } => {
                if ports_changed.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                shown.machine_ports = machine_ports.as_mut().is_some_and(|v| *v.borrow_and_update());
                shown.update_sight()
            }
            shown_task = async {
                match task_usage.as_mut() {
                    Some(wanted) => wanted.changed().await,
                    None => std::future::pending().await,
                }
            } => {
                if shown_task.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                shown.show_task_usage(task_usage.as_mut().and_then(|wanted| wanted.borrow_and_update().clone()))
            }
            shown_earlier = async {
                match earlier.as_mut() {
                    Some(wanted) => wanted.changed().await,
                    None => std::future::pending().await,
                }
            } => {
                if shown_earlier.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                shown.show_earlier(earlier.as_mut().and_then(|wanted| wanted.borrow_and_update().clone()))
            }
            shown_issues = async {
                match issue_pulls.as_mut() {
                    Some(wanted) => wanted.changed().await,
                    None => std::future::pending().await,
                }
            } => {
                if shown_issues.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                let issues = issue_pulls.as_mut().map(|wanted| wanted.borrow_and_update().clone()).unwrap_or_default();
                shown.show_issue_pulls(issues)
            }
            () = async {
                match due {
                    Some(due) => tokio::time::sleep_until(due).await,
                    None => std::future::pending().await,
                }
            } => {
                due = None;
                Next::Tell
            }
            event = read_until(deadline, work.next()) => match event {
                Ok(Event::WatchBarrierAck { asked, seq }) => barrier.confirm(&mut shown, asked, seq),
                Ok(event) => {
                    // The notification watch tells what each patch brought, so
                    // only the display's patches are gathered.
                    patched = !notifications_only && matches!(event, Event::Patch(_));
                    shown.take(event)
                }
                Err(error) => return error,
            }
        };
        let changed = next != Next::Nothing;
        if let Next::Ask(request) = next {
            if matches!(*request, Request::Snapshot) {
                tell(None, phase.revision);
                deadline.get_or_insert_with(|| tokio::time::Instant::now() + STEP);
                probe |= barrier.pending.take().is_some();
            }
            if let Err(error) = work.send(&request).await {
                return error;
            }
        }
        if probe && !shown.syncing {
            probe = false;
            deadline.get_or_insert_with(|| tokio::time::Instant::now() + STEP);
            if let Err(error) = work.send(&barrier.request()).await {
                return error;
            }
        }
        if !shown.syncing && barrier.pending.is_none() {
            deadline = None;
            if changed && phase.foreground {
                let now = tokio::time::Instant::now();
                due = told_at
                    .map(|told| told + GATHER)
                    .filter(|due| patched && *due > now);
                if due.is_none() {
                    told_at = Some(now);
                    tell(Some(&mut shown), phase.revision);
                }
            }
        }
    }
}

async fn watch_session_states(
    work: &mut Work,
    mut tell: impl FnMut(Option<&mut Shown>),
) -> LinkError {
    let mut shown = Shown::default();
    let mut have_stream = false;
    let mut feedback = CommentArrivals::default();
    loop {
        let event = if have_stream {
            work.next_with_keepalive().await
        } else {
            work.next_timed().await
        };
        match event {
            Ok(Event::SessionStates { sessions }) => {
                have_stream = true;
                shown.session_states = sessions;
                tell(Some(&mut shown));
            }
            Ok(Event::PullRequestCommentStates { pulls })
                if work.version >= tsumugi_protocol::PULL_REQUEST_COMMENTS =>
            {
                have_stream = true;
                shown.new_pull_feedback = feedback.take(pulls);
                if !shown.new_pull_feedback.is_empty() {
                    tell(Some(&mut shown));
                }
            }
            Ok(_) => {}
            Err(error) => return error,
        }
    }
}

/// The hosts' identities, as the gateway tells them.
pub async fn info(remote: &Remote) -> Result<RemoteInfo, LinkError> {
    let read = tokio::time::timeout(STEP, remote.info())
        .await
        .map_err(|_| LinkError::Lost("the gateway did not answer".into()))?;
    read_info(read)
}

fn read_info(read: Result<Vec<u8>, tsumugi_net::Error>) -> Result<RemoteInfo, LinkError> {
    let bytes = match read {
        Ok(bytes) if bytes.is_empty() => return Err(LinkError::WorkUnavailable),
        Err(tsumugi_net::Error::Io(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err(LinkError::WorkUnavailable);
        }
        other => other?,
    };
    let info: RemoteInfo =
        serde_json::from_slice(&bytes).map_err(|e| LinkError::Lost(e.to_string()))?;
    info.validate().map_err(LinkError::Lost)?;
    Ok(info)
}

/// A normal prompt, or a reply naming the wait it answers.
fn submit(
    session: &str,
    agent: Agent,
    wait: Option<u64>,
    text: &str,
    images: Vec<PathBuf>,
) -> Request {
    Request::Ask {
        asked: 1,
        ask: Box::new(Ask::SubmitPrompt {
            session: session.into(),
            agent,
            text: text.into(),
            images,
            wait,
        }),
    }
}

async fn prepare_prompt(
    work: &mut Work,
    identity: &RemoteInfo,
    epoch: u64,
    prompt: &OutgoingPrompt,
    mut still_current: impl FnMut() -> bool,
) -> Result<(String, Vec<PathBuf>), Outcome> {
    // Every file is checked before anything is uploaded, so a refusal
    // leaves nothing kept on the work machine.
    check_files(work.version, &prompt.files)?;
    let mut paths = Vec::with_capacity(prompt.images.len());
    for image in &prompt.images {
        check_current(&mut still_current)?;
        let path = keep_image(work, stamp(identity, epoch), &image.mime, &image.bytes).await?;
        paths.push(path);
    }
    check_current(&mut still_current)?;
    let files = keep_files(work, identity, epoch, &prompt.files, false).await?;
    let text = with_references(&prompt.text, &files);
    Ok((text, paths))
}

/// Submit once, to the host whose work the user saw.
pub async fn send_prompt(
    remote: &Remote,
    identity: &RemoteInfo,
    prompt: &OutgoingPrompt,
    agent: Agent,
    mut still_current: impl FnMut() -> bool,
) -> Outcome {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        let (text, paths) =
            prepare_prompt(&mut work, identity, epoch, prompt, &mut still_current).await?;
        let request = submit(&prompt.session, agent, prompt.wait, &text, paths);
        check_current(still_current)?;
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied {
        Ok(status) => settled(status),
        Err(outcome) => outcome,
    }
}

/// The ask that presses `replies` for the wait `wait` of `session`, in the
/// work protocol `version`, or why that version cannot take them: one that
/// speaks only the first answer takes a single question that takes one option.
fn answer(
    version: Version,
    session: &str,
    agent: Agent,
    wait: u64,
    replies: Vec<QuestionReply>,
) -> Result<Request, String> {
    if agent != Agent::Claude && version < tsumugi_protocol::QUESTION_DETAILS {
        return Err("the work machine is too old to answer this dialog from a phone".into());
    }
    let ask = if version >= QUESTIONS_ANSWER {
        Ask::AnswerQuestions {
            session: session.into(),
            agent,
            wait,
            replies,
        }
    } else if version >= QUESTION_ANSWER {
        let answer = match replies.as_slice() {
            [reply] if !reply.multiple => match (reply.picked.as_slice(), &reply.own) {
                ([number], None) => QuestionAnswer::Option { number: *number },
                ([], Some(text)) => QuestionAnswer::Own {
                    number: reply.options.saturating_add(1),
                    text: text.clone(),
                },
                _ => return Err("the answer holds nothing to press".into()),
            },
            _ => {
                return Err(
                    "the work machine is too old to take this answer from a phone; answer at a window"
                        .into(),
                );
            }
        };
        Ask::AnswerQuestion {
            session: session.into(),
            agent,
            wait,
            answer,
        }
    } else {
        return Err(
            "the work machine is too old to take an answer from a phone; answer at a window".into(),
        );
    };
    Ok(Request::Ask {
        asked: 1,
        ask: Box::new(ask),
    })
}

/// The ask that gives `answer` to the permission request `request` of the
/// wait `wait` of `session`, in the work protocol `version`, or why that
/// version cannot take it.
fn permission_answer(
    version: Version,
    session: &str,
    agent: Agent,
    wait: u64,
    request: u64,
    answer: PermissionAnswer,
) -> Result<Request, String> {
    if version < PERMISSION_ANSWER {
        return Err(
            "the work machine is too old to take a permission answer from a phone; answer at a window"
                .into(),
        );
    }
    Ok(Request::Ask {
        asked: 1,
        ask: Box::new(Ask::AnswerPermission {
            session: session.into(),
            agent,
            wait,
            request,
            answer,
        }),
    })
}

/// Answer the permission dialog of a session once, to the host whose work the
/// user saw.
pub async fn send_permission(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: (&str, Agent, u64, u64),
    answer: PermissionAnswer,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let (session, agent, wait, request) = ask;
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        let request = permission_answer(work.version, session, agent, wait, request, answer)
            .map_err(|why| not_sent(&why))?;
        check_current(still_current)?;
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied {
        Ok(status) => settled(status),
        Err(outcome) => outcome,
    }
}

/// Send the messages waiting in a session's queue now, once, to the host
/// whose work the user saw. A host older than [`QUEUE_NOW`] has no ask for it.
pub async fn send_queued_now(
    remote: &Remote,
    identity: &RemoteInfo,
    session: &str,
    agent: Agent,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        if work.version < QUEUE_NOW {
            return Err(not_sent(
                "the work machine is too old to send queued messages now; update it",
            ));
        }
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::SendQueuedNow {
                session: session.into(),
                agent,
            }),
        };
        check_current(still_current)?;
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied {
        Ok(status) => settled(status),
        Err(outcome) => outcome,
    }
}

/// Answer a question once, to the host whose work the user saw.
pub async fn send_answer(
    remote: &Remote,
    identity: &RemoteInfo,
    session: &str,
    agent: Agent,
    wait: u64,
    replies: Vec<QuestionReply>,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        let request =
            answer(work.version, session, agent, wait, replies).map_err(|why| not_sent(&why))?;
        check_current(still_current)?;
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied {
        Ok(status) => settled(status),
        Err(outcome) => outcome,
    }
}

async fn keep_image(
    work: &mut Work,
    stamp: MutationStamp,
    mime: &str,
    bytes: &[u8],
) -> Result<PathBuf, Outcome> {
    if !matches!(mime, "image/png" | "image/jpeg") || bytes.is_empty() {
        return Err(not_sent("The attachment is not a prepared image"));
    }
    if bytes.len() > MAX_PROMPT_IMAGE_BYTES as usize {
        return Err(not_sent("The attachment is too large to upload"));
    }
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    let ask = Ask::KeepImage {
        mime: mime.into(),
        data,
    };
    keep(work, stamp, ask, "image").await
}

/// Why none of `files` can be uploaded to a work host speaking `version`:
/// one before [`KEEP_FILE`] cannot read the ask, and a file beyond the limit
/// does not fit in one.
pub(crate) fn check_files(version: Version, files: &[PromptFile]) -> Result<(), Outcome> {
    if files.is_empty() {
        return Ok(());
    }
    if version < KEEP_FILE {
        return Err(not_sent("Update the work machine to attach files"));
    }
    match files
        .iter()
        .find(|file| file.bytes.len() > MAX_PROMPT_FILE_BYTES as usize)
    {
        Some(file) => Err(not_sent(format!(
            "{} is larger than the {} KiB limit for attached files",
            file.name,
            MAX_PROMPT_FILE_BYTES / 1024
        ))),
        None => Ok(()),
    }
}

/// Keep each of `files` on the work machine, in order, for as long as the
/// prompt lasts or, with `persist`, as long as the work host keeps its data,
/// and answer where each was kept.
pub(crate) async fn keep_files(
    work: &mut Work,
    identity: &RemoteInfo,
    epoch: u64,
    files: &[PromptFile],
    persist: bool,
) -> Result<Vec<PathBuf>, Outcome> {
    check_files(work.version, files)?;
    let mut paths = Vec::with_capacity(files.len());
    for file in files {
        let ask = Ask::KeepFile {
            name: file.name.clone(),
            data: base64::engine::general_purpose::STANDARD.encode(&file.bytes),
            persist,
        };
        paths.push(keep(work, stamp(identity, epoch), ask, "file").await?);
    }
    Ok(paths)
}

/// Send an ask that keeps something, and read where it was kept.
async fn keep(
    work: &mut Work,
    stamp: MutationStamp,
    ask: Ask,
    what: &str,
) -> Result<PathBuf, Outcome> {
    let request = Request::Ask {
        asked: 1,
        ask: Box::new(ask),
    };
    let status = apply(work, stamp, request)
        .await
        .map_err(|error| not_sent(format!("Could not upload the {what}: {error}")))?;
    match status {
        MutationState::Result { answer } => match *answer {
            Answer::Kept { path } => return Ok(path),
            Answer::Failed { text } => return Err(not_sent(text)),
            _ => {}
        },
        MutationState::Rejected { text } => return Err(not_sent(text)),
        _ => {}
    }
    Err(not_sent(format!(
        "The work machine did not confirm the {what} upload"
    )))
}

pub(crate) async fn read_pull_feedback(
    remote: &Remote,
    identity: &RemoteInfo,
    pull: PullKey,
) -> Result<PullFeedback, String> {
    let (mut work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if work.version < tsumugi_protocol::PULL_REQUEST_COMMENTS || !same_hosts(&hello, identity) {
        return Err("Review comments are unavailable on this connection".into());
    }
    work.ask_with_timeout(Ask::ReadPullRequestComments { pull }, OUTCOME)
        .await
        .map_err(|error| error.to_string())?
        .try_into()
}

pub(crate) async fn send_pull_feedback(
    remote: &Remote,
    identity: &RemoteInfo,
    pull: PullKey,
    entries: Vec<PullFeedbackSelection>,
    still_current: impl FnOnce() -> bool,
) -> PullFeedbackDelivery {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        if work.version < tsumugi_protocol::PULL_REQUEST_COMMENTS {
            return Err(not_sent("The work host does not support review comments"));
        }
        check_current(still_current)?;
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::SendPullRequestComments {
                pull,
                entries: entries.into_iter().map(Into::into).collect(),
            }),
        };
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied {
        Ok(MutationState::Result { answer }) => match *answer {
            Answer::PullRequestCommentsSent { delivery } => delivery.into(),
            Answer::Failed { text } => PullFeedbackDelivery::Failed { why: text },
            Answer::Unconfirmed { text } => PullFeedbackDelivery::Unconfirmed { why: text },
            _ => PullFeedbackDelivery::Unconfirmed {
                why: "The work host did not say where the comments went".into(),
            },
        },
        Ok(status) => settled(status).into(),
        Err(outcome) => outcome.into(),
    }
}

pub async fn open_bot(
    remote: &Remote,
    identity: &RemoteInfo,
    project: String,
    bot: String,
    still_current: impl FnOnce() -> bool,
) -> Result<String, String> {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::EnterBotChat { project, bot }),
        };
        check_current(still_current)?;
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    chat_result(applied, "the Home Chat opened")
}

pub async fn start_side_chat(
    remote: &Remote,
    identity: &RemoteInfo,
    prompt: &OutgoingPrompt,
    item: Option<u64>,
    mut still_current: impl FnMut() -> bool,
) -> Result<String, String> {
    let applied = async {
        let (mut work, epoch, hello) = open_mutation_hello(remote, identity).await?;
        if !hello.supports_bot_side_chat(work.version) {
            return Err(not_sent("The work machine does not support side chats"));
        }
        let session = prompt.session.clone();
        let ask = if let Some(item) = item {
            Ask::StartBotSideChatFromQueued { session, item }
        } else {
            let (text, images) =
                prepare_prompt(&mut work, identity, epoch, prompt, &mut still_current).await?;
            Ask::StartBotSideChat {
                session,
                text,
                images,
            }
        };
        check_current(still_current)?;
        apply(
            &mut work,
            stamp(identity, epoch),
            Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            },
        )
        .await
        .map_err(unknown)
    }
    .await;
    chat_result(applied, "the side chat started")
}

fn chat_result(
    applied: Result<MutationState, Outcome>,
    confirmation: &str,
) -> Result<String, String> {
    let outcome = match applied {
        Ok(MutationState::Result { answer }) => match *answer {
            Answer::BotChat { session } => return Ok(session),
            Answer::Failed { text } => return Err(text),
            _ => {
                return Err(format!(
                    "The work machine did not confirm that {confirmation}"
                ));
            }
        },
        Ok(status) => settled(status),
        Err(outcome) => outcome,
    };
    Err(match outcome {
        Outcome::NotSent { why } | Outcome::Refused { why } => why,
        Outcome::Sent | Outcome::Unknown { .. } => {
            format!("The work machine did not confirm that {confirmation}")
        }
    })
}

pub(crate) async fn direct_ask(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> Result<Answer, String> {
    let (mut work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if !same_hosts(&hello, identity) || !still_current() {
        return Err("The selection or connection changed".into());
    }
    check_direct(work.version, &ask)?;
    work.ask(ask).await.map_err(|error| error.to_string())
}

pub(crate) fn check_direct(version: Version, ask: &Ask) -> Result<(), String> {
    // Only a host that asks for missing names can receive this answer.
    if matches!(ask, Ask::AnswerSecrets { .. }) {
        return Ok(());
    }
    if matches!(
        ask,
        Ask::ListProjectSecrets { .. }
            | Ask::SaveProjectSecret { .. }
            | Ask::DeleteProjectSecret { .. }
    ) {
        return if version >= tsumugi_protocol::PROJECT_SECRETS {
            Ok(())
        } else {
            Err("Update Tsumugi on the work machine to manage Secrets and Variables".into())
        };
    }
    let needed = if matches!(ask, Ask::ReadBotSlack { .. } | Ask::ChangeBotSlack { .. }) {
        tsumugi_protocol::BOT_SLACK
    } else if matches!(ask, Ask::ReadBotChat { .. }) {
        tsumugi_protocol::BOT_HOME_CHAT
    } else {
        tsumugi_protocol::BOT_CONNECTORS
    };
    if version < needed {
        return Err("Update Tsumugi on the work machine to read these bot settings".into());
    }
    Ok(())
}

pub(crate) async fn change_project(
    remote: &Remote,
    identity: &RemoteInfo,
    change: crate::projects::ProjectChange,
    still_current: impl FnOnce() -> bool,
) -> crate::projects::ProjectOutcome {
    let applied = async {
        let ask = change.ask().map_err(not_sent)?;
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        check_current(still_current)?;
        apply(
            &mut work,
            stamp(identity, epoch),
            Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            },
        )
        .await
        .map_err(unknown)
    }
    .await;
    match applied {
        Ok(status) => settled(status),
        Err(outcome) => outcome,
    }
    .into()
}

pub(crate) async fn change_bot(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> crate::BotEditOutcome {
    use crate::BotEditOutcome;

    let applied = async {
        let (mut work, epoch, hello) = open_mutation_hello(remote, identity).await?;
        if work.version < tsumugi_protocol::BOT_EDIT_CHECKED {
            return Err(not_sent("Update Tsumugi on the work machine to edit bots"));
        }
        if matches!(ask, Ask::SetBotCrossProjectRead { .. })
            && !hello.supports_bot_cross_project_read(work.version)
        {
            return Err(not_sent(
                "Update Tsumugi on the work machine to let a bot read all projects",
            ));
        }
        if matches!(ask, Ask::SetBotMcpServer { .. })
            && !hello.supports_bot_mcp_servers(work.version)
        {
            return Err(not_sent(
                "Update Tsumugi on the work machine to choose a bot's MCP servers",
            ));
        }
        if matches!(ask, Ask::TidyBot { end_chat: true, .. })
            && !hello.supports_tidy_and_end(work.version)
        {
            return Err(not_sent(
                "Update Tsumugi on the work machine to use Tidy & end",
            ));
        }
        if matches!(ask, Ask::SetTrigger { .. }) && !hello.supports_event_triggers(work.version) {
            return Err(not_sent(
                "Update Tsumugi on the work machine to start a bot on an event",
            ));
        }
        check_current(still_current)?;
        apply(
            &mut work,
            stamp(identity, epoch),
            Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            },
        )
        .await
        .map_err(unknown)
    }
    .await;
    match applied {
        Ok(MutationState::Result { answer }) => match *answer {
            Answer::Done => BotEditOutcome::Done,
            Answer::BotChatReserved => BotEditOutcome::Reserved,
            Answer::BotChatWaits { what } => BotEditOutcome::Waits { what },
            Answer::Failed { text } => BotEditOutcome::Failed { why: text },
            Answer::Unconfirmed { text } => BotEditOutcome::Unknown { why: text },
            _ => BotEditOutcome::Unknown {
                why: "The work machine did not confirm the bot change".into(),
            },
        },
        Ok(MutationState::Retired | MutationState::Unknown | MutationState::Accepted) => {
            BotEditOutcome::Unknown {
                why: "The work machine did not confirm the bot change".into(),
            }
        }
        Ok(status) => settled(status).into(),
        Err(outcome) => outcome.into(),
    }
}

/// Ask the paired host directly. Login secrets do not enter the mutation path.
pub async fn phone_login(
    remote: &Remote,
    identity: &RemoteInfo,
    request: PhoneLoginAsk,
    still_current: impl FnOnce() -> bool,
) -> Result<Option<Answer>, String> {
    let (mut work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if hello.endpoint.as_ref() != Some(&identity.work) || !still_current() {
        return Err("The connection changed before contacting the login program".into());
    }
    if work.version < PHONE_LOGIN {
        return Ok(None);
    }
    work.ask(Ask::PhoneLogin(request))
        .await
        .map(Some)
        .map_err(|error| error.to_string())
}

/// The profiles whose agent has usage limits, as the work host lists them;
/// none from a work host that predates the ask.
pub async fn usage_profiles(
    remote: &Remote,
    identity: &RemoteInfo,
    still_current: impl FnOnce() -> bool,
) -> Result<Option<Vec<tsumugi_protocol::UsageProfile>>, String> {
    let (mut work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if hello.endpoint.as_ref() != Some(&identity.work) || !still_current() {
        return Err("The connection changed before listing the profiles".into());
    }
    if work.version < PROFILE_USAGE {
        return Ok(None);
    }
    match work.ask(Ask::UsageProfiles).await {
        Ok(Answer::UsageProfiles { profiles }) => Ok(Some(profiles)),
        Ok(Answer::Failed { text }) => Err(text),
        Ok(_) => Err("The work machine did not list its profiles".into()),
        Err(error) => Err(error.to_string()),
    }
}

/// The bytes of a `data:` URL the work host made of an image, with its kind.
fn from_data_url(url: &str) -> Option<Vec<u8>> {
    let (head, data) = url.strip_prefix("data:")?.split_once(',')?;
    if !head.ends_with(";base64") {
        return None;
    }
    base64::engine::general_purpose::STANDARD.decode(data).ok()
}

/// An image on the work machine, as its bytes: whole, or as the small copy a
/// list draws. None when the host cannot read or show it.
pub async fn picture(
    remote: &Remote,
    identity: &RemoteInfo,
    path: std::path::PathBuf,
    whole: bool,
    still_current: impl FnOnce() -> bool,
) -> Result<Option<Vec<u8>>, String> {
    let (mut work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if hello.endpoint.as_ref() != Some(&identity.work) || !still_current() {
        return Err("The connection changed before the picture was read".into());
    }
    match work.ask(Ask::Picture { path, whole }).await {
        Ok(Answer::Picture { url }) => Ok(url.as_deref().and_then(from_data_url)),
        Ok(Answer::Failed { text }) => Err(text),
        Ok(_) => Err("The work machine did not send the picture".into()),
        Err(error) => Err(error.to_string()),
    }
}

fn not_sent(why: impl ToString) -> Outcome {
    Outcome::NotSent {
        why: why.to_string(),
    }
}

fn unknown(error: LinkError) -> Outcome {
    Outcome::Unknown {
        why: error.to_string(),
    }
}

fn check_current(still_current: impl FnOnce() -> bool) -> Result<(), Outcome> {
    if still_current() {
        Ok(())
    } else {
        Err(not_sent("the session or connection changed before sending"))
    }
}

async fn open_mutation(remote: &Remote, identity: &RemoteInfo) -> Result<(Work, u64), Outcome> {
    let (work, epoch, _) = open_mutation_hello(remote, identity).await?;
    Ok((work, epoch))
}

/// [`open_mutation`], with what the work host advertised, for a change that
/// needs an explicit advertisement.
async fn open_mutation_hello(
    remote: &Remote,
    identity: &RemoteInfo,
) -> Result<(Work, u64, Hello), Outcome> {
    let (mut work, hello) = Work::open_ask(remote).await.map_err(not_sent)?;
    if !same_hosts(&hello, identity) {
        return Err(not_sent("the work or terminal host changed"));
    }
    let epoch = mutation_epoch(&mut work).await.map_err(not_sent)?;
    Ok((work, epoch, hello))
}

async fn mutation_epoch(work: &mut Work) -> Result<u64, LinkError> {
    match work.ask(Ask::MutationEpoch).await? {
        Answer::MutationEpoch { epoch } => Ok(epoch),
        _ => Err(LinkError::Lost(
            "the work machine takes no replies from a phone".into(),
        )),
    }
}

fn stamp(identity: &RemoteInfo, epoch: u64) -> MutationStamp {
    MutationStamp {
        instance: identity.instance.clone(),
        work: identity.work.generation.clone(),
        terminal: identity.terminal.generation.clone(),
        epoch,
        id: uuid::Uuid::new_v4().simple().to_string(),
    }
}

async fn apply(
    work: &mut Work,
    stamp: MutationStamp,
    request: Request,
) -> Result<MutationState, LinkError> {
    let apply = Ask::Apply {
        stamp: stamp.clone(),
        request: Box::new(request),
    };
    tokio::time::timeout(OUTCOME, async {
        let mut answer = work.ask(apply).await?;
        loop {
            match answer {
                Answer::Mutation {
                    status: MutationState::Accepted,
                } => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    answer = work
                        .ask(Ask::MutationStatus {
                            stamp: stamp.clone(),
                        })
                        .await?;
                }
                Answer::Mutation { status } => return Ok(status),
                _ => {
                    return Err(LinkError::Lost(
                        "the work machine did not confirm the request".into(),
                    ));
                }
            }
        }
    })
    .await
    .map_err(|_| LinkError::Lost("the work machine took too long to confirm the request".into()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_ports_only_while_visible() {
        let mut shown = Shown::default();
        for open in [false, true, false] {
            shown.machine_ports = open;
            let Next::Ask(request) = shown.update_sight() else {
                panic!()
            };
            assert!(matches!(*request,Request::Watch(s) if s.all_ports==open));
            if open {
                assert_eq!(
                    shown.set_paused(true),
                    Next::Ask(Box::new(Request::Watch(Box::default())))
                );
                shown.set_paused(false);
            }
        }
    }
    #[test]
    fn a_paused_display_has_empty_sight_and_restores_its_interests() {
        let mut shown = Shown {
            session: Some("a".into()),
            usage: true,
            reads_task_usage: true,
            task_usage: Some("task".into()),
            ..Shown::default()
        };
        let Next::Ask(foreground) = shown.update_sight() else {
            panic!("foreground sight")
        };
        assert!(matches!(&*foreground, Request::Watch(sight) if
            sight.details && sight.session.as_deref() == Some("a") &&
            sight.agents && sight.task_usage.as_deref() == Some("task")));
        assert_eq!(
            shown.set_paused(true),
            Next::Ask(Box::new(Request::Watch(Box::default())))
        );
        assert_eq!(shown.set_paused(false), Next::Ask(foreground));
    }

    #[tokio::test]
    async fn a_retained_display_restores_sight_and_catches_up_on_the_same_stream() {
        use tokio::sync::{mpsc, watch};
        use tsumugi_protocol::{BOT_EDIT_CHECKED, OBSIDIAN_VAULT};

        let cases: &[(&[Version], bool)] = &[
            (&[BOT_EDIT_CHECKED], false),
            (&[BOT_EDIT_CHECKED, OBSIDIAN_VAULT], false),
            (&[BOT_EDIT_CHECKED, DISPLAY_WATCH_BARRIER], true),
            (
                &[BOT_EDIT_CHECKED, DISPLAY_WATCH_BARRIER, OBSIDIAN_VAULT],
                true,
            ),
        ];
        for &(speaks, supports_barrier) in cases {
            let version = versions(SPOKEN, speaks).unwrap();
            assert_eq!(Some(version), speaks.last().copied());
            let (app, host) = tokio::io::duplex(16_384);
            let (read, requests) = tokio::io::split(app);
            let mut work = Work {
                events: Frames::new(BufReader::new(read)),
                requests,
                version,
            };
            let (read, mut events) = tokio::io::split(host);
            let mut requests = Frames::new(BufReader::new(read));
            let (_selected, selection) = watch::channel(Some("a".into()));
            let (_shown, usage) = watch::channel(true);
            let (_session, session_usage) = watch::channel(false);
            let (display, phase) = watch::channel(DisplayPhase::default());
            let (tell, mut told) = mpsc::unbounded_channel();
            let app = tokio::spawn(async move {
                watch_patches(
                    &mut work,
                    speaks,
                    Views {
                        selection,
                        usage,
                        session_usage,
                        machine_ports: None,
                        task_usage: None,
                        earlier: None,
                        issue_pulls: None,
                        display: Some(phase),
                    },
                    false,
                    |shown, revision| {
                        tell.send((revision, shown.map(|shown| shown.work.seq)))
                            .unwrap()
                    },
                )
                .await
            });

            tokio::time::timeout(STEP, async {
                let take = |line: Option<String>| decode::<Request>(line.unwrap()).unwrap();
                let initial_snapshot: Event = snapshot().seq(5).into();
                events
                    .write_all(encode(&initial_snapshot).as_bytes())
                    .await
                    .unwrap();
                let initial = take(requests.next().await.unwrap());
                assert!(matches!(&initial, Request::Watch(sight) if sight.agents));
                assert_eq!(told.recv().await, Some((0, Some(Seq(5)))));

                display.send_replace(DisplayPhase {
                    foreground: false,
                    revision: 1,
                });
                assert_eq!(
                    take(requests.next().await.unwrap()),
                    Request::Watch(Box::default())
                );
                let base_patch: Event = patch(6).into();
                events
                    .write_all(encode(&base_patch).as_bytes())
                    .await
                    .unwrap();

                display.send_replace(DisplayPhase {
                    foreground: true,
                    revision: 2,
                });
                if !supports_barrier {
                    assert!(
                        requests.next().await.unwrap().is_none(),
                        "a host advertising {speaks:?} needs a fresh stream"
                    );
                    assert!(app.await.unwrap().passing());
                    return;
                }
                assert_eq!(take(requests.next().await.unwrap()), initial);
                let Request::WatchBarrier { asked } = take(requests.next().await.unwrap()) else {
                    panic!("expected a barrier on the existing stream");
                };
                assert!(told.try_recv().is_err());
                let catch_up: Event = patch(7).into();
                events
                    .write_all(encode(&catch_up).as_bytes())
                    .await
                    .unwrap();
                events
                    .write_all(encode(&Event::WatchBarrierAck { asked, seq: Seq(7) }).as_bytes())
                    .await
                    .unwrap();
                assert_eq!(told.recv().await, Some((2, Some(Seq(7)))));

                // The only indication of a dropped final patch is the barrier's sequence.
                display.send_replace(DisplayPhase {
                    foreground: false,
                    revision: 3,
                });
                assert_eq!(
                    take(requests.next().await.unwrap()),
                    Request::Watch(Box::default())
                );
                display.send_replace(DisplayPhase {
                    foreground: true,
                    revision: 4,
                });
                assert_eq!(take(requests.next().await.unwrap()), initial);
                let Request::WatchBarrier { asked: resume } = take(requests.next().await.unwrap())
                else {
                    panic!("expected a new barrier for the second resume");
                };
                assert!(resume > asked);
                // The old reply matches the phone's sequence, but not this resume.
                for (asked, seq) in [(asked, Seq(7)), (resume, Seq(8))] {
                    events
                        .write_all(encode(&Event::WatchBarrierAck { asked, seq }).as_bytes())
                        .await
                        .unwrap();
                }
                assert_eq!(told.recv().await, Some((4, None)));
                assert_eq!(take(requests.next().await.unwrap()), Request::Snapshot);
                // An acknowledgement from before recovery cannot make the display live.
                for event in [
                    Event::WatchBarrierAck {
                        asked: resume,
                        seq: Seq(7),
                    },
                    snapshot().seq(8).into(),
                ] {
                    events.write_all(encode(&event).as_bytes()).await.unwrap();
                }
                let Request::WatchBarrier { asked: recovered } =
                    take(requests.next().await.unwrap())
                else {
                    panic!("expected a barrier after the new snapshot");
                };
                assert!(recovered > resume);
                assert!(told.try_recv().is_err());
                events
                    .write_all(
                        encode(&Event::WatchBarrierAck {
                            asked: recovered,
                            seq: Seq(8),
                        })
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                assert_eq!(told.recv().await, Some((4, Some(Seq(8)))));

                // A missing patch invalidates the live view and resynchronizes it.
                let gap: Event = patch(10).into();
                events.write_all(encode(&gap).as_bytes()).await.unwrap();
                assert_eq!(told.recv().await, Some((4, None)));
                assert_eq!(take(requests.next().await.unwrap()), Request::Snapshot);

                // The caller receives a passing failure when the stream hangs up.
                drop(events);
                drop(requests);
                assert!(app.await.unwrap().passing());
            })
            .await
            .unwrap();
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_burst_of_patches_is_told_at_once_and_then_together() {
        use tokio::sync::{mpsc, watch};

        let version = versions(SPOKEN, SPOKEN).unwrap();
        let (app, host) = tokio::io::duplex(1 << 20);
        let (read, requests) = tokio::io::split(app);
        let mut work = Work {
            events: Frames::new(BufReader::new(read)),
            requests,
            version,
        };
        let (_requests, mut events) = tokio::io::split(host);
        let (_selected, selection) = watch::channel(None);
        let (_shown, usage) = watch::channel(false);
        let (_session, session_usage) = watch::channel(false);
        let (tell, mut told) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            watch_patches(
                &mut work,
                SPOKEN,
                Views {
                    selection,
                    usage,
                    session_usage,
                    machine_ports: None,
                    task_usage: None,
                    earlier: None,
                    issue_pulls: None,
                    display: None,
                },
                false,
                |shown, _| tell.send(shown.map(|shown| shown.work.seq)).unwrap(),
            )
            .await
        });
        let first: Event = snapshot().seq(5).into();
        events.write_all(encode(&first).as_bytes()).await.unwrap();
        assert_eq!(told.recv().await, Some(Some(Seq(5))));
        // Quiet for longer than patches are gathered: the next is told at once.
        tokio::time::sleep(GATHER * 2).await;
        let asked = tokio::time::Instant::now();
        for seq in 6..=30 {
            let event: Event = patch(seq).into();
            events.write_all(encode(&event).as_bytes()).await.unwrap();
        }
        assert_eq!(told.recv().await, Some(Some(Seq(6))));
        assert!(asked.elapsed() < GATHER);
        assert_eq!(told.recv().await, Some(Some(Seq(30))));
        assert!(asked.elapsed() <= GATHER * 2);
        tokio::time::sleep(GATHER * 3).await;
        assert!(told.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_silent_retained_watch_times_out_instead_of_becoming_live() {
        let deadline = Some(tokio::time::Instant::now());
        assert!(
            read_until(deadline, std::future::pending())
                .await
                .unwrap_err()
                .passing()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn unrelated_events_do_not_extend_the_resume_deadline() {
        let deadline = Some(tokio::time::Instant::now() + STEP);
        for _ in 0..STEP.as_secs() {
            assert_eq!(
                read_until(deadline, std::future::ready(Ok(Event::Pong))).await,
                Ok(Event::Pong)
            );
            tokio::time::advance(Duration::from_secs(1)).await;
        }
        assert!(
            read_until(deadline, std::future::ready(Ok(Event::Pong)))
                .await
                .unwrap_err()
                .passing()
        );
    }

    #[test]
    fn an_image_the_host_sends_as_a_data_url_is_read_as_its_bytes() {
        assert_eq!(
            from_data_url("data:image/png;base64,iVBORw0KGgo="),
            Some(b"\x89PNG\r\n\x1a\n".to_vec())
        );
        for refused in [
            "",
            "image/png;base64,AAAA",
            "data:image/png,AAAA",
            "data:x;base64,!!",
        ] {
            assert_eq!(from_data_url(refused), None, "{refused}");
        }
    }

    mod connector_login_gateway;
    mod console_gateway;
    mod ended_gateway;
    #[cfg(unix)]
    mod files;
    #[cfg(unix)]
    mod images;
    mod issues;
    mod lessons_gateway;
    #[cfg(unix)]
    mod mcp_servers_gateway;
    #[cfg(unix)]
    mod projects_gateway;
    mod readiness_gateway;
    mod reports_gateway;
    #[cfg(unix)]
    mod review_gateway;
    mod review_resume_gateway;
    mod settings_gateway;
    #[cfg(unix)]
    mod skills_gateway;
    mod voice_input_gateway;
    use tsumugi_model::State;
    use tsumugi_model::testing::session;
    use tsumugi_protocol::testing::{listed, patch, snapshot};
    use tsumugi_protocol::{Seq, SystemUsage, TreeChange};

    use crate::usage::system_resources;

    #[test]
    fn versions_that_share_none_say_which_side_is_to_update() {
        let v = Version;
        assert_eq!(versions(&[v(9)], &[v(8), v(9)]), Ok(v(9)));
        assert_eq!(versions(&[v(9)], &[v(10)]), Err(LinkError::AppTooOld));
        assert_eq!(versions(&[v(9)], &[v(8)]), Err(LinkError::HostTooOld));
        assert_eq!(versions(&[v(9)], &[]), Err(LinkError::HostTooOld));
    }

    #[test]
    fn a_snapshot_patch_or_answer_that_cannot_be_read_is_told_as_an_app_too_old_for_the_host() {
        let work = encode(&Event::Snapshot(Box::new(work_with(&[("a", 1)]))));
        assert!(matches!(read(&work), Ok(Some(Event::Snapshot(_)))));
        for line in [
            r#"{"type":"snapshot","seq":"nonsense"}"#,
            r#"{"type":"patch","seq":1,"changes":[{"tree":{"kind":"no_such_change"}}]}"#,
            r#"{"type":"answer","asked":1,"answer":{"kind":"no_such_answer"}}"#,
        ] {
            assert_eq!(read(line).unwrap_err(), LinkError::AppTooOld, "{line}");
        }
        assert!(!LinkError::AppTooOld.passing());
    }

    #[test]
    fn an_event_of_a_kind_the_window_does_not_know_is_skipped() {
        assert_eq!(read(r#"{"type":"from_the_future","x":1}"#), Ok(None));
        assert_eq!(read("not json"), Ok(None));
    }

    #[test]
    fn a_refusal_of_the_phone_is_told_apart_from_a_machine_that_cannot_be_reached() {
        assert_eq!(
            LinkError::from(tsumugi_net::Error::NotPaired),
            LinkError::NotPaired
        );
        assert_eq!(
            LinkError::from(tsumugi_net::Error::OtherServer),
            LinkError::OtherMachine
        );
        let lost = LinkError::from(tsumugi_net::Error::Unreachable("w:47130".into()));
        assert!(lost.passing());
        assert!(!LinkError::NotPaired.passing());
        assert!(!LinkError::AppTooOld.passing());
    }

    #[tokio::test]
    async fn a_gateway_that_closes_before_the_work_host_hello_can_be_retried() {
        use std::io::{Error, ErrorKind};
        let failed = hello(Ok(Err(Error::from(ErrorKind::UnexpectedEof)))).unwrap_err();
        assert_eq!(failed, LinkError::WorkUnavailable);
        assert!(failed.passing());
        assert_eq!(hello(Ok(Ok(None))).unwrap_err(), failed);
        let timed_out = tokio::time::timeout(Duration::ZERO, std::future::pending()).await;
        assert_eq!(hello(timed_out).unwrap_err(), failed);
    }

    #[test]
    fn an_authenticated_gateway_without_host_information_can_be_retried() {
        use std::io::{Error, ErrorKind};

        assert_eq!(read_info(Ok(Vec::new())), Err(LinkError::WorkUnavailable));
        let closed = tsumugi_net::Error::Io(Error::from(ErrorKind::UnexpectedEof));
        assert_eq!(read_info(Err(closed)), Err(LinkError::WorkUnavailable));
        assert_eq!(
            read_info(Err(tsumugi_net::Error::NotPaired)),
            Err(LinkError::NotPaired)
        );
    }

    fn waits(ids: &[(&str, u64)]) -> TreeChange {
        TreeChange::Waits {
            waits: ids.iter().map(|(id, n)| (id.to_string(), *n)).collect(),
            replies: None,
        }
    }

    fn work_with(ids: &[(&str, u64)]) -> WorkSnapshot {
        snapshot()
            .seq(5)
            .listed(listed().sessions(ids.iter().map(|(id, _)| session(*id).state(State::Done))))
            .with(|w| {
                w.tree.waits = ids.iter().map(|(id, n)| (id.to_string(), *n)).collect();
            })
            .build()
    }

    #[test]
    fn a_snapshot_asks_the_host_to_read_the_conversations_of_the_sessions_that_wait() {
        let mut shown = Shown::default();

        let next = shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1)]))));

        let Next::Ask(request) = next else {
            panic!("{next:?}")
        };
        assert_eq!(
            *request,
            Request::Watch(Box::new(sight(
                None,
                ["a".to_string()].into_iter().collect(),
                false
            )))
        );
    }

    #[test]
    fn task_consumption_is_watched_only_while_its_details_are_shown_and_the_host_speaks_it() {
        let mut shown = Shown::default();
        let task = "task-a".to_string();
        assert_eq!(shown.show_task_usage(Some(task.clone())), Next::Nothing);

        shown.reads_task_usage = true;
        let Next::Ask(request) = shown.show_task_usage(Some(task.clone())) else {
            panic!("opening the details did not start a watch");
        };
        let Request::Watch(sight) = *request else {
            panic!("{request:?}")
        };
        assert_eq!(sight.task_usage.as_deref(), Some(task.as_str()));

        let Next::Ask(request) = shown.show_task_usage(None) else {
            panic!("closing the details did not update the watch");
        };
        let Request::Watch(sight) = *request else {
            panic!("{request:?}")
        };
        assert!(sight.task_usage.is_none());
    }

    #[test]
    fn the_notification_watch_leaves_conversation_and_usage_reads_to_the_foreground_client() {
        let mut shown = Shown {
            notifications_only: true,
            ..Shown::default()
        };

        assert_eq!(
            shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1)])))),
            Next::Tell
        );
        assert_eq!(
            shown.take(Event::Patch(patch(6).change(waits(&[("a", 2)])).build())),
            Next::Tell
        );
        assert_eq!(shown.work().tree.waits["a"], 2);
        assert_eq!(shown.show_usage(true), Next::Tell);
        assert_eq!(shown.select(Some("a".into())), Next::Tell);
    }

    #[test]
    fn asks_and_notification_watches_use_the_lean_greeting_only_with_a_host_that_speaks_it() {
        assert!(matches!(
            greeting(true, &[Version(24)]),
            Request::Hello { .. }
        ));
        assert!(matches!(
            greeting(true, &[SESSION_STATES]),
            Request::HelloSessionStates { .. }
        ));
        assert!(matches!(
            greeting(false, &[SESSION_STATES]),
            Request::Hello { .. }
        ));
    }

    #[test]
    fn the_phone_tells_a_host_it_speaks_the_rollup_and_agrees_on_it() {
        let Request::Hello { versions, .. } = greeting(false, &[tsumugi_protocol::TIMELINE_ROLLUP])
        else {
            panic!("a window's greeting");
        };
        assert!(versions.contains(&tsumugi_protocol::TIMELINE_ROLLUP));
        assert_eq!(
            agree(SPOKEN, &[tsumugi_protocol::TIMELINE_ROLLUP]),
            Some(tsumugi_protocol::TIMELINE_ROLLUP)
        );
    }

    #[test]
    fn the_agents_are_in_sight_only_while_the_usage_is_shown() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[]))));

        let watching = |next: Next| match next {
            Next::Ask(request) => match *request {
                Request::Watch(sight) => Some(sight.agents),
                other => panic!("{other:?}"),
            },
            _ => None,
        };
        assert_eq!(watching(shown.show_usage(true)), Some(true));
        assert_eq!(shown.show_usage(true), Next::Nothing);
        // What the machine is read for besides stays as it was.
        let Next::Ask(request) = shown.select(Some("opened".into())) else {
            panic!()
        };
        let Request::Watch(sight) = *request else {
            panic!()
        };
        assert!(sight.agents && sight.session.as_deref() == Some("opened"));
        assert_eq!(watching(shown.show_usage(false)), Some(false));
    }

    #[test]
    fn linked_pull_refresh_follows_overview_and_the_visible_issues() {
        use tsumugi_model::github::{LinkedPull, PullKey, PullStage};
        let key = PullKey {
            repository: "org/repo".into(),
            number: 7,
        };
        let mut work = work_with(&[]);
        work.tree.linked_pulls.insert(
            "issue".into(),
            vec![LinkedPull {
                key: key.clone(),
                title: "Handoff".into(),
                url: "https://github.com/org/repo/pull/7".into(),
                stage: Some(PullStage::Draft),
                stale: false,
            }],
        );
        let wanted = |next| match next {
            Next::Ask(request) => match *request {
                Request::Watch(sight) => sight.linked_pulls,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };
        let mut legacy = Shown::default();
        legacy.take(Event::Snapshot(Box::new(work.clone())));
        assert!(wanted(legacy.show_usage(true)).is_empty());
        assert_eq!(
            legacy.show_issue_pulls(BTreeSet::from(["issue".into()])),
            Next::Nothing
        );

        let mut shown = Shown {
            reads_linked_pulls: true,
            ..Shown::default()
        };
        assert!(wanted(shown.take(Event::Snapshot(Box::new(work)))).is_empty());
        assert!(wanted(shown.show_usage(true)).overview);
        assert!(wanted(shown.show_usage(false)).is_empty());
        let sight = wanted(shown.show_issue_pulls(BTreeSet::from(["issue".into()])));
        assert_eq!(sight.pulls, BTreeSet::from([key]));
        assert!(!sight.overview);
        assert!(wanted(shown.show_issue_pulls(BTreeSet::new())).is_empty());
    }

    #[test]
    fn reading_further_back_is_asked_of_the_open_session_alone() {
        let tails = |next| match next {
            Next::Ask(request) => match *request {
                Request::Watch(sight) => sight.tails,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };
        let ends =
            |a, b| std::collections::BTreeMap::from([("a".to_string(), a), ("b".to_string(), b)]);
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1), ("b", 1)]))));

        assert_eq!(tails(shown.select(Some("a".into()))), ends(TAIL, TAIL));
        let back = Some(("a".to_string(), 2 * TAIL));
        assert_eq!(
            tails(shown.show_earlier(back.clone())),
            ends(2 * TAIL, TAIL)
        );
        assert_eq!(shown.show_earlier(back), Next::Nothing);
        assert_eq!(tails(shown.select(Some("b".into()))), ends(TAIL, TAIL));
    }

    #[test]
    fn the_account_of_the_open_session_alone_is_in_sight_while_its_sheet_shows_usage() {
        use tsumugi_model::Agent;
        use tsumugi_protocol::AgentFacts;

        let facts = |agent, usage_limits| AgentFacts {
            agent,
            program: String::new(),
            usage_url: None,
            usage_limits,
        };
        let mut work = snapshot()
            .seq(5)
            .listed(
                listed().sessions([
                    session("claude")
                        .agent(Agent::Claude)
                        .profile("work", Some("/p/w")),
                    session("cursor").agent(Agent::Cursor),
                ]),
            )
            .build();
        work.agents.agents = vec![facts(Agent::Claude, true), facts(Agent::Cursor, false)];
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work)));
        let watching = |next| match next {
            Next::Ask(request) => match *request {
                Request::Watch(sight) => *sight,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };

        // Nothing is asked for until the sheet shows it.
        let opened = watching(shown.select(Some("claude".into())));
        assert_eq!(opened.usage, None);

        let shown_usage = watching(shown.show_session_usage(true));
        assert_eq!(
            shown_usage.usage,
            Some(Account {
                agent: Agent::Claude,
                home: Some("/p/w".into()),
            })
        );
        // The Overview's reads and the machine's resources stay off.
        assert!(!shown_usage.agents);
        assert_eq!(shown_usage.system, Some(UsageSettings::NONE));
        assert_eq!(shown.show_session_usage(true), Next::Nothing);

        // An agent without usage limits is asked for nothing.
        let cursor = watching(shown.select(Some("cursor".into())));
        assert_eq!(cursor.usage, None);

        shown.select(Some("claude".into()));
        let closed = watching(shown.show_session_usage(false));
        assert_eq!(closed.usage, None);
    }

    #[test]
    fn the_machine_s_resources_are_requested_only_while_the_overview_is_open() {
        let mut shown = Shown::default();
        let watching = |next| match next {
            Next::Ask(request) => match *request {
                Request::Watch(sight) => *sight,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };
        let initial = watching(shown.take(Event::Snapshot(Box::new(work_with(&[])))));
        assert!(!initial.details);
        assert_eq!(initial.system, None);

        let overview = watching(shown.show_usage(true));
        assert!(overview.details);
        assert_eq!(overview.system, Some(UsageSettings::default()));
        assert_eq!(overview.session, None);
        assert!(overview.repositories.is_empty() && !overview.overview);

        shown.select(Some("opened".into()));
        let session = watching(shown.show_usage(false));
        assert!(session.details);
        assert_eq!(session.system, Some(UsageSettings::NONE));
        assert_eq!(session.session.as_deref(), Some("opened"));

        let closed = watching(shown.select(None));
        assert!(!closed.details);
        assert_eq!(closed.system, None);
    }

    #[test]
    fn usage_shown_while_the_work_is_taken_again_is_declared_once_it_is() {
        let mut shown = Shown {
            syncing: true,
            ..Shown::default()
        };
        assert_eq!(shown.show_usage(true), Next::Nothing);
        let Next::Ask(request) = shown.take(Event::Snapshot(Box::new(work_with(&[])))) else {
            panic!()
        };
        let Request::Watch(sight) = *request else {
            panic!()
        };
        assert!(sight.agents);
        assert!(sight.details && sight.system.is_some_and(|system| system.any()));
    }

    #[test]
    fn system_readings_keep_each_percentage_and_note_and_distinguish_missing_from_zero() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[]))));
        assert_eq!(system_resources(shown.work()), None);

        let change = DetailsChange::System {
            usage: SystemUsage {
                cpu: Some(0.0),
                gpu: None,
                memory: Some(50.5),
                storage: Some(95.01),
                cpu_note: "8 cores".into(),
                gpu_note: "GPU model".into(),
                memory_note: "8 / 16 GiB".into(),
                storage_note: "950 / 1000 GiB".into(),
                host_processes: None,
            },
        };
        assert_eq!(
            shown.take(Event::Patch(patch(6).change(change).build())),
            Next::Tell
        );
        let resources = system_resources(shown.work()).unwrap();
        assert_eq!(
            resources
                .iter()
                .map(|r| (r.label.as_str(), r.used, r.note.as_str()))
                .collect::<Vec<_>>(),
            [
                ("CPU", Some(0.0), "8 cores"),
                ("GPU", None, "GPU model"),
                ("Memory", Some(50.5), "8 / 16 GiB"),
                ("Storage", Some(95.01), "950 / 1000 GiB"),
            ]
        );
    }

    #[test]
    fn a_permission_request_told_while_a_session_waits_turns_its_prompt_and_clearing_it_returns_the_window()
     {
        use tsumugi_model::Wait;
        let request = |id| tsumugi_protocol::PermissionRequest {
            id,
            tool: "Bash".into(),
            target: "ls".into(),
            text: String::new(),
            offers_session: false,
            dangerous: false,
        };
        let work = snapshot()
            .seq(5)
            .listed(
                listed().sessions([session("a")
                    .session_id("c")
                    .state(State::Waiting(Wait::Permission))]),
            )
            .with(|w| {
                w.tree.waits.insert("a".into(), 3);
            })
            .build();
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work)));
        let prompt = |shown: &Shown| crate::sessions::sessions(shown.work())[0].prompt.clone();
        assert!(matches!(
            prompt(&shown),
            crate::sessions::Prompt::AtWindow { .. }
        ));

        let told = |request| DetailsChange::Permission {
            session: "a".into(),
            request,
        };
        shown.take(Event::Patch(
            patch(6).change(told(Some(request(8)))).build(),
        ));
        let crate::sessions::Prompt::Permission { wait: 3, request } = prompt(&shown) else {
            panic!("{:?}", prompt(&shown));
        };
        assert_eq!(request.request, 8);

        shown.take(Event::Patch(patch(7).change(told(None)).build()));
        assert!(matches!(
            prompt(&shown),
            crate::sessions::Prompt::AtWindow { .. }
        ));
    }

    #[test]
    fn a_transcript_append_brings_the_question_a_waiting_session_asks_to_the_phone() {
        use tsumugi_model::Wait;
        use tsumugi_model::conversation::{Message, Role, Tool};
        use tsumugi_protocol::TranscriptRead;

        let said = |text: &str| Message {
            role: Role::Assistant,
            text: text.into(),
            at_ms: None,
            thinking: false,
            incoming: None,
            turn_error: false,
            narration: false,
            tool: None,
        };
        let ask = Message {
            tool: Some(Tool {
                id: "q".into(),
                name: "AskUserQuestion".into(),
                summary: String::new(),
                input: r#"{"questions":[{"header":"Way","question":"Which way?","multiSelect":false,
                    "options":[{"label":"Fast","description":""},{"label":"Slow","description":""}]}]}"#
                    .into(),
                output: None,
                failed: false,
                lines: None,
            }),
            ..said("")
        };
        let mut work = snapshot()
            .seq(5)
            .listed(
                listed().sessions([session("a")
                    .session_id("c")
                    .state(State::Waiting(Wait::Input))]),
            )
            .with(|w| {
                w.tree.waits.insert("a".into(), 3);
            })
            .build();
        work.details.sessions.insert(
            "a".into(),
            tsumugi_protocol::SessionRead {
                transcript: Some(TranscriptRead {
                    id: "c".into(),
                    messages: vec![said("working")],
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work)));
        let prompt = |shown: &Shown| crate::sessions::sessions(shown.work())[0].prompt.clone();
        assert!(matches!(
            prompt(&shown),
            crate::sessions::Prompt::AtWindow { .. }
        ));

        assert!(shown.take_board().is_some());
        let append = DetailsChange::TranscriptAppend {
            session: "a".into(),
            id: "c".into(),
            keep: 1,
            messages: vec![ask],
            pictures: Vec::new(),
            queued: Vec::new(),
            queued_ids: Vec::new(),
        };
        shown.take(Event::Patch(patch(6).change(append).build()));
        assert!(shown.take_board().is_none());

        assert!(matches!(
            prompt(&shown),
            crate::sessions::Prompt::Question { wait: 3, .. }
        ));
    }

    #[test]
    fn the_open_session_is_told_again_when_its_subagents_or_its_standing_change() {
        use tsumugi_model::links::Links;
        use tsumugi_model::subagents::{Agent, Standing};
        let at = |state| listed().sessions([session("a").session_id("c").state(state)]);
        let mut shown = Shown {
            work: snapshot().seq(5).listed(at(State::Working)).build(),
            session: Some("a".into()),
            ..Shown::default()
        };
        assert!(sight(Some("a".into()), BTreeSet::new(), false).subagents);
        assert!(!sight(None, BTreeSet::new(), false).subagents);
        let links = |standing| DetailsChange::Links {
            session: "a".into(),
            links: Links {
                agents: vec![Agent {
                    call: "1".into(),
                    id: None,
                    description: "Look".into(),
                    title: None,
                    kind: None,
                    prompt: String::new(),
                    standing,
                    started_ms: None,
                    ended_ms: None,
                    steps: vec![],
                }],
                ..Links::default()
            },
        };
        let told = [
            (links(Standing::Running), true),
            (links(Standing::Running), false),
            (links(Standing::Done), true),
        ];
        for (seq, (change, expected)) in (6..).zip(told) {
            shown.take(patch(seq).change(change).into());
            assert_eq!(shown.take_detail().is_some(), expected);
        }
        shown.take(patch(9).listed(at(State::Idle)).into());
        assert!(shown.take_detail().is_some());
    }

    #[test]
    fn board_updates_follow_snapshots_resumes_and_board_inputs() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1)]))));
        assert!(shown.take_board().is_some());
        assert!(shown.take_board().is_none());
        let streaming = [
            DetailsChange::Conversation {
                session: "a".into(),
                conversation: tsumugi_protocol::ConversationRead {
                    id: "c".into(),
                    stats: Default::default(),
                    queued: vec![],
                    queued_ids: vec![],
                },
            },
            DetailsChange::Timeline {
                session: "a".into(),
                entries: vec![],
            },
        ];
        for (seq, change) in (6..).zip(streaming) {
            shown.take(patch(seq).change(change).into());
            assert!(shown.take_board().is_none());
        }
        let inputs = [
            Change::Tree(waits(&[("a", 2)])),
            Change::PullRequestInbox(vec![]),
            Change::Details(DetailsChange::TaskUsage {
                task: "task".into(),
                usage: None,
            }),
        ];
        for (seq, change) in (8..).zip(inputs) {
            shown.take(patch(seq).change(change).into());
            assert!(shown.take_board().is_some());
            assert!(shown.take_board().is_none());
        }
        shown.set_paused(true);
        shown.set_paused(false);
        assert!(shown.take_board().is_some());
    }

    #[test]
    fn a_patch_that_changes_nothing_of_what_is_read_only_tells_the_waits() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1)]))));

        let next = shown.take(Event::Patch(patch(6).change(waits(&[("a", 2)])).build()));

        assert!(matches!(next, Next::Tell), "{next:?}");
        assert_eq!(shown.work().seq, Seq(6));
        assert_eq!(shown.work().tree.waits["a"], 2);
    }

    #[test]
    fn a_patch_already_in_the_snapshot_is_passed_over() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1)]))));

        let next = shown.take(Event::Patch(patch(5).change(waits(&[])).build()));

        assert_eq!(next, Next::Nothing);
        assert_eq!(shown.work().tree.waits["a"], 1);
    }

    #[test]
    fn a_patch_missed_asks_for_the_whole_work_again() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1)]))));

        let next = shown.take(Event::Patch(patch(8).change(waits(&[])).build()));

        assert_eq!(next, Next::Ask(Box::new(Request::Snapshot)));
        assert_eq!(shown.work().seq, Seq(5));
    }

    #[test]
    fn selection_reads_its_timeline_and_transcript_and_drops_the_previous_selection() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[("wait", 1)]))));
        let Next::Ask(request) = shown.select(Some("opened".into())) else {
            panic!()
        };
        let Request::Watch(sight) = *request else {
            panic!()
        };
        assert_eq!(sight.session.as_deref(), Some("opened"));
        assert!(sight.details);
        assert_eq!(
            sight.suggestions, sight.conversations,
            "suggested prompts are asked for the sessions whose conversation is read"
        );
        assert_eq!(
            sight.conversations.into_iter().collect::<Vec<_>>(),
            ["opened", "wait"]
        );
        let Next::Ask(request) = shown.select(None) else {
            panic!()
        };
        let Request::Watch(sight) = *request else {
            panic!()
        };
        assert_eq!(sight.session, None);
        assert_eq!(
            sight.conversations.into_iter().collect::<Vec<_>>(),
            ["wait"]
        );
    }

    #[test]
    fn only_a_listed_selection_declares_its_agent_login_and_directory_for_commands() {
        let mut shown = Shown::default();
        let work = snapshot()
            .listed(
                listed().sessions([session("a")
                    .agent(Agent::Pi)
                    .profile("pi", Some("/login"))
                    .cwd("/work")]),
            )
            .build();
        let watched = |next| match next {
            Next::Ask(request) => match *request {
                Request::Watch(sight) => sight.commands,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };
        assert_eq!(watched(shown.take(Event::Snapshot(Box::new(work)))), None);
        assert_eq!(watched(shown.select(Some("absent".into()))), None);
        let commands = watched(shown.select(Some("a".into()))).unwrap();
        assert_eq!(commands.agent, Agent::Pi);
        assert_eq!(commands.home, Some("/login".into()));
        assert_eq!(commands.dir, PathBuf::from("/work"));
        assert_eq!(watched(shown.select(None)), None);
    }

    #[test]
    fn commands_refresh_the_detail_and_only_the_current_agent_login_and_directory_are_offered() {
        use tsumugi_model::Command;
        use tsumugi_protocol::{CommandsRead, PromptChange};

        let row = || session("a").profile("claude", Some("/login")).cwd("/work");
        let work = snapshot().seq(5).listed(listed().sessions([row()])).build();
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work)));
        shown.select(Some("a".into()));
        assert!(shown.take_detail().unwrap().unwrap().commands.is_empty());

        let catalogue = CommandsRead {
            agent: Agent::Claude,
            home: Some("/login".into()),
            dir: "/work".into(),
            commands: vec![Command {
                name: "review".into(),
                description: "Review the change".into(),
                argument_hint: "[file]".into(),
            }],
        };
        let event = |seq, read| patch(seq).change(PromptChange::Commands { read }).into();
        for (seq, other) in [
            CommandsRead {
                agent: Agent::Pi,
                ..catalogue.clone()
            },
            CommandsRead {
                home: None,
                ..catalogue.clone()
            },
            CommandsRead {
                dir: "/elsewhere".into(),
                ..catalogue.clone()
            },
        ]
        .into_iter()
        .enumerate()
        {
            shown.take(event(6 + seq as u64, other));
            assert!(
                sessions::detail(shown.work(), "a", false)
                    .unwrap()
                    .commands
                    .is_empty()
            );
        }

        shown.take(event(9, catalogue.clone()));
        let commands = shown.take_detail().unwrap().unwrap().commands;
        assert_eq!(commands[0].name, "review");
        assert_eq!(commands[0].description, "Review the change");
        assert_eq!(commands[0].argument_hint, "[file]");
        shown.take(event(
            10,
            CommandsRead {
                dir: "/other".into(),
                ..catalogue.clone()
            },
        ));
        assert!(shown.take_detail().unwrap().unwrap().commands.is_empty());
        shown.take(event(11, catalogue));
        assert!(!shown.take_detail().unwrap().unwrap().commands.is_empty());

        let moved = patch(12).listed(listed().sessions([row().cwd("/new-work")]));
        let Next::Ask(request) = shown.take(moved.into()) else {
            panic!()
        };
        let Request::Watch(sight) = *request else {
            panic!()
        };
        assert_eq!(sight.commands.unwrap().dir, PathBuf::from("/new-work"));
        assert!(shown.take_detail().unwrap().unwrap().commands.is_empty());
    }

    #[test]
    fn latest_context_refreshes_the_open_sheet_even_when_totals_do_not_change() {
        let work = snapshot()
            .seq(5)
            .listed(listed().sessions([session("a").session_id("now")]))
            .build();
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work)));
        shown.select(Some("a".into()));
        let report = |context_used| DetailsChange::Conversation {
            session: "a".into(),
            conversation: tsumugi_protocol::ConversationRead {
                id: "now".into(),
                stats: tsumugi_model::ConversationStats {
                    context_used,
                    ..Default::default()
                },
                queued: Vec::new(),
                queued_ids: Vec::new(),
            },
        };
        shown.take(patch(6).change(report(Some(98_500))).into());
        assert_eq!(
            shown
                .take_detail()
                .unwrap()
                .unwrap()
                .consumption
                .unwrap()
                .context
                .as_deref(),
            Some("98.5k tokens")
        );
        shown.take(patch(7).change(report(None)).into());
        assert!(shown.take_detail().unwrap().unwrap().consumption.is_none());
        let probe = DetailsChange::Context {
            session: "a".into(),
            context: tsumugi_protocol::ContextRead {
                conversation: "now".into(),
                context: (500, 2000),
            },
        };
        shown.take(patch(8).change(probe).into());
        assert_eq!(
            shown
                .take_detail()
                .unwrap()
                .unwrap()
                .consumption
                .unwrap()
                .context
                .as_deref(),
            Some("25% used · 500 / 2k tokens")
        );
    }

    #[test]
    fn a_rollup_of_the_shown_session_refreshes_its_detail_and_another_sessions_does_not() {
        use tsumugi_model::timeline::rollup::{Kind, Node, Rollup, Standing, Summary};

        let rolled = |session: &str, standing| DetailsChange::TimelineRollup {
            session: session.into(),
            rollup: Some(Rollup {
                summary: Summary::default(),
                nodes: vec![Node {
                    kind: Kind::Session,
                    id: "w".into(),
                    title: "worker".into(),
                    standing,
                    progress: None,
                    session: Some("w".into()),
                    record: None,
                    code: None,
                    started_ms: None,
                    ended_ms: None,
                    entries: Vec::new(),
                    children: Vec::new(),
                    cut: 0,
                }],
                cut: 0,
            }),
        };
        let work = snapshot()
            .seq(5)
            .listed(listed().sessions([session("a"), session("b")]))
            .build();
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work)));
        shown.select(Some("a".into()));
        assert!(shown.take_detail().unwrap().unwrap().rollup.is_none());

        shown.take(patch(6).change(rolled("b", Standing::Running)).into());
        assert!(shown.take_detail().is_none());

        shown.take(patch(7).change(rolled("a", Standing::Running)).into());
        let card = shown.take_detail().unwrap().unwrap().rollup.unwrap().cards[0].clone();
        assert_eq!(card.session.as_deref(), Some("w"));
        assert!(card.open);

        shown.take(
            patch(8)
                .change(DetailsChange::TimelineRollup {
                    session: "a".into(),
                    rollup: None,
                })
                .into(),
        );
        assert!(shown.take_detail().unwrap().unwrap().rollup.is_none());
    }

    #[test]
    fn history_matches_the_ask_and_directory_and_keeps_the_latest_two_hundred_exact_prompts() {
        use tsumugi_protocol::{CommandsSight, HistoryRead, PromptChange};

        let context = CommandsSight {
            agent: Agent::Pi,
            home: Some("/login".into()),
            dir: "/worktree/subdir".into(),
        };
        assert_eq!(
            history_request(3, &context),
            Request::History {
                asked: 3,
                agent: Agent::Pi,
                home: Some("/login".into()),
                project: context.dir.clone(),
            }
        );
        let mut sent: Vec<_> = (0..220).map(|n| n.to_string()).collect();
        sent.extend(["217", "run", "run\nagain ", "run", "run "].map(str::to_owned));
        let event = |asked, project: PathBuf| {
            patch(6)
                .change(PromptChange::History {
                    read: HistoryRead {
                        asked,
                        project,
                        sent: sent.clone(),
                    },
                })
                .into()
        };

        assert_eq!(
            history_reply(event(1, context.dir.clone()), 3, &context.dir),
            None
        );
        assert_eq!(
            history_reply(event(3, "/other".into()), 3, &context.dir),
            None
        );
        let prompts = history_reply(event(3, context.dir.clone()), 3, &context.dir).unwrap();
        assert_eq!(prompts.len(), 200);
        assert_eq!(
            &prompts[..7],
            ["run ", "run", "run\nagain ", "217", "219", "218", "216"]
        );
        assert_eq!(prompts.last().unwrap(), "23");
    }

    #[test]
    fn a_normal_message_uses_submit_prompt_without_a_wait() {
        let Request::Ask { ask, .. } = submit("a", Agent::Codex, None, "hi\nagain", Vec::new())
        else {
            panic!()
        };
        assert_eq!(
            *ask,
            Ask::SubmitPrompt {
                session: "a".into(),
                agent: Agent::Codex,
                text: "hi\nagain".into(),
                images: Vec::new(),
                wait: None,
            }
        );
    }

    #[test]
    fn a_reply_names_the_wait_it_answers_and_attaches_nothing() {
        let Request::Ask { ask, .. } = submit("a", Agent::Codex, Some(7), "go on", Vec::new())
        else {
            panic!()
        };
        assert_eq!(
            *ask,
            Ask::SubmitPrompt {
                session: "a".into(),
                agent: Agent::Codex,
                text: "go on".into(),
                images: Vec::new(),
                wait: Some(7),
            }
        );
    }

    fn reply(multiple: bool, options: u8, picked: &[u8], own: Option<&str>) -> QuestionReply {
        QuestionReply {
            multiple,
            options,
            picked: picked.to_vec(),
            own: own.map(Into::into),
        }
    }

    #[test]
    fn an_answer_names_the_wait_it_answers() {
        let replies = vec![reply(true, 3, &[1, 3], None), reply(false, 2, &[2], None)];
        let Request::Ask { ask, .. } =
            answer(QUESTIONS_ANSWER, "a", Agent::Claude, 7, replies.clone()).unwrap()
        else {
            panic!()
        };
        assert_eq!(
            *ask,
            Ask::AnswerQuestions {
                session: "a".into(),
                agent: Agent::Claude,
                wait: 7,
                replies,
            }
        );
    }

    #[test]
    fn an_answer_to_a_single_question_that_takes_one_option_still_reaches_a_work_machine_that_speaks_only_the_earlier_ask()
     {
        let ask = |replies| {
            let Request::Ask { ask, .. } =
                answer(QUESTION_ANSWER, "a", Agent::Claude, 7, replies).unwrap()
            else {
                panic!()
            };
            *ask
        };
        let one = |answer| Ask::AnswerQuestion {
            session: "a".into(),
            agent: Agent::Claude,
            wait: 7,
            answer,
        };
        assert_eq!(
            ask(vec![reply(false, 2, &[2], None)]),
            one(QuestionAnswer::Option { number: 2 })
        );
        assert_eq!(
            ask(vec![reply(false, 2, &[], Some("neither"))]),
            one(QuestionAnswer::Own {
                number: 3,
                text: "neither".into()
            })
        );
    }

    #[test]
    fn an_answer_the_older_work_machine_cannot_take_is_told_and_not_sent() {
        for replies in [
            vec![reply(true, 2, &[1], None)],
            vec![reply(false, 2, &[1], None), reply(false, 2, &[2], None)],
        ] {
            assert!(answer(QUESTION_ANSWER, "a", Agent::Claude, 7, replies.clone()).is_err());
            assert!(answer(PROFILE_USAGE, "a", Agent::Claude, 7, replies).is_err());
        }
        assert!(
            answer(
                PROFILE_USAGE,
                "a",
                Agent::Claude,
                7,
                vec![reply(false, 2, &[1], None)]
            )
            .is_ok()
        );
        assert!(
            answer(
                Version(20),
                "a",
                Agent::Claude,
                7,
                vec![reply(false, 2, &[1], None)]
            )
            .is_err()
        );
    }
    #[test]
    fn another_agents_answer_needs_a_work_machine_that_reads_questions() {
        let replies = vec![reply(false, 3, &[1], None)];
        for agent in [Agent::Codex, Agent::Pi] {
            assert!(
                answer(
                    tsumugi_protocol::PERMISSION_ANSWER,
                    "a",
                    agent,
                    7,
                    replies.clone()
                )
                .is_err()
            );
            assert!(
                answer(
                    tsumugi_protocol::QUESTION_DETAILS,
                    "a",
                    agent,
                    7,
                    replies.clone()
                )
                .is_ok()
            );
        }
    }

    #[test]
    fn a_permission_answer_names_the_session_wait_and_request_it_answers() {
        let Request::Ask { ask, .. } = permission_answer(
            PERMISSION_ANSWER,
            "a",
            Agent::Claude,
            7,
            3,
            PermissionAnswer::AllowSession,
        )
        .unwrap() else {
            panic!()
        };
        assert_eq!(
            *ask,
            Ask::AnswerPermission {
                session: "a".into(),
                agent: Agent::Claude,
                wait: 7,
                request: 3,
                answer: PermissionAnswer::AllowSession,
            }
        );
    }

    #[test]
    fn a_permission_answer_the_older_work_machine_cannot_take_is_told_and_not_sent() {
        for version in [Version(20), QUEUE_NOW, tsumugi_protocol::TIMELINE_ROLLUP] {
            assert!(
                permission_answer(version, "a", Agent::Claude, 7, 3, PermissionAnswer::Allow)
                    .is_err(),
                "{version:?}"
            );
        }
    }
}

#[cfg(test)]
mod catch_up_tests {
    #[test]
    fn catch_up_checks_the_actual_asks_welcome_and_exact_capability() {
        use tsumugi_protocol::{CATCH_UP, Hello, TASK_OVERLAPS, Version};

        let mut hello = Hello {
            speaks: vec![TASK_OVERLAPS],
            build: "test".into(),
            endpoint: None,
            terminal: None,
            mutation_epoch: None,
        };
        assert!(!super::catch_up::supported(&hello, TASK_OVERLAPS));
        hello.speaks.push(CATCH_UP);
        assert!(!super::catch_up::supported(&hello, Version(CATCH_UP.0 - 1)));
        assert!(super::catch_up::supported(&hello, TASK_OVERLAPS));
    }
}
