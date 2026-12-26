//! What the app's Kotlin calls, through the bindings uniffi generates: the
//! phone with its key and its machines, pairing, browsing work and sending prompts.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;
use tsumugi_model::Agent;
use tsumugi_model::github::PullKey;
use tsumugi_net::{AndroidUpdate, Fingerprint, Identity, Remote};
use tsumugi_protocol::{Answer, Ask, CommandsSight, HeldStart, PhoneLoginAsk, RemoteInfo};

use crate::bots::slack::{self, BotSlackView, SlackAction, SlackOutcome};
use crate::bots::{
    self, BotAction, BotAddress, BotChoices, BotConnectorState, BotEditOutcome, BotTidyState,
};
use crate::catch_up::{CatchUpAcknowledgment, CatchUpSnapshot};
use crate::connector_login::{self, ConnectorLoginOutcome, ConnectorLoginStart};
use crate::ended::{AiSummaryOutcome, EndedOutcome, ResumeOutcome};
use crate::held::{self, HeldStartEntry};
use crate::issues::{Board, IssueChange, NewIssue, PullRequest};
use crate::link::{self, DisplayPhase, LinkError};
use crate::machines::{self, Machine, Machines};
use crate::pairing::{self, Step};
use crate::project_secrets::{self, ProjectSecretDraft, ProjectSecretEntry};
use crate::pull_comments::{PullFeedback, PullFeedbackDelivery, PullFeedbackSelection};
use crate::readiness::ReadinessOutcome;
use crate::reply::{Outcome, Replies, ReplyKey};
use crate::reports::ReportOutcome;
use crate::review::{ReviewAction, ReviewPatch, ReviewSnapshot, ReviewTarget, range_of};
use crate::sessions::{
    self, BotProject, PendingQuestion, QuestionChoice, SessionDetail, SessionEntry,
};
use crate::settings::{
    MachineSettings, MachineSettingsOutcome, MachineSettingsSnapshot, diff_machine_settings,
};
use crate::usage::{self, AccountUsage, SessionAccount, SystemResource, UsageProfileEntry};
use crate::{AgentLoginAction, AgentLoginProfile, AgentLoginProgress};

/// The longest a lost connection waits before it is tried again.
const BACKOFF: Duration = Duration::from_secs(30);
const NOTIFICATION_BACKOFF: Duration = Duration::from_secs(300);
const DISCOVERY_WAIT: Duration = Duration::from_secs(3);
/// How often an app left open asks for a newer version of itself.
const UPDATE_INTERVAL: Duration = Duration::from_secs(600);
/// How soon it asks again when it is returned to.
const UPDATE_RETURN: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum PhoneError {
    #[error("{0}")]
    Failed(String),
}

fn failed(error: impl ToString) -> PhoneError {
    PhoneError::Failed(error.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachineEntry {
    /// The machine's key, in hex.
    pub key: String,
    pub name: String,
    pub address: String,
}

impl From<Machine> for MachineEntry {
    fn from(machine: Machine) -> Self {
        Self {
            key: machine.key.to_string(),
            name: machine.name,
            address: machine.address,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DiscoveredMachine {
    pub name: String,
    pub address: String,
}

fn advertised(found: &tsumugi_net::Found) -> Option<DiscoveredMachine> {
    Some(DiscoveredMachine {
        name: found.name.clone(),
        address: addresses(found).next()?.to_string(),
    })
}

fn addresses(found: &tsumugi_net::Found) -> impl Iterator<Item = std::net::SocketAddr> + '_ {
    found
        .addresses
        .iter()
        .copied()
        .filter(|address| !address.ip().is_loopback() && !address.ip().is_unspecified())
}

fn is_tailcat(address: &str) -> bool {
    address.starts_with("tc")
        && address.len() > 64
        && address
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

fn connection_failure(why: String, via_tailcat: bool) -> String {
    if via_tailcat {
        "Cannot reach the work machine through Tailcat".into()
    } else {
        why
    }
}

/// Say a failure through the Tailcat bridge as the failure to reach the work
/// machine it is, not as the bridge's own address.
fn mark_bridge(outcome: &mut Outcome, route: &SelectedRoute) {
    if route.bridge.is_some() {
        match outcome {
            Outcome::NotSent { why } | Outcome::Unknown { why } if why.contains("127.0.0.1:") => {
                *why = connection_failure(std::mem::take(why), true);
            }
            _ => {}
        }
    }
}

/// A private local bridge to a Tailcat address. Zero means invalid or unavailable.
#[uniffi::export(with_foreign)]
pub trait Tailcat: Send + Sync {
    fn start(&self, address: String) -> u16;
    fn stop(&self, port: u16);
}

#[derive(Clone)]
struct SelectedRoute {
    remote: Remote,
    identity: RemoteInfo,
    generation: String,
    bridge: Option<Arc<Route>>,
}

impl SelectedRoute {
    fn host_generation(&self) -> String {
        format!(
            "{}:{}",
            self.identity.work.generation, self.identity.terminal.generation
        )
    }
}

/// Route preference held by the display for one selection and default network.
#[derive(Default, uniffi::Object)]
pub struct DisplayRoute {
    tailcat: Mutex<Option<Fingerprint>>,
}

#[uniffi::export]
impl DisplayRoute {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RouteAttempt {
    Saved,
    Discovery,
    Tailcat,
}

fn route_attempts(prefer_tailcat: bool) -> [RouteAttempt; 3] {
    use RouteAttempt::{Discovery, Saved, Tailcat};
    if prefer_tailcat {
        [Tailcat, Saved, Discovery]
    } else {
        [Saved, Discovery, Tailcat]
    }
}

struct UpdateRoute {
    remote: Remote,
    bridge: Option<Arc<Route>>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct UpdateOffer {
    pub version_code: u32,
    pub size: u64,
    pub sha256: Vec<u8>,
}

impl From<AndroidUpdate> for UpdateOffer {
    fn from(offer: AndroidUpdate) -> Self {
        Self {
            version_code: offer.version_code,
            size: offer.size,
            sha256: offer.sha256.to_vec(),
        }
    }
}

struct LiveWork {
    review_supported: bool,
    route: Arc<SelectedRoute>,
    sessions: Vec<SessionEntry>,
    projects: Vec<BotProject>,
    held_starts: Vec<HeldStartEntry>,
    bot_edit_supported: bool,
    connector_login_supported: bool,
    slack_supported: bool,
    secrets_supported: bool,
    cross_project_read_supported: bool,
    bot_mcp_supported: bool,
    event_triggers_supported: bool,
    effort_supported: bool,
    console_supported: bool,
    config: tsumugi_protocol::ConfigWork,
    profile_models: Vec<tsumugi_model::ProfileModels>,
    board: Board,
    machine_ports: Vec<sessions::MachinePort>,
    history: Option<(String, CommandsSight)>,
}

struct NotificationWork {
    route: Arc<SelectedRoute>,
    sessions: Vec<SessionEntry>,
}

fn choice_route(
    route: &Arc<SelectedRoute>,
    sessions: &[SessionEntry],
    choice: &OutgoingChoice,
) -> Option<(Arc<SelectedRoute>, Vec<PendingQuestion>)> {
    if route.generation != choice.generation {
        return None;
    }
    let questions = sessions
        .iter()
        .find_map(|entry| entry.asking(&choice.session, &choice.agent, choice.wait))?;
    Some((route.clone(), questions.to_vec()))
}

impl NotificationWork {
    fn route_for_choice(
        &self,
        choice: &OutgoingChoice,
    ) -> Option<(Arc<SelectedRoute>, Vec<PendingQuestion>)> {
        choice_route(&self.route, &self.sessions, choice)
    }
}

/// The route `choice` of a held start is answered by, with its questions,
/// while they are the ones chosen from.
fn held_route(
    route: &Arc<SelectedRoute>,
    held_starts: &[HeldStartEntry],
    choice: &OutgoingChoice,
) -> Option<(Arc<SelectedRoute>, Vec<PendingQuestion>)> {
    if route.generation != choice.generation {
        return None;
    }
    let held = held_starts
        .iter()
        .find(|held| held.id == choice.session && held.wait == choice.wait)?;
    Some((route.clone(), held.questions.clone()))
}

#[derive(Default)]
struct WatchState {
    ports: Option<(String, Vec<sessions::PreviewPort>)>,
    preview: Option<Preview>,
    live: Option<LiveWork>,
    notifications: Option<NotificationWork>,
    stopped: bool,
    phase: DisplayPhase,
    history_revision: u64,
    config_revision: u64,
}

impl WatchState {
    fn can_publish(&self, revision: u64) -> bool {
        !self.stopped && self.phase.foreground && self.phase.revision == revision
    }
}

struct Route {
    bridge: Arc<dyn Tailcat>,
    port: u16,
}
impl Route {
    fn new(bridge: Arc<dyn Tailcat>, address: &str) -> Option<Arc<Self>> {
        let port = bridge.start(address.to_string());
        (port != 0).then(|| Arc::new(Self { bridge, port }))
    }
    fn address(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }
}
impl Drop for Route {
    fn drop(&mut self) {
        self.bridge.stop(self.port);
    }
}

/// Android Wi-Fi can filter multicast packets until an app requests them.
#[uniffi::export(with_foreign)]
pub trait Multicast: Send + Sync {
    fn listening(&self, enabled: bool);
}

struct Receiving<'a>(&'a dyn Multicast);

impl<'a> Receiving<'a> {
    fn start(multicast: &'a dyn Multicast) -> Self {
        multicast.listening(true);
        Self(multicast)
    }
}

impl Drop for Receiving<'_> {
    fn drop(&mut self) {
        self.0.listening(false);
    }
}

/// How the connection to a machine stands.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Standing {
    Connecting,
    /// The work told is the machine's as it is now.
    Live,
    /// Lost, and tried again shortly.
    Lost {
        why: String,
    },
    /// The machine refused the phone, or they share no version: connecting
    /// again does not help until something changes.
    Refused {
        why: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PairStep {
    NotAccepting,
    Shown { code: String },
    Mismatched,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PromptImage {
    pub mime: String,
    pub bytes: Vec<u8>,
}

#[uniffi::export]
pub fn max_prompt_image_bytes() -> u32 {
    link::MAX_PROMPT_IMAGE_BYTES
}

/// A file of any kind attached to a message or an issue, as the phone read
/// it. Its bytes are uploaded to the work machine, which names the path.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PromptFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// The most bytes of a file the work machine takes in one upload.
#[uniffi::export]
pub fn max_prompt_file_bytes() -> u32 {
    link::MAX_PROMPT_FILE_BYTES
}

#[derive(Debug, uniffi::Record)]
pub struct OutgoingPrompt {
    pub generation: String,
    pub session: String,
    pub agent: String,
    pub wait: Option<u64>,
    pub text: String,
    pub images: Vec<PromptImage>,
    /// Uploaded when the message is sent; their paths end the message.
    pub files: Vec<PromptFile>,
}

#[derive(Debug, uniffi::Record)]
pub struct OutgoingChoice {
    pub generation: String,
    pub session: String,
    pub agent: String,
    pub wait: u64,
    /// What was chosen for each question of the call, in the order asked.
    pub choices: Vec<QuestionChoice>,
}

#[derive(Debug, uniffi::Record)]
pub struct OutgoingPermission {
    pub generation: String,
    pub session: String,
    pub agent: String,
    pub wait: u64,
    /// The request the host numbered, which the answer is for.
    pub request: u64,
    pub choice: sessions::PermissionChoice,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReplyOutcome {
    Sent,
    NotSent {
        why: String,
    },
    Refused {
        why: String,
    },
    Unknown {
        why: String,
    },
    /// Not sent, since a reply to the same wait went already or may have.
    Held {
        why: String,
    },
}

impl From<Outcome> for ReplyOutcome {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Sent => ReplyOutcome::Sent,
            Outcome::NotSent { why } => ReplyOutcome::NotSent { why },
            Outcome::Refused { why } => ReplyOutcome::Refused { why },
            Outcome::Unknown { why } => ReplyOutcome::Unknown { why },
        }
    }
}

/// What came of saving an issue.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum IssueOutcome {
    /// Saved, and shown in the work once the work host tells of it.
    Saved,
    /// Never written to the work machine. Saving it again is safe.
    NotSaved { why: String },
    /// The work machine refused it.
    Refused { why: String },
    /// Written, and what came of it was lost. Saving it again with the same
    /// id is safe: it is saved once.
    Unknown { why: String },
}

impl From<Outcome> for IssueOutcome {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Sent => IssueOutcome::Saved,
            Outcome::NotSent { why } => IssueOutcome::NotSaved { why },
            Outcome::Refused { why } => IssueOutcome::Refused { why },
            Outcome::Unknown { why } => IssueOutcome::Unknown { why },
        }
    }
}

#[derive(uniffi::Record)]
pub struct WorkView {
    pub revision: u64,
    pub generation: String,
    pub work_generation: String,
    pub sessions: Vec<SessionEntry>,
    pub projects: Vec<BotProject>,
    pub detail: Option<SessionDetail>,
    pub system_resources: Option<Vec<SystemResource>>,
    pub config_revision: u64,
    /// The issues and tasks grouped under what they belong to, and how the
    /// machine stands. Omitted when unchanged and on notification watches.
    pub board: Option<Board>,
    pub machine_ports: Vec<sessions::MachinePort>,
    /// The limits the work host last told of each login.
    pub usage: Vec<AccountUsage>,
    /// The starts the usage guard keeps waiting, the oldest first; none in
    /// what a notification watch tells, whose sessions hold those that ask.
    pub held_starts: Vec<HeldStartEntry>,
    /// The account the open session runs in; none with no session open, or
    /// when its agent has no usage limits.
    pub session_account: Option<SessionAccount>,
    pub review_supported: bool,
    /// Whether the work machine takes the asks that pause a session and read
    /// its console. The Pause button and the console view are shown only
    /// while it does.
    pub console_supported: bool,
}

/// Told on a thread of the core's: what a call carries is read there, off
/// the app's main thread.
#[uniffi::export(with_foreign)]
pub trait WorkListener: Send + Sync {
    fn standing(&self, revision: u64, standing: Standing);
    fn update_available(&self, revision: u64, offer: Option<UpdateOffer>);
    fn new_pull_feedback(&self, pulls: Vec<PullRequest>);
    fn work(&self, view: WorkView);
}

#[uniffi::export(with_foreign)]
pub trait PairListener: Send + Sync {
    fn step(&self, step: PairStep);
    fn paired(&self, machine: MachineEntry);
    fn failed(&self, why: String);
}

mod console;
mod pages;
mod review_resume;
mod voice_input;
mod widget;

/// This phone: its key, the machines it paired with, and the work it
/// runs.
#[derive(uniffi::Object)]
pub struct Phone {
    identity: Identity,
    machines: Arc<Mutex<Machines>>,
    runtime: tokio::runtime::Runtime,
    replies: Mutex<Replies>,
    tailcat: Arc<dyn Tailcat>,
}

/// A task the phone runs, ended when stopped or let go.
#[derive(uniffi::Object)]
pub struct Task {
    task: tokio::task::AbortHandle,
}

#[uniffi::export]
impl Task {
    pub fn stop(&self) {
        self.task.abort();
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// One watch, bound to a paired machine for its lifetime.
#[derive(uniffi::Object)]
pub struct WorkWatch {
    key: Fingerprint,
    task: tokio::task::AbortHandle,
    display: watch::Sender<DisplayPhase>,
    selection: watch::Sender<Option<String>>,
    usage_shown: watch::Sender<bool>,
    machine_ports_shown: watch::Sender<bool>,
    session_usage_shown: watch::Sender<bool>,
    task_usage_shown: watch::Sender<Option<String>>,
    earlier_shown: watch::Sender<Option<(String, usize)>>,
    issue_pulls_shown: watch::Sender<BTreeSet<String>>,
    update_routes: watch::Receiver<Option<Arc<UpdateRoute>>>,
    state: Arc<Mutex<WatchState>>,
    /// What the Skills and MCP servers pages hold between asks.
    management: Mutex<crate::manage::Management>,
}

#[uniffi::export]
impl WorkWatch {
    /// Close the action gate before releasing sight. Only live display streams
    /// can be kept while away.
    pub fn pause(&self, revision: u64) -> bool {
        self.set_display(revision, false)
    }

    pub fn resume(&self, revision: u64) {
        self.set_display(revision, true);
    }

    pub fn supports_project_secrets(&self, generation: String, project: String) -> bool {
        self.secret_route(&generation, &project).is_some()
    }

    pub fn live_generation(&self) -> Option<String> {
        Some(
            self.state
                .lock()
                .unwrap()
                .live
                .as_ref()?
                .route
                .generation
                .clone(),
        )
    }

    pub fn select(&self, session: Option<String>) {
        let mut state = self.state.lock().unwrap();
        if self.selection.send_if_modified(|selected| {
            if *selected == session {
                return false;
            }
            *selected = session;
            true
        }) {
            state.preview = None;
            state.ports = None;
            state.history_revision += 1;
        }
    }

    pub fn show_machine_ports(&self, shown: bool) {
        self.machine_ports_shown.send_replace(shown);
        if !shown && self.selection.borrow().is_none() {
            self.stop_preview();
        }
    }

    /// Say whether the Overview shows agent and system usage.
    pub fn show_usage(&self, shown: bool) {
        self.usage_shown.send_replace(shown);
    }

    /// Say whether the open session's details sheet shows the usage of the
    /// account the session runs in.
    pub fn show_session_usage(&self, shown: bool) {
        self.session_usage_shown.send_replace(shown);
    }

    /// Say which task's details show its recorded consumption.
    pub fn show_task_usage(&self, task: Option<String>) {
        self.task_usage_shown.send_replace(task);
    }

    /// Read the conversation of `session` from further back: its last
    /// `messages`, as [`Conversation::earlier`] tells how many to ask for.
    pub fn show_earlier(&self, session: String, messages: u32) {
        self.earlier_shown
            .send_replace(Some((session, messages as usize)));
    }

    /// Say which issue rows show their linked pull requests.
    pub fn show_issue_pulls(&self, issues: Vec<String>) {
        self.issue_pulls_shown
            .send_replace(issues.into_iter().collect());
    }

    pub fn stop(&self) {
        let mut state = self.state.lock().unwrap();
        state.stopped = true;
        state.live = None;
        state.preview = None;
        state.ports = None;
        state.notifications = None;
        state.phase.foreground = false;
        self.display.send_replace(state.phase);
        self.task.abort();
    }
}

impl Drop for WorkWatch {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Phone {
    fn login_step(
        &self,
        watch: &WorkWatch,
        generation: &str,
        target: &BotAddress,
        ask: Ask,
    ) -> Result<Answer, String> {
        let route = watch.route_for_connector_login(generation, target)?;
        self.runtime.block_on(link::connector_login::run(
            &route.remote,
            &route.identity,
            ask,
            || {
                watch
                    .route_for_bot(generation, &target.project, &target.bot)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ))
    }

    fn secret_entries(
        &self,
        watch: &WorkWatch,
        generation: &str,
        project: &str,
        ask: Ask,
    ) -> Result<Vec<ProjectSecretEntry>, PhoneError> {
        let current = || watch.secret_route(generation, project);
        let changed = || failed("The project or connection changed");
        let route = current().ok_or_else(changed)?;
        let same = || current().is_some_and(|live| Arc::ptr_eq(&live, &route));
        let answer = self
            .runtime
            .block_on(link::direct_ask(&route.remote, &route.identity, ask, same))
            .map_err(failed)?;
        if !same() {
            return Err(changed());
        }
        match answer {
            Answer::ProjectSecrets { entries } => {
                Ok(entries.into_iter().map(project_secrets::view).collect())
            }
            Answer::Failed { text } => Err(failed(text)),
            _ => Err(failed(
                "The work machine did not return the project's entries",
            )),
        }
    }

    fn read_bot(
        &self,
        watch: &WorkWatch,
        generation: &str,
        target: &BotAddress,
        ask: Ask,
    ) -> Result<Answer, PhoneError> {
        let current = || watch.route_for_bot(generation, &target.project, &target.bot);
        let route =
            current().ok_or_else(|| failed("The bot or connection changed before reading"))?;
        self.runtime
            .block_on(link::direct_ask(
                &route.remote,
                &route.identity,
                ask,
                || current().is_some_and(|live| Arc::ptr_eq(&live, &route)),
            ))
            .map_err(failed)
    }
}

impl WorkWatch {
    fn set_display(&self, revision: u64, foreground: bool) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.stopped || revision <= state.phase.revision {
            return false;
        }
        let healthy = state.live.take().is_some();
        state.history_revision += 1;
        let phase = DisplayPhase {
            revision,
            foreground,
        };
        state.phase = phase;
        self.display.send_replace(phase);
        healthy
    }

    fn pull_feedback_route(&self, generation: &str) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && live.board.pull_feedback.is_some())
            .then(|| live.route.clone())
    }

    fn review_route(&self, generation: &str, session: &str) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.review_supported
            && live.route.generation == generation
            && self.selection.borrow().as_deref() == Some(session)
            && live.sessions.iter().any(|entry| entry.session == session))
        .then(|| live.route.clone())
    }

    fn history_route(
        &self,
        generation: &str,
        session: &str,
    ) -> Option<(Arc<SelectedRoute>, u64, CommandsSight)> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        let (shown, context) = live.history.as_ref()?;
        (live.route.generation == generation
            && shown == session
            && self.selection.borrow().as_deref() == Some(session))
        .then(|| (live.route.clone(), state.history_revision, context.clone()))
    }

    fn live_route(&self, generation: &str) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation).then(|| live.route.clone())
    }

    /// The route of the connection `generation`, of a full watch or of one
    /// of the session states.
    fn any_route(&self, generation: &str) -> Option<Arc<SelectedRoute>> {
        self.live_route(generation).or_else(|| {
            let state = self.state.lock().unwrap();
            let notifications = state.notifications.as_ref()?;
            (notifications.route.generation == generation).then(|| notifications.route.clone())
        })
    }

    fn is_route(&self, generation: &str, route: &Arc<SelectedRoute>) -> bool {
        self.any_route(generation)
            .is_some_and(|live| Arc::ptr_eq(&live, route))
    }

    fn route_for_issue(&self, generation: &str, issue: &NewIssue) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && live.board.takes(&issue.target))
            .then(|| live.route.clone())
    }

    fn route_for_edit(&self, generation: &str, id: &str) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && live.board.open_issue(id).is_some())
            .then(|| live.route.clone())
    }

    fn route_for_hide(&self, generation: &str, id: &str) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && live.board.takeable_off(id).is_some())
            .then(|| live.route.clone())
    }

    fn route_for_order(&self, generation: &str, id: &str) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && live.board.orderable(id).is_some())
            .then(|| live.route.clone())
    }

    fn route_for_move(
        &self,
        generation: &str,
        id: &str,
        to: crate::issues::IssueMove,
    ) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && live.board.movable(id, to).is_some())
            .then(|| live.route.clone())
    }

    fn secret_route(&self, generation: &str, project: &str) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation
            && live.secrets_supported
            && live
                .board
                .overview
                .projects
                .iter()
                .chain(&live.board.overview.archived_projects)
                .any(|p| p.id == project))
        .then(|| live.route.clone())
    }

    fn supports_slack(&self, generation: &str) -> bool {
        self.state
            .lock()
            .unwrap()
            .live
            .as_ref()
            .is_some_and(|live| live.route.generation == generation && live.slack_supported)
    }

    fn route_for_bot(
        &self,
        generation: &str,
        project: &str,
        bot: &str,
    ) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && sessions::has_bot(&live.projects, project, bot))
            .then(|| live.route.clone())
    }

    fn supports_bot_mcp(&self, generation: &str) -> bool {
        let state = self.state.lock().unwrap();
        state
            .live
            .as_ref()
            .is_some_and(|live| live.route.generation == generation && live.bot_mcp_supported)
    }

    /// The route a sign-in to a connector of the bot goes by: the bot and the
    /// connection as shown, and a work host that takes the asks.
    fn route_for_connector_login(
        &self,
        generation: &str,
        target: &BotAddress,
    ) -> Result<Arc<SelectedRoute>, String> {
        let supported = {
            let state = self.state.lock().unwrap();
            state
                .live
                .as_ref()
                .is_some_and(|live| live.connector_login_supported)
        };
        let route = self
            .route_for_bot(generation, &target.project, &target.bot)
            .ok_or(connector_login::CHANGED)?;
        if !supported {
            return Err(connector_login::TOO_OLD.into());
        }
        Ok(route)
    }

    /// The route the question `session` waits on is answered by, with the
    /// questions the session asks.
    fn route_for_choice(
        &self,
        choice: &OutgoingChoice,
        notification: bool,
    ) -> Option<(Arc<SelectedRoute>, Vec<PendingQuestion>)> {
        let state = self.state.lock().unwrap();
        if notification {
            return state.notifications.as_ref()?.route_for_choice(choice);
        }
        // A held start is answered where it is listed, with no session open.
        if HeldStart::is_id(&choice.session) {
            let live = state.live.as_ref()?;
            return held_route(&live.route, &live.held_starts, choice);
        }
        if self.selection.borrow().as_deref() != Some(&choice.session) {
            return None;
        }
        let live = state.live.as_ref()?;
        choice_route(&live.route, &live.sessions, choice)
    }

    /// The route the permission request `request` of `session` is answered
    /// by, while the session still shows it for `wait`.
    fn route_for_permission(
        &self,
        generation: &str,
        session: &str,
        agent: &str,
        wait: u64,
        request: u64,
    ) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        if self.selection.borrow().as_deref() != Some(session) {
            return None;
        }
        let live = state.live.as_ref()?;
        if live.route.generation != generation {
            return None;
        }
        live.sessions
            .iter()
            .find_map(|entry| entry.permitting(session, agent, wait))
            .filter(|shown| shown.request == request)
            .map(|_| live.route.clone())
    }

    fn route_for(
        &self,
        generation: &str,
        session: &str,
        agent: &str,
        wait: Option<u64>,
    ) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        if self.selection.borrow().as_deref() != Some(session) {
            return None;
        }
        let live = state.live.as_ref()?;
        (live.route.generation == generation
            && live
                .sessions
                .iter()
                .any(|entry| entry.accepts(session, agent, wait)))
        .then(|| live.route.clone())
    }
}

fn key(text: &str) -> Result<Fingerprint, PhoneError> {
    text.parse().map_err(failed)
}

#[uniffi::export]
impl Phone {
    /// The phone whose key and machines are kept in `dir`, the app's own
    /// files.
    #[uniffi::constructor]
    pub fn new(dir: String, tailcat: Arc<dyn Tailcat>) -> Result<Arc<Self>, PhoneError> {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).map_err(failed)?;
        let identity = Identity::load_or_create(dir.join("client.key")).map_err(failed)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(failed)?;
        Ok(Arc::new(Self {
            identity,
            machines: Arc::new(Mutex::new(Machines::new(&dir))),
            runtime,
            replies: Mutex::default(),
            tailcat,
        }))
    }

    /// This phone's key, as the work machine lists it.
    pub fn key(&self) -> String {
        self.identity.fingerprint().to_string()
    }

    pub fn machines(&self) -> Result<Vec<MachineEntry>, PhoneError> {
        Ok(self
            .machines
            .lock()
            .unwrap()
            .list()
            .map_err(failed)?
            .into_iter()
            .map(MachineEntry::from)
            .collect())
    }

    /// The machines announcing a gateway on the local network. Called off
    /// the main thread while the app has local network access.
    pub fn discover(
        &self,
        multicast: Arc<dyn Multicast>,
    ) -> Result<Vec<DiscoveredMachine>, PhoneError> {
        let _receiving = Receiving::start(multicast.as_ref());
        let found = self
            .runtime
            .block_on(tsumugi_net::browse(DISCOVERY_WAIT))
            .map_err(failed)?;
        Ok(found.iter().filter_map(advertised).collect())
    }

    /// Pair under `name` with the machine at `address`, telling `listener`
    /// how far it has come; the machine is kept once it paired.
    pub fn pair(
        &self,
        address: String,
        name: String,
        machine_name: Option<String>,
        listener: Arc<dyn PairListener>,
    ) -> Result<Arc<Task>, PhoneError> {
        let typed = address.trim();
        let tailcat_address = is_tailcat(typed).then(|| typed.to_string());
        let route = if let Some(secret) = &tailcat_address {
            Some(
                Route::new(self.tailcat.clone(), secret)
                    .ok_or_else(|| failed("invalid Tailcat address"))?,
            )
        } else {
            None
        };
        let address = match &route {
            Some(route) => route.address(),
            None => machines::address(typed).map_err(failed)?,
        };
        let identity = self.identity.clone();
        let kept = self.machines.clone();
        let task = self.runtime.spawn(async move {
            let _route = route;
            let step = |step: Step| {
                listener.step(match step {
                    Step::NotAccepting => PairStep::NotAccepting,
                    Step::Shown { code } => PairStep::Shown { code },
                    Step::Mismatched => PairStep::Mismatched,
                })
            };
            match pairing::pair(&identity, &address, &name, step).await {
                Ok(server) => {
                    let machine = Machine {
                        key: server,
                        name: machine_name
                            .filter(|name| !name.trim().is_empty())
                            .unwrap_or_else(|| {
                                if tailcat_address.is_some() {
                                    "Work machine".to_string()
                                } else {
                                    host(&address).to_string()
                                }
                            }),
                        address: if tailcat_address.is_some() {
                            String::new()
                        } else {
                            address
                        },
                        tailcat: tailcat_address,
                    };
                    let result = kept.lock().unwrap().keep(machine.clone());
                    match result {
                        Ok(()) => listener.paired(machine.into()),
                        Err(error) => listener.failed(error.to_string()),
                    }
                }
                Err(why) => listener.failed(connection_failure(why, _route.is_some())),
            }
        });
        Ok(Arc::new(Task {
            task: task.abort_handle(),
        }))
    }

    /// Reach the machine of `key` at `address` from now on, without pairing
    /// again.
    pub fn readdress(&self, key: String, address: String) -> Result<MachineEntry, PhoneError> {
        let key = self::key(&key)?;
        Ok(self
            .machines
            .lock()
            .unwrap()
            .readdress(&key, &address)
            .map_err(failed)?
            .into())
    }

    /// Add or replace the private Tailcat route without pairing again.
    pub fn set_tailcat(&self, key: String, address: String) -> Result<(), PhoneError> {
        let key = self::key(&key)?;
        if !address.trim().is_empty() {
            let route = Route::new(self.tailcat.clone(), address.trim())
                .ok_or_else(|| failed("invalid Tailcat address"))?;
            drop(route);
        }
        self.machines
            .lock()
            .unwrap()
            .set_tailcat(&key, &address)
            .map_err(failed)?;
        Ok(())
    }

    pub fn rename(&self, key: String, name: String) -> Result<MachineEntry, PhoneError> {
        let key = self::key(&key)?;
        Ok(self
            .machines
            .lock()
            .unwrap()
            .rename(&key, &name)
            .map_err(failed)?
            .into())
    }

    /// Keep the machine of `key` no more; it knows this phone until it
    /// revokes it.
    pub fn forget(&self, key: String) -> Result<(), PhoneError> {
        let key = self::key(&key)?;
        self.machines.lock().unwrap().forget(&key).map_err(failed)
    }

    /// Watch a paired machine and the selected session, reconnecting while lost.
    pub fn watch(
        &self,
        key: String,
        session: Option<String>,
        installed_version: u64,
        hint: Arc<DisplayRoute>,
        multicast: Arc<dyn Multicast>,
        listener: Arc<dyn WorkListener>,
    ) -> Result<Arc<WorkWatch>, PhoneError> {
        self.watch_machine(
            key,
            session,
            Some((installed_version, hint)),
            multicast,
            listener,
        )
    }

    /// Watch session states without requesting conversations, usage or updates.
    pub fn watch_sessions(
        &self,
        key: String,
        multicast: Arc<dyn Multicast>,
        listener: Arc<dyn WorkListener>,
    ) -> Result<Arc<WorkWatch>, PhoneError> {
        self.watch_machine(key, None, None, multicast, listener)
    }
}

impl Phone {
    fn watch_machine(
        &self,
        key: String,
        session: Option<String>,
        display_options: Option<(u64, Arc<DisplayRoute>)>,
        multicast: Arc<dyn Multicast>,
        listener: Arc<dyn WorkListener>,
    ) -> Result<Arc<WorkWatch>, PhoneError> {
        let notifications_only = display_options.is_none();
        let installed_version = display_options.as_ref().map(|(version, _)| *version);
        let hint = display_options.map(|(_, hint)| hint);
        let max_backoff = if notifications_only {
            NOTIFICATION_BACKOFF
        } else {
            BACKOFF
        };
        let key = self::key(&key)?;
        self.machines.lock().unwrap().get(&key).map_err(failed)?;
        let tailcat = self.tailcat.clone();
        let identity = self.identity.clone();
        let kept = self.machines.clone();
        let (display, mut phase) = watch::channel(DisplayPhase::default());
        let update_phase = phase.clone();
        let (selection, selected) = watch::channel(session);
        let (usage_shown, usage_wanted) = watch::channel(false);
        let (machine_ports_shown, machine_ports_wanted) = watch::channel(false);
        let (session_usage_shown, session_usage_wanted) = watch::channel(false);
        let (task_usage_shown, task_usage_wanted) = watch::channel(None);
        let (earlier_shown, earlier_wanted) = watch::channel(None);
        let (issue_pulls_shown, issue_pulls_wanted) = watch::channel(BTreeSet::new());
        let state = Arc::new(Mutex::new(WatchState::default()));
        let current = state.clone();
        let (candidate, update_routes) = watch::channel::<Option<Arc<UpdateRoute>>>(None);
        let routes = update_routes.clone();
        let update_listener = listener.clone();
        let work = async move {
            let mut backoff = Duration::from_secs(1);
            'reconnect: loop {
                let Ok(revision) = phase.wait_for(|p| p.foreground).await.map(|p| p.revision)
                else {
                    return;
                };
                let machine = kept.lock().unwrap().get(&key);
                let machine = match machine {
                    Ok(machine) => machine,
                    Err(error) => {
                        listener.standing(
                            revision,
                            Standing::Refused {
                                why: error.to_string(),
                            },
                        );
                        return;
                    }
                };
                listener.standing(revision, Standing::Connecting);
                let prefer_tailcat = hint
                    .as_ref()
                    .is_some_and(|hint| *hint.tailcat.lock().unwrap() == Some(key));
                let mut failure = None;
                let mut work_unavailable_route = None;
                for attempt in route_attempts(prefer_tailcat) {
                    let Some(route) = while_foreground(
                        &mut phase,
                        revision,
                        candidate_route(
                            attempt,
                            &machine,
                            &identity,
                            &kept,
                            multicast.as_ref(),
                            &tailcat,
                        ),
                    )
                    .await
                    else {
                        continue 'reconnect;
                    };
                    let (remote, bridge) = match route {
                        Ok(Some(route)) => route,
                        Ok(None) => continue,
                        Err(error) if !error.passing() => {
                            failure = Some((error, false));
                            break;
                        }
                        Err(error) => {
                            if failure.is_none() {
                                failure = Some((error, false));
                            }
                            continue;
                        }
                    };
                    let via_tailcat = bridge.is_some();
                    let update_route = Arc::new(UpdateRoute {
                        remote: remote.clone(),
                        bridge: bridge.clone(),
                    });
                    if !notifications_only {
                        candidate.send_replace(Some(update_route.clone()));
                    }
                    let Some(info) =
                        while_foreground(&mut phase, revision, link::info(&remote)).await
                    else {
                        continue 'reconnect;
                    };
                    let mut live = false;
                    let mut verified = false;
                    let mut published_route = None;
                    let mut published_revision = revision;
                    let error = match info {
                        Ok(info) => {
                            let target = Arc::new(SelectedRoute {
                                remote: remote.clone(),
                                generation: format!(
                                    "{}:{}",
                                    info.work.generation, info.terminal.generation
                                ),
                                identity: info,
                                bridge,
                            });
                            link::watch_with_mode(
                                &remote,
                                &target.identity,
                                link::Views {
                                    selection: selected.clone(),
                                    usage: usage_wanted.clone(),
                                    machine_ports: (!notifications_only)
                                        .then(|| machine_ports_wanted.clone()),
                                    session_usage: session_usage_wanted.clone(),
                                    task_usage: (!notifications_only)
                                        .then(|| task_usage_wanted.clone()),
                                    earlier: (!notifications_only).then(|| earlier_wanted.clone()),
                                    issue_pulls: (!notifications_only)
                                        .then(|| issue_pulls_wanted.clone()),
                                    display: (!notifications_only).then(|| phase.clone()),
                                },
                                notifications_only,
                                |shown, revision| {
                                    if revision != published_revision {
                                        live = false;
                                        published_route = None;
                                        published_revision = revision;
                                    }
                                    let Some(shown) = shown else {
                                        let mut state = current.lock().unwrap();
                                        if !state.can_publish(revision) {
                                            return;
                                        }
                                        state.live = None;
                                        state.preview = None;
                                        state.ports = None;
                                        state.notifications = None;
                                        drop(state);
                                        live = false;
                                        published_route = None;
                                        listener.standing(revision, Standing::Connecting);
                                        return;
                                    };
                                    if notifications_only {
                                        let feedback = std::mem::take(&mut shown.new_pull_feedback);
                                        let sessions = shown.notification_sessions();
                                        {
                                            let mut state = current.lock().unwrap();
                                            if state.stopped {
                                                return;
                                            }
                                            state.notifications =
                                                sessions.as_ref().map(|sessions| {
                                                    NotificationWork {
                                                        route: target.clone(),
                                                        sessions:
                                                            sessions
                                                                .iter()
                                                                .filter(|entry| {
                                                                    matches!(
                                                                entry.prompt,
                                                                sessions::Prompt::Question { .. }
                                                            )
                                                                })
                                                                .cloned()
                                                                .collect(),
                                                    }
                                                });
                                        }
                                        if let Some(sessions) = sessions {
                                            listener.work(WorkView {
                                                revision,
                                                generation: target.generation.clone(),
                                                work_generation: target
                                                    .identity
                                                    .work
                                                    .generation
                                                    .clone(),
                                                sessions,
                                                projects: Vec::new(),
                                                detail: None,
                                                system_resources: None,
                                                config_revision: 0,
                                                board: None,
                                                machine_ports: Vec::new(),
                                                usage: Vec::new(),
                                                held_starts: Vec::new(),
                                                session_account: None,
                                                review_supported: false,
                                                console_supported: false,
                                            });
                                            live = true;
                                        }
                                        if !feedback.is_empty() {
                                            listener.new_pull_feedback(feedback);
                                        }
                                        return;
                                    }
                                    let view_route = published_route.get_or_insert_with(|| {
                                        Arc::new(SelectedRoute {
                                            generation: format!(
                                                "{}:{}",
                                                target.generation,
                                                uuid::Uuid::new_v4()
                                            ),
                                            ..(*target).clone()
                                        })
                                    });
                                    let sessions = shown.entries();
                                    let projects = sessions::bot_projects(shown.work());
                                    let held_starts = held::entries(shown.work());
                                    let mut board = shown.take_board();
                                    let history = shown.selected_session().map(|session| {
                                        (session.id.clone(), sessions::command_sight(session))
                                    });
                                    let machine_ports = if shown.machine_ports {
                                        sessions::machine_ports(shown.work())
                                    } else {
                                        vec![]
                                    };
                                    let config_revision = {
                                        let mut state = current.lock().unwrap();
                                        if !state.can_publish(revision) {
                                            return;
                                        }
                                        if state
                                            .live
                                            .as_ref()
                                            .and_then(|live| live.history.as_ref())
                                            != history.as_ref()
                                        {
                                            state.history_revision += 1;
                                        }
                                        if state.live.as_ref().is_none_or(|live| {
                                            live.config.settings != shown.work().config.settings
                                                || live.profile_models
                                                    != shown.work().profile_models
                                        }) {
                                            state.config_revision += 1;
                                        }
                                        let config_revision = state.config_revision;
                                        if let Some(hint) = &hint {
                                            *hint.tailcat.lock().unwrap() =
                                                via_tailcat.then_some(key);
                                        }
                                        state.ports = selected.borrow().as_ref().map(|id| {
                                            (id.clone(), sessions::preview_ports(shown.work(), id))
                                        });
                                        if let Some(p) = state.preview.as_ref()
                                            && ((!state.offers(&p.session, p.forward.remote())
                                                && !machine_offers(
                                                    &machine_ports,
                                                    &p.session,
                                                    p.forward.remote(),
                                                ))
                                                || p.route.generation != view_route.generation)
                                        {
                                            state.preview = None;
                                        }
                                        let previous = state.live.take().filter(|work| {
                                            work.route.generation == view_route.generation
                                        });
                                        let live_board = match previous {
                                            Some(work) if board.is_none() => work.board,
                                            _ => board.get_or_insert_with(|| shown.board()).clone(),
                                        };
                                        state.live = Some(LiveWork {
                                            review_supported: shown.review_supported,
                                            route: view_route.clone(),
                                            sessions: sessions.clone(),
                                            projects: projects.clone(),
                                            held_starts: held_starts.clone(),
                                            bot_edit_supported: shown.bot_edit_supported,
                                            slack_supported: shown.slack_supported,
                                            secrets_supported: shown.secrets_supported,
                                            connector_login_supported: shown
                                                .connector_login_supported,
                                            cross_project_read_supported: shown
                                                .cross_project_read_supported,
                                            bot_mcp_supported: shown.bot_mcp_supported,
                                            event_triggers_supported: shown
                                                .event_triggers_supported,
                                            effort_supported: shown.effort_supported,
                                            console_supported: shown.console_supported,
                                            config: shown.work().config.clone(),
                                            profile_models: shown.work().profile_models.clone(),
                                            board: live_board,
                                            machine_ports: machine_ports.clone(),
                                            history,
                                        });
                                        config_revision
                                    };
                                    verified = true;
                                    listener.work(WorkView {
                                        revision,
                                        generation: view_route.generation.clone(),
                                        work_generation: target.identity.work.generation.clone(),
                                        sessions,
                                        projects,
                                        detail: shown.take_detail().flatten(),
                                        system_resources: usage::system_resources(shown.work()),
                                        config_revision,
                                        board,
                                        machine_ports,
                                        usage: usage::accounts(shown.work()),
                                        held_starts,
                                        session_account: shown
                                            .session_account()
                                            .map(SessionAccount::from),
                                        review_supported: shown.review_supported,
                                        console_supported: shown.console_supported,
                                    });
                                    if !live {
                                        live = true;
                                        listener.standing(revision, Standing::Live);
                                    }
                                },
                            )
                            .await
                        }
                        Err(error) => error,
                    };
                    {
                        let mut state = current.lock().unwrap();
                        state.live = None;
                        state.preview = None;
                        state.ports = None;
                        state.notifications = None;
                    }
                    let next_phase = *phase.borrow();
                    if !next_phase.foreground || next_phase.revision != revision {
                        candidate.send_replace(None);
                        continue 'reconnect;
                    }
                    if matches!(error, LinkError::WorkUnavailable) {
                        work_unavailable_route.get_or_insert(update_route);
                    }
                    if verified || live {
                        listener.standing(revision, Standing::Connecting);
                        backoff = Duration::from_secs(1);
                        failure = Some((error, via_tailcat));
                        break;
                    }
                    let terminal = !error.passing() && error != LinkError::OtherMachine;
                    if terminal
                        || failure
                            .as_ref()
                            .is_none_or(|(error, _): &(LinkError, bool)| error.passing())
                    {
                        failure = Some((error, via_tailcat));
                    }
                    if terminal {
                        break;
                    }
                }
                let (error, via_tailcat) = failure.unwrap_or_else(|| {
                    (
                        LinkError::Lost("No route to the paired machine".into()),
                        false,
                    )
                });
                if let Some(update_route) = work_unavailable_route {
                    candidate.send_replace(Some(update_route));
                }
                if !error.passing() {
                    listener.standing(
                        revision,
                        Standing::Refused {
                            why: error.to_string(),
                        },
                    );
                    // An incompatible host may still serve an app update through its gateway.
                    std::future::pending::<()>().await;
                    return;
                }
                let why = if matches!(error, LinkError::Lost(_)) {
                    connection_failure(error.to_string(), via_tailcat)
                } else {
                    error.to_string()
                };
                listener.standing(revision, Standing::Lost { why });
                if while_foreground(&mut phase, revision, tokio::time::sleep(backoff))
                    .await
                    .is_some()
                {
                    backoff = (backoff * 2).min(max_backoff);
                } else {
                    backoff = Duration::from_secs(1);
                }
            }
        };
        let task = self.runtime.spawn(async move {
            if let Some(version) = installed_version {
                tokio::join!(
                    work,
                    watch_updates(
                        routes,
                        update_phase,
                        version,
                        |revision, offer| update_listener
                            .update_available(revision, offer.map(Into::into)),
                        async |remote| remote.android_update().await.ok().flatten(),
                    )
                );
            } else {
                work.await;
            }
        });
        Ok(Arc::new(WorkWatch {
            key,
            task: task.abort_handle(),
            display,
            selection,
            usage_shown,
            machine_ports_shown,
            session_usage_shown,
            task_usage_shown,
            earlier_shown,
            issue_pulls_shown,
            update_routes,
            state,
            management: Mutex::default(),
        }))
    }
}

#[uniffi::export]
impl Phone {
    pub fn read_machine_settings(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
    ) -> Result<Option<MachineSettingsSnapshot>, PhoneError> {
        let route = watch
            .live_route(&generation)
            .ok_or_else(|| failed("The work machine is disconnected"))?;
        let result = self
            .runtime
            .block_on(link::settings::read(&route.remote, &route.identity))
            .map_err(failed)?;
        if !watch
            .live_route(&generation)
            .is_some_and(|live| Arc::ptr_eq(&live, &route))
        {
            return Err(failed(
                "The connection changed while reading work machine settings",
            ));
        }
        Ok(result)
    }

    pub fn save_machine_settings(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        expected_revision: String,
        was: MachineSettings,
        next: MachineSettings,
    ) -> MachineSettingsOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return MachineSettingsOutcome::Failed {
                why: "The work machine is disconnected".into(),
            };
        };
        let effort_supported = watch
            .state
            .lock()
            .unwrap()
            .live
            .as_ref()
            .is_some_and(|live| live.route.generation == generation && live.effort_supported);
        let patch = match diff_machine_settings(&was, &next, effort_supported) {
            Ok(patch) => patch,
            Err(why) => return MachineSettingsOutcome::Failed { why },
        };
        let current = || {
            watch
                .live_route(&generation)
                .is_some_and(|live| Arc::ptr_eq(&live, &route))
        };
        self.runtime.block_on(link::settings::patch(
            &route.remote,
            &route.identity,
            expected_revision,
            patch,
            current,
        ))
    }

    /// The merge readiness of a session's working directory or of a project
    /// task's folder, as the work host judges it. A work machine that does not
    /// speak the ask answers `Unsupported`.
    pub fn read_readiness(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        path: String,
    ) -> ReadinessOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return ReadinessOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        let outcome =
            self.runtime
                .block_on(link::readiness::read(&route.remote, &route.identity, &path));
        if !watch
            .live_route(&generation)
            .is_some_and(|live| Arc::ptr_eq(&live, &route))
        {
            return ReadinessOutcome::Failed {
                why: "The connection changed while reading merge readiness".into(),
            };
        }
        outcome
    }

    /// The words of the report `id`, in Markdown.
    pub fn read_report(&self, watch: Arc<WorkWatch>, generation: String, id: u64) -> ReportOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return ReportOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        let outcome =
            self.runtime
                .block_on(link::reports::read(&route.remote, &route.identity, id));
        if !watch
            .live_route(&generation)
            .is_some_and(|live| Arc::ptr_eq(&live, &route))
        {
            return ReportOutcome::Failed {
                why: "The connection changed while reading the report".into(),
            };
        }
        outcome
    }

    /// The summary of the ended session that keeps `code`.
    pub fn read_ended_session(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        code: String,
    ) -> EndedOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return EndedOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        let outcome =
            self.runtime
                .block_on(link::ended::read(&route.remote, &route.identity, &code));
        if !watch
            .live_route(&generation)
            .is_some_and(|live| Arc::ptr_eq(&live, &route))
        {
            return EndedOutcome::Failed {
                why: "The connection changed while reading the session".into(),
            };
        }
        outcome
    }

    /// A few lines a model on the work machine writes of the ended session
    /// that keeps `code`.
    pub fn summarize_ended_session(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        code: String,
    ) -> AiSummaryOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return AiSummaryOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        let outcome = self.runtime.block_on(link::ended::summarize(
            &route.remote,
            &route.identity,
            &code,
        ));
        if !watch
            .live_route(&generation)
            .is_some_and(|live| Arc::ptr_eq(&live, &route))
        {
            return AiSummaryOutcome::Failed {
                why: "The connection changed while the summary was written".into(),
            };
        }
        outcome
    }

    /// Go on with the conversation of the ended session that keeps `code`.
    pub fn resume_ended_session(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        code: String,
    ) -> ResumeOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return ResumeOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        let current = || {
            watch
                .live_route(&generation)
                .is_some_and(|live| Arc::ptr_eq(&live, &route))
        };
        self.runtime.block_on(link::ended::resume(
            &route.remote,
            &route.identity,
            &code,
            current,
        ))
    }

    /// Approve the lesson candidate `id` as `edit` says, or dismiss it
    /// without one, through the view the user acted on. Called off the main
    /// thread.
    pub fn settle_lesson(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: u64,
        edit: Option<crate::lessons::LessonEdit>,
    ) -> crate::lessons::LessonOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return crate::lessons::LessonOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        self.runtime.block_on(link::lessons::settle(
            &route.remote,
            &route.identity,
            crate::lessons::settle_ask(id, edit),
            || {
                watch
                    .live_route(&generation)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ))
    }

    pub fn read_catch_up(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
    ) -> Result<Option<CatchUpSnapshot>, PhoneError> {
        let route = watch
            .live_route(&generation)
            .ok_or_else(|| failed("The work machine is disconnected"))?;
        let result = self
            .runtime
            .block_on(link::catch_up::read(&route.remote, &route.identity))
            .map_err(failed)?;
        if !watch
            .live_route(&generation)
            .is_some_and(|live| Arc::ptr_eq(&live, &route))
        {
            return Err(failed("The connection changed during the Catch Up read"));
        }
        Ok(result.map(CatchUpSnapshot::from))
    }

    pub fn acknowledge_catch_up(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        through: u64,
    ) -> Result<Option<CatchUpAcknowledgment>, PhoneError> {
        let route = watch
            .live_route(&generation)
            .ok_or_else(|| failed("The work machine is disconnected"))?;
        let current = || {
            watch
                .live_route(&generation)
                .is_some_and(|live| Arc::ptr_eq(&live, &route))
        };
        let result = self
            .runtime
            .block_on(link::catch_up::acknowledge(
                &route.remote,
                &route.identity,
                through,
                current,
            ))
            .map_err(failed)?;
        if !current() {
            return Err(failed(
                "The connection changed before acknowledgment was confirmed",
            ));
        }
        Ok(result.map(|ack| CatchUpAcknowledgment {
            checkpoint: ack.checkpoint,
            through: ack.through,
        }))
    }

    pub fn read_pull_feedback(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        repository: String,
        number: u64,
    ) -> Result<PullFeedback, PhoneError> {
        let route = watch
            .pull_feedback_route(&generation)
            .ok_or_else(|| failed("Review comments are unavailable on this connection"))?;
        let pull = PullKey { repository, number };
        self.runtime
            .block_on(link::read_pull_feedback(
                &route.remote,
                &route.identity,
                pull,
            ))
            .map_err(|why| {
                failed(connection_failure(
                    why.clone(),
                    route.bridge.is_some() && why.contains("127.0.0.1:"),
                ))
            })
    }

    pub fn send_pull_feedback(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        repository: String,
        number: u64,
        entries: Vec<PullFeedbackSelection>,
    ) -> PullFeedbackDelivery {
        let Some(route) = watch.pull_feedback_route(&generation) else {
            return PullFeedbackDelivery::Failed {
                why: "Review comments are unavailable on this connection".into(),
            };
        };
        let pull = PullKey { repository, number };
        let mut delivery = self.runtime.block_on(link::send_pull_feedback(
            &route.remote,
            &route.identity,
            pull,
            entries,
            || {
                watch
                    .pull_feedback_route(&generation)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        if route.bridge.is_some() {
            match &mut delivery {
                PullFeedbackDelivery::Failed { why }
                | PullFeedbackDelivery::Unconfirmed { why }
                    if why.contains("127.0.0.1:") =>
                {
                    *why = connection_failure(std::mem::take(why), true);
                }
                _ => {}
            }
        }
        delivery
    }

    /// The changed file count, or none when the session is outside Git.
    pub fn review_count(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
    ) -> Result<Option<u32>, PhoneError> {
        let route = watch
            .review_route(&generation, &session)
            .ok_or_else(|| failed("The selected session's review is unavailable"))?;
        self.runtime
            .block_on(link::review::count(
                &route.remote,
                &route.identity,
                &session,
            ))
            .map_err(failed)
    }

    /// The review of the worktree's whole change, or of its uncommitted
    /// changes alone. The latter is for a review whose snapshot said
    /// `range_choosable`, and fails for a work machine that reads no other.
    #[uniffi::method(default(uncommitted_only = false))]
    pub fn review_overview(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        uncommitted_only: bool,
    ) -> Result<ReviewSnapshot, PhoneError> {
        let route = watch
            .review_route(&generation, &session)
            .ok_or_else(|| failed("The selected session's review is unavailable"))?;
        let snapshot = self
            .runtime
            .block_on(link::review::overview(
                &route.remote,
                &route.identity,
                &session,
                range_of(uncommitted_only),
            ))
            .map_err(failed)?;
        // The navigations of the review are made in the guide this shows.
        watch.manage(&generation, |m| {
            m.review.show_guide(&session, snapshot.guide.as_ref());
        });
        Ok(snapshot)
    }

    pub fn review_patch(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        target: ReviewTarget,
        path: String,
    ) -> Result<ReviewPatch, PhoneError> {
        let route = watch
            .review_route(&generation, &session)
            .ok_or_else(|| failed("The selected session's review is unavailable"))?;
        self.runtime
            .block_on(link::review::patch(
                &route.remote,
                &route.identity,
                &session,
                target.clone().into(),
                target.range(),
                path,
            ))
            .map_err(failed)
    }

    pub fn change_review(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        target: ReviewTarget,
        action: ReviewAction,
    ) -> ReplyOutcome {
        let Some(route) = watch.review_route(&generation, &session) else {
            return ReplyOutcome::NotSent {
                why: "The selected session's review is unavailable".into(),
            };
        };
        self.runtime
            .block_on(link::review::mutate(
                &route.remote,
                &route.identity,
                session.clone(),
                target.clone().into(),
                target.range(),
                action,
                || {
                    watch
                        .review_route(&generation, &session)
                        .is_some_and(|live| Arc::ptr_eq(&live, &route))
                },
            ))
            .into()
    }

    /// Messages the current session's agent kept in its working directory.
    /// Called off the main thread when opening the history picker.
    pub fn prompt_history(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
    ) -> Result<Vec<String>, PhoneError> {
        let (route, revision, context) = watch
            .history_route(&generation, &session)
            .ok_or_else(|| failed("The session or connection changed before reading history"))?;
        let mut phase = watch.display.subscribe();
        let display_revision = phase.borrow().revision;
        self.runtime
            .block_on(async {
                while_foreground(
                    &mut phase,
                    display_revision,
                    link::prompt_history(&route.remote, &route.identity, &context, || {
                        watch.history_route(&generation, &session).is_some_and(
                            |(live, current, _)| current == revision && Arc::ptr_eq(&live, &route),
                        )
                    }),
                )
                .await
                .unwrap_or_else(|| {
                    Err(LinkError::Lost(
                        "The display stopped reading history".into(),
                    ))
                })
            })
            .map_err(|error| {
                let why = error.to_string();
                let via_bridge = route.bridge.is_some() && why.contains("127.0.0.1:");
                failed(connection_failure(why, via_bridge))
            })
    }

    /// Download the offered APK to the app's private cache. The caller
    /// still verifies the package's signer before offering installation.
    pub fn download_update(
        &self,
        watch: Arc<WorkWatch>,
        revision: u64,
        offer: UpdateOffer,
        output: String,
    ) -> Result<(), PhoneError> {
        let mut phase = watch.display.subscribe();
        let mut routes = watch.update_routes.clone();
        let route = routes
            .borrow_and_update()
            .clone()
            .ok_or_else(|| failed("No connection to the paired gateway"))?;
        let offer = AndroidUpdate {
            version_code: offer.version_code,
            size: offer.size,
            sha256: offer
                .sha256
                .try_into()
                .map_err(|_| failed("Invalid APK hash"))?,
        };
        let output = PathBuf::from(output);
        self.runtime.block_on(async {
            tokio::select! {
                biased;
                _ = phase.wait_for(|p| !p.foreground || p.revision != revision) => Err(failed("The update download was interrupted")),
                _ = routes.wait_for(|_| false) => Err(failed("The update download was interrupted")),
                result = route.remote.download_android_update(offer, &output) => result.map_err(|error| {
                    if route.bridge.is_some() && error.to_string().contains("127.0.0.1:") {
                        failed("Cannot reach the work machine through Tailcat")
                    } else {
                        failed(error)
                    }
                }),
            }
        })
    }

    /// Profiles the selected work host can sign in from a phone. Older hosts
    /// continue to serve work and return no sign-in feature.
    pub fn agent_login_profiles(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
    ) -> Result<Option<Vec<AgentLoginProfile>>, PhoneError> {
        match self.login_ask(&watch, &generation, PhoneLoginAsk::Profiles)? {
            Some(Answer::PhoneLoginProfiles { profiles }) => {
                Ok(Some(profiles.into_iter().map(Into::into).collect()))
            }
            None => Ok(None),
            _ => Err(failed("The work machine could not list agent sign-ins")),
        }
    }

    /// The profiles whose agent has usage limits, as the selected work host
    /// lists them; none from a host too old to.
    pub fn usage_profiles(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
    ) -> Result<Option<Vec<UsageProfileEntry>>, PhoneError> {
        let route = watch
            .live_route(&generation)
            .ok_or_else(|| failed("The connection changed before listing the profiles"))?;
        self.runtime
            .block_on(link::usage_profiles(&route.remote, &route.identity, || {
                watch
                    .live_route(&generation)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            }))
            .map(|profiles| profiles.map(|p| p.into_iter().map(Into::into).collect()))
            .map_err(|why| {
                let via_bridge = route.bridge.is_some() && why.contains("127.0.0.1:");
                failed(connection_failure(why, via_bridge))
            })
    }

    /// An image on the selected work machine, whole or as the small copy a
    /// list draws; none when it cannot be read there. Called off the main
    /// thread.
    pub fn picture(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        path: String,
        whole: bool,
    ) -> Result<Option<Vec<u8>>, PhoneError> {
        let route = watch
            .live_route(&generation)
            .ok_or_else(|| failed("The connection changed before the picture was read"))?;
        self.runtime
            .block_on(link::picture(
                &route.remote,
                &route.identity,
                path.into(),
                whole,
                || {
                    watch
                        .live_route(&generation)
                        .is_some_and(|live| Arc::ptr_eq(&live, &route))
                },
            ))
            .map_err(|why| {
                let via_bridge = route.bridge.is_some() && why.contains("127.0.0.1:");
                failed(connection_failure(why, via_bridge))
            })
    }

    pub fn agent_login(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        attempt: String,
        action: AgentLoginAction,
    ) -> Result<AgentLoginProgress, PhoneError> {
        let request = action.request(attempt).map_err(failed)?;
        match self.login_ask(&watch, &generation, request)? {
            Some(Answer::PhoneLogin(progress)) => Ok(progress.into()),
            Some(Answer::Failed { text }) => Ok(AgentLoginProgress::Refused { why: text }),
            _ => Err(failed(
                "The work machine could not confirm the sign-in status",
            )),
        }
    }

    /// Open the addressed bot via the view the user acted on.
    pub fn open_bot(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        project: String,
        bot: String,
    ) -> Result<String, PhoneError> {
        let Some(route) = watch.route_for_bot(&generation, &project, &bot) else {
            return Err(failed("The bot or connection changed before opening"));
        };
        let session = self.runtime.block_on(link::open_bot(
            &route.remote,
            &route.identity,
            project.clone(),
            bot.clone(),
            || {
                watch
                    .route_for_bot(&generation, &project, &bot)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        session.map_err(|why| {
            let via_bridge = route.bridge.is_some() && why.contains("127.0.0.1:");
            failed(connection_failure(why, via_bridge))
        })
    }

    /// The choices from the foreground watch, without settings files crossing UniFFI.
    pub fn bot_choices(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
    ) -> Result<BotChoices, PhoneError> {
        let state = watch.state.lock().unwrap();
        let live = state
            .live
            .as_ref()
            .filter(|live| live.route.generation == generation)
            .ok_or_else(|| failed("The connection changed before reading bot settings"))?;
        Ok(BotChoices::of(
            &live.config,
            &live.profile_models,
            live.bot_edit_supported,
            live.connector_login_supported,
            live.effort_supported,
            live.cross_project_read_supported,
            live.event_triggers_supported,
        ))
    }

    pub fn list_project_secrets(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        project: String,
    ) -> Result<Vec<ProjectSecretEntry>, PhoneError> {
        self.secret_entries(
            &watch,
            &generation,
            &project,
            project_secrets::list(project.clone()),
        )
    }

    pub fn save_project_secret(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        project: String,
        form: ProjectSecretDraft,
        value: String,
    ) -> Result<Vec<ProjectSecretEntry>, PhoneError> {
        let draft = form.draft(value);
        if !draft.is_ready() {
            return Err(failed("Complete the form before saving"));
        }
        let ask = draft.save(&project).map_err(failed)?;
        self.secret_entries(&watch, &generation, &project, ask)
    }

    pub fn delete_project_secret(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        project: String,
        name: String,
    ) -> Result<Vec<ProjectSecretEntry>, PhoneError> {
        self.secret_entries(
            &watch,
            &generation,
            &project,
            project_secrets::delete(project.clone(), name),
        )
    }

    pub fn bot_slack(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
    ) -> Result<Option<BotSlackView>, PhoneError> {
        if !watch.supports_slack(&generation) {
            return Ok(None);
        }
        let ask = Ask::ReadBotSlack {
            project: target.project.clone(),
            bot: target.bot.clone(),
        };
        match self.read_bot(&watch, &generation, &target, ask)? {
            Answer::BotSlack { state } => Ok(Some(slack::view(state))),
            other => Err(failed(bots::read_failed(other))),
        }
    }

    pub fn change_bot_slack(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        action: SlackAction,
        app_token: String,
        bot_token: String,
    ) -> SlackOutcome {
        let answer = if watch.supports_slack(&generation) {
            let ask = Ask::ChangeBotSlack {
                project: target.project.clone(),
                bot: target.bot.clone(),
                change: action.change(&app_token, &bot_token),
            };
            // Like connector login, this must bypass the mutation journal.
            self.read_bot(&watch, &generation, &target, ask)
                .map_err(|e| e.to_string())
        } else {
            Err("The connection changed".into())
        };
        slack::outcome(&action, answer)
    }

    pub fn bot_connectors(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
    ) -> Result<Vec<BotConnectorState>, PhoneError> {
        let ask = Ask::ReadBotConnectors {
            project: target.project.clone(),
            bot: target.bot.clone(),
        };
        bots::connectors(self.read_bot(&watch, &generation, &target, ask)?).map_err(failed)
    }

    /// The servers for selected bots, offered to the bot; none where the work
    /// host does not keep which bot has which.
    pub fn bot_mcp_servers(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
    ) -> Result<Option<Vec<bots::BotMcpServer>>, PhoneError> {
        if !watch.supports_bot_mcp(&generation) {
            return Ok(None);
        }
        let answer = self.read_bot(&watch, &generation, &target, Ask::ReadMcpServers)?;
        let state = watch.state.lock().unwrap();
        let live = state
            .live
            .as_ref()
            .filter(|live| live.route.generation == generation)
            .ok_or_else(|| failed("The connection changed before reading bot settings"))?;
        let profile = live
            .projects
            .iter()
            .find(|row| row.id == target.project)
            .and_then(|row| row.bots.iter().find(|bot| bot.id == target.bot))
            .and_then(|bot| bot.fields.profile.as_deref());
        bots::mcp_servers(answer, &live.config, profile)
            .map(Some)
            .map_err(failed)
    }

    pub fn bot_tidy(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
    ) -> Result<BotTidyState, PhoneError> {
        let ask = Ask::ReadBotTidy {
            id: target.bot.clone(),
        };
        bots::tidy(self.read_bot(&watch, &generation, &target, ask)?).map_err(failed)
    }

    pub fn bot_has_home_chat(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
    ) -> Result<bool, PhoneError> {
        let ask = Ask::ReadBotChat {
            id: target.bot.clone(),
        };
        bots::chat(self.read_bot(&watch, &generation, &target, ask)?).map_err(failed)
    }

    pub fn change_project(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        change: crate::projects::ProjectChange,
    ) -> crate::projects::ProjectOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return crate::projects::ProjectOutcome::Failed {
                why: "The connection changed before saving".into(),
            };
        };
        self.runtime.block_on(link::change_project(
            &route.remote,
            &route.identity,
            change,
            || {
                watch
                    .live_route(&generation)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ))
    }

    pub fn change_bot(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        action: BotAction,
    ) -> BotEditOutcome {
        let Some(route) = watch.route_for_bot(&generation, &target.project, &target.bot) else {
            return BotEditOutcome::Failed {
                why: "The bot or connection changed before saving".into(),
            };
        };
        let ask = match action.ask(&target) {
            Ok(ask) => ask,
            Err(why) => return BotEditOutcome::Failed { why },
        };
        self.runtime.block_on(link::change_bot(
            &route.remote,
            &route.identity,
            ask,
            || {
                watch
                    .route_for_bot(&generation, &target.project, &target.bot)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ))
    }

    /// Keep the OAuth client typed for a connector of the bot. The secret goes
    /// into the ask and nowhere else. Called off the main thread.
    pub fn set_bot_connector_client(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        connector: String,
        client_id: String,
        client_secret: String,
    ) -> ConnectorLoginOutcome {
        let (client_id, client_secret) =
            match connector_login::client_to_send(&client_id, &client_secret) {
                Ok(client) => client,
                Err(why) => return ConnectorLoginOutcome::Failed { why: why.into() },
            };
        let ask = Ask::SetBotConnectorClient {
            project: target.project.clone(),
            bot: target.bot.clone(),
            connector,
            client_id,
            client_secret,
        };
        connector_login::outcome(self.login_step(&watch, &generation, &target, ask))
    }

    /// Begin the login of a connector with the client kept. Called off the
    /// main thread.
    pub fn start_bot_connector_login(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        connector: String,
    ) -> Result<ConnectorLoginStart, PhoneError> {
        let ask = Ask::StartBotConnectorLogin {
            project: target.project.clone(),
            bot: target.bot.clone(),
            connector,
        };
        connector_login::started(self.login_step(&watch, &generation, &target, ask)).map_err(failed)
    }

    /// Finish the login begun with the address the browser was redirected to.
    /// Called off the main thread.
    pub fn finish_bot_connector_login(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        connector: String,
        redirected: String,
    ) -> ConnectorLoginOutcome {
        let ask = Ask::FinishBotConnectorLogin {
            project: target.project.clone(),
            bot: target.bot.clone(),
            connector,
            redirected,
        };
        connector_login::outcome(self.login_step(&watch, &generation, &target, ask))
    }

    /// Forget the tokens of a connector of the bot, keeping its client.
    /// Called off the main thread.
    pub fn sign_out_bot_connector(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        connector: String,
    ) -> ConnectorLoginOutcome {
        let ask = Ask::SignOutBotConnector {
            project: target.project.clone(),
            bot: target.bot.clone(),
            connector,
        };
        connector_login::outcome(self.login_step(&watch, &generation, &target, ask))
    }

    /// Answer the question the selected session waits on, once, via the view
    /// the user acted on. Called off the main thread.
    pub fn send_choice(&self, watch: Arc<WorkWatch>, choice: OutgoingChoice) -> ReplyOutcome {
        self.send_choice_on(&watch, &choice, false)
    }

    /// Keep typed values separate from the choice used to locate the wait.
    pub fn answer_secrets(
        &self,
        watch: Arc<WorkWatch>,
        choice: OutgoingChoice,
        typed: Vec<String>,
    ) -> ReplyOutcome {
        let current = || watch.route_for_choice(&choice, false);
        let changed = || ReplyOutcome::NotSent {
            why: "The question or connection changed".into(),
        };
        let Some((route, questions)) = current() else {
            return changed();
        };
        let [question] = questions.as_slice() else {
            return changed();
        };
        if question.secrets.is_empty() {
            return changed();
        }
        let ask = match tsumugi_core::project_secrets::answer(
            &choice.session,
            choice.wait,
            &question.secrets,
            &typed,
        ) {
            Ok(ask) => ask,
            Err(why) => return ReplyOutcome::NotSent { why },
        };
        drop(typed);
        let same =
            || current().is_some_and(|(live, now)| Arc::ptr_eq(&live, &route) && now == questions);
        match self
            .runtime
            .block_on(link::direct_ask(&route.remote, &route.identity, ask, same))
        {
            Ok(Answer::Done) => ReplyOutcome::Sent,
            Ok(Answer::Failed { text }) => ReplyOutcome::Refused { why: text },
            Err(why) => ReplyOutcome::Unknown { why },
            _ => ReplyOutcome::Unknown {
                why: "The work machine did not confirm the answer".into(),
            },
        }
    }

    /// Answer the question the machine's background watch still shows.
    /// Called off the main thread.
    pub fn send_notification_choice(
        &self,
        watch: Arc<WorkWatch>,
        machine: String,
        choice: OutgoingChoice,
    ) -> ReplyOutcome {
        if key(&machine).ok() != Some(watch.key) {
            return ReplyOutcome::NotSent {
                why: "the watch is for a different machine".into(),
            };
        }
        self.send_choice_on(&watch, &choice, true)
    }

    /// Answer the permission dialog the selected session waits on, once, via
    /// the view the user acted on. Called off the main thread.
    pub fn send_permission(
        &self,
        watch: Arc<WorkWatch>,
        permission: OutgoingPermission,
    ) -> ReplyOutcome {
        let OutgoingPermission {
            generation,
            session,
            agent,
            wait,
            request,
            choice,
        } = permission;
        let not_sent = |why: &str| ReplyOutcome::NotSent { why: why.into() };
        let Some(route) = watch.route_for_permission(&generation, &session, &agent, wait, request)
        else {
            return not_sent("the request or connection changed before answering");
        };
        let Some(kind) = Agent::parse(&agent) else {
            return not_sent("the session's agent cannot take the answer");
        };
        let reply = ReplyKey {
            machine: watch.key,
            generation: route.host_generation(),
            session: session.clone(),
            wait,
        };
        if let Err(held) = self.replies.lock().unwrap().begin(&reply) {
            return ReplyOutcome::Held {
                why: held.to_string(),
            };
        }
        let outcome = self.runtime.block_on(link::send_permission(
            &route.remote,
            &route.identity,
            (&session, kind, wait, request),
            choice.into(),
            || {
                watch
                    .route_for_permission(&generation, &session, &agent, wait, request)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        self.replies.lock().unwrap().end(reply, &outcome);
        outcome.into()
    }

    pub fn start_side_chat(
        &self,
        watch: Arc<WorkWatch>,
        prompt: OutgoingPrompt,
        item: Option<u64>,
    ) -> Result<String, PhoneError> {
        let current = || watch.route_for(&prompt.generation, &prompt.session, &prompt.agent, None);
        let route =
            current().ok_or_else(|| failed("The session or connection changed before sending"))?;
        self.runtime
            .block_on(link::start_side_chat(
                &route.remote,
                &route.identity,
                &prompt,
                item,
                || current().is_some_and(|live| Arc::ptr_eq(&live, &route)),
            ))
            .map_err(|why| {
                let via_bridge = route.bridge.is_some() && why.contains("127.0.0.1:");
                failed(connection_failure(why, via_bridge))
            })
    }

    /// Send what waits in the session's queue now, via the view the user
    /// acted on. Called off the main thread.
    pub fn send_queued_now(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        agent: String,
    ) -> ReplyOutcome {
        let not_sent = |why: &str| ReplyOutcome::NotSent { why: why.into() };
        let Some(route) = watch.route_for(&generation, &session, &agent, None) else {
            return not_sent("the session or connection changed before sending");
        };
        let Some(kind) = Agent::parse(&agent) else {
            return not_sent("the session's agent has no queue");
        };
        self.runtime
            .block_on(link::send_queued_now(
                &route.remote,
                &route.identity,
                &session,
                kind,
                || {
                    watch
                        .route_for(&generation, &session, &agent, None)
                        .is_some_and(|live| Arc::ptr_eq(&live, &route))
                },
            ))
            .into()
    }

    /// Save an issue for a project or a directory the board lists, through
    /// the view the user acted on. Called off the main thread.
    pub fn create_issue(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        issue: NewIssue,
    ) -> IssueOutcome {
        let Some(route) = watch.route_for_issue(&generation, &issue) else {
            return IssueOutcome::NotSaved {
                why: "the group or connection changed before saving".into(),
            };
        };
        let request = {
            let state = watch.state.lock().unwrap();
            let Some(live) = state.live.as_ref() else {
                return IssueOutcome::NotSaved {
                    why: "the connection was lost before saving".into(),
                };
            };
            match issue.request(&live.board) {
                Ok(request) => request,
                Err(why) => return IssueOutcome::NotSaved { why },
            }
        };
        let mut outcome = self.runtime.block_on(link::create_issue(
            &route.remote,
            &route.identity,
            request,
            &issue.images,
            &issue.files,
            || {
                watch
                    .route_for_issue(&generation, &issue)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        outcome.into()
    }

    /// Change the words of an issue the board lists as open, through the view
    /// the user acted on. Called off the main thread.
    pub fn edit_issue(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        change: IssueChange,
    ) -> IssueOutcome {
        let Some(route) = watch.route_for_edit(&generation, &change.id) else {
            return IssueOutcome::NotSaved {
                why: "the issue or connection changed before saving".into(),
            };
        };
        let title = {
            let state = watch.state.lock().unwrap();
            let Some(live) = state.live.as_ref() else {
                return IssueOutcome::NotSaved {
                    why: "the connection was lost before saving".into(),
                };
            };
            match change.request(&live.board) {
                Ok(title) => title,
                Err(why) => return IssueOutcome::NotSaved { why },
            }
        };
        let mut outcome = self.runtime.block_on(link::edit_issue(
            &route.remote,
            &route.identity,
            &change.id,
            title,
            change.body.clone(),
            &change.images,
            &change.files,
            || {
                watch
                    .route_for_edit(&generation, &change.id)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        outcome.into()
    }

    /// Take an issue the board lists off the lists, through the view the user
    /// acted on. Called off the main thread.
    pub fn hide_issue(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
    ) -> IssueOutcome {
        let Some(route) = watch.route_for_hide(&generation, &id) else {
            return IssueOutcome::NotSaved {
                why: "the issue is at work, or it or the connection changed".into(),
            };
        };
        let mut outcome = self.runtime.block_on(link::hide_issue(
            &route.remote,
            &route.identity,
            &id,
            true,
            || {
                watch
                    .route_for_hide(&generation, &id)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        outcome.into()
    }

    /// Give an issue the board lists a priority, in any state, through the
    /// view the user acted on. What it follows is left as it is. Called off the
    /// main thread.
    pub fn order_issue(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
        priority: crate::issues::IssuePriority,
    ) -> IssueOutcome {
        let Some(route) = watch.route_for_order(&generation, &id) else {
            return IssueOutcome::NotSaved {
                why: "the issue is no longer listed, or the connection changed".into(),
            };
        };
        let mut outcome = self.runtime.block_on(link::order_issue(
            &route.remote,
            &route.identity,
            &id,
            priority,
            || {
                watch
                    .route_for_order(&generation, &id)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        outcome.into()
    }

    /// Replace the issues a listed issue follows with `after`, ids, checked
    /// against `expected_after`, the ids the person was looking at, through the
    /// view the user acted on. Both come from a [`crate::issues::PredecessorDraft`].
    /// The work host refuses it, saving nothing, when the list was changed
    /// elsewhere meanwhile, or would make a cycle. Called off the main thread.
    pub fn set_predecessors(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
        after: Vec<String>,
        expected_after: Vec<String>,
    ) -> IssueOutcome {
        let Some(route) = watch.route_for_order(&generation, &id) else {
            return IssueOutcome::NotSaved {
                why: "the issue is no longer listed, or the connection changed".into(),
            };
        };
        let mut outcome = self.runtime.block_on(link::set_predecessors(
            &route.remote,
            &route.identity,
            &id,
            after,
            expected_after,
            || {
                watch
                    .route_for_order(&generation, &id)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        outcome.into()
    }

    /// Move an issue the board lists to the state chosen in its State menu,
    /// through the view the user acted on. Called off the main thread.
    pub fn move_issue(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
        to: crate::issues::IssueMove,
    ) -> IssueOutcome {
        let Some(route) = watch.route_for_move(&generation, &id, to) else {
            return IssueOutcome::NotSaved {
                why: "the issue is at work or in another state now, or the connection changed"
                    .into(),
            };
        };
        let mut outcome = self.runtime.block_on(link::move_issue(
            &route.remote,
            &route.identity,
            &id,
            to,
            || {
                watch
                    .route_for_move(&generation, &id, to)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        outcome.into()
    }

    /// Send via the view the user acted on. Called off the main thread.
    pub fn send_prompt(&self, watch: Arc<WorkWatch>, prompt: OutgoingPrompt) -> ReplyOutcome {
        let OutgoingPrompt {
            generation,
            session,
            agent,
            wait,
            text,
            images,
            files,
        } = &prompt;
        let wait = *wait;
        let not_sent = |why: &str| ReplyOutcome::NotSent { why: why.into() };
        let Some(route) = watch.route_for(generation, session, agent, wait) else {
            return not_sent("the session or connection changed before sending");
        };
        let Some(kind) = Agent::parse(agent) else {
            return not_sent("the session's agent cannot take the message");
        };
        if text.trim().is_empty() && images.is_empty() && files.is_empty() {
            return not_sent("the message is empty");
        }
        let reply = wait.map(|wait| ReplyKey {
            machine: watch.key,
            generation: route.host_generation(),
            session: session.clone(),
            wait,
        });
        if let Some(reply) = &reply
            && let Err(held) = self.replies.lock().unwrap().begin(reply)
        {
            return ReplyOutcome::Held {
                why: held.to_string(),
            };
        }

        let mut outcome = self.runtime.block_on(link::send_prompt(
            &route.remote,
            &route.identity,
            &prompt,
            kind,
            || {
                watch
                    .route_for(generation, session, agent, wait)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        if let Some(reply) = reply {
            self.replies.lock().unwrap().end(reply, &outcome);
        }
        outcome.into()
    }
}

impl Phone {
    fn send_choice_on(
        &self,
        watch: &WorkWatch,
        choice: &OutgoingChoice,
        notification: bool,
    ) -> ReplyOutcome {
        let not_sent = |why: &str| ReplyOutcome::NotSent { why: why.into() };
        let Some((route, questions)) = watch.route_for_choice(choice, notification) else {
            return not_sent("the question or connection changed before answering");
        };
        let Some(kind) = Agent::parse(&choice.agent) else {
            return not_sent("the session's agent cannot take the answer");
        };
        let answers = match sessions::replies(&questions, &choice.choices) {
            Ok(answers) => answers,
            Err(why) => return not_sent(&why),
        };
        let reply = ReplyKey {
            machine: watch.key,
            generation: route.host_generation(),
            session: choice.session.clone(),
            wait: choice.wait,
        };
        if let Err(held) = self.replies.lock().unwrap().begin(&reply) {
            return ReplyOutcome::Held {
                why: held.to_string(),
            };
        }
        let outcome = self.runtime.block_on(link::send_answer(
            &route.remote,
            &route.identity,
            &choice.session,
            kind,
            choice.wait,
            answers,
            || {
                watch
                    .route_for_choice(choice, notification)
                    .is_some_and(|(live, _)| Arc::ptr_eq(&live, &route))
            },
        ));
        self.replies.lock().unwrap().end(reply, &outcome);
        outcome.into()
    }

    fn login_ask(
        &self,
        watch: &WorkWatch,
        generation: &str,
        request: PhoneLoginAsk,
    ) -> Result<Option<Answer>, PhoneError> {
        let route = watch
            .live_route(generation)
            .ok_or_else(|| failed("The connection changed before contacting the login program"))?;
        self.runtime
            .block_on(link::phone_login(
                &route.remote,
                &route.identity,
                request,
                || {
                    watch
                        .live_route(generation)
                        .is_some_and(|live| Arc::ptr_eq(&live, &route))
                },
            ))
            .map_err(|why| {
                let via_bridge = route.bridge.is_some() && why.contains("127.0.0.1:");
                failed(connection_failure(why, via_bridge))
            })
    }
}

async fn while_foreground<T>(
    phase: &mut watch::Receiver<DisplayPhase>,
    revision: u64,
    until: impl Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        biased;
        _ = phase.wait_for(|p| !p.foreground || p.revision != revision) => None,
        result = until => Some(result),
    }
}

async fn watch_updates(
    mut routes: watch::Receiver<Option<Arc<UpdateRoute>>>,
    mut phase: watch::Receiver<DisplayPhase>,
    installed_version: u64,
    tell: impl Fn(u64, Option<AndroidUpdate>),
    check: impl AsyncFn(&Remote) -> Option<AndroidUpdate>,
) {
    let mut previous: Option<Weak<UpdateRoute>> = None;
    let mut offered = None;
    let mut next_poll = Instant::now();
    let mut returned_poll = next_poll;
    let mut published_revision = None;
    loop {
        let Ok(revision) = phase.wait_for(|p| p.foreground).await.map(|p| p.revision) else {
            return;
        };
        let route = routes.borrow_and_update().clone();
        let changed_route = match (&previous, &route) {
            (Some(previous), Some(route)) => !std::ptr::eq(previous.as_ptr(), Arc::as_ptr(route)),
            _ => previous.is_some() != route.is_some(),
        };
        if changed_route {
            previous = route.as_ref().map(Arc::downgrade);
            offered = None;
            next_poll = Instant::now();
        }
        if changed_route || published_revision != Some(revision) {
            next_poll = next_poll.min(returned_poll);
            tell(revision, offered);
            published_revision = Some(revision);
        }
        let next = tokio::select! {
            biased;
            changed = phase.changed() => changed,
            changed = routes.changed() => changed,
            () = async {
                let Some(route) = route else {
                    return std::future::pending().await;
                };
                tokio::time::sleep_until(next_poll).await;
                // Suspension can cancel a poll after it has dialed.
                next_poll = Instant::now() + UPDATE_INTERVAL;
                returned_poll = Instant::now() + UPDATE_RETURN;
                let offer = check(&route.remote).await
                    .filter(|offer| u64::from(offer.version_code) > installed_version);
                next_poll = Instant::now() + UPDATE_INTERVAL;
                returned_poll = Instant::now() + UPDATE_RETURN;
                if offer != offered {
                    offered = offer;
                    tell(revision, offered);
                }
            } => Ok(()),
        };
        if next.is_err() {
            return;
        }
    }
}

async fn candidate_route(
    attempt: RouteAttempt,
    machine: &Machine,
    identity: &Identity,
    kept: &Mutex<Machines>,
    multicast: &dyn Multicast,
    tailcat: &Arc<dyn Tailcat>,
) -> Result<Option<(Remote, Option<Arc<Route>>)>, LinkError> {
    let remote = |address| Remote::new(identity.clone(), machine.key, address);
    match attempt {
        RouteAttempt::Saved => {
            Ok((!machine.address.is_empty()).then(|| (remote(machine.address.clone()), None)))
        }
        RouteAttempt::Discovery => {
            let Some(found) = recover(identity, machine.key, &machine.address, multicast).await?
            else {
                return Ok(None);
            };
            let saved = keep_recovered_address(
                &kept.lock().unwrap(),
                &machine.key,
                &machine.address,
                found.address(),
            )
            .map_err(|error| LinkError::Lost(error.to_string()))?;
            Ok(saved.then_some((found, None)))
        }
        RouteAttempt::Tailcat => Ok(machine
            .tailcat
            .as_deref()
            .and_then(|address| Route::new(tailcat.clone(), address))
            .map(|bridge| (remote(bridge.address()), Some(bridge)))),
    }
}

/// An announcement only supplies locations. Try the pinned gateway at each
/// one before allowing a replacement for the saved address.
async fn recover(
    identity: &Identity,
    key: Fingerprint,
    previous: &str,
    multicast: &dyn Multicast,
) -> Result<Option<Remote>, LinkError> {
    let found = {
        let _receiving = Receiving::start(multicast);
        tsumugi_net::find(key, DISCOVERY_WAIT).await.ok().flatten()
    };
    for address in found.iter().flat_map(addresses) {
        let address = address.to_string();
        if address == previous {
            continue;
        }
        let remote = Remote::new(identity.clone(), key, address);
        match link::info(&remote).await {
            Ok(_) => return Ok(Some(remote)),
            Err(LinkError::NotPaired) => return Err(LinkError::NotPaired),
            Err(_) => {}
        }
    }
    Ok(None)
}

fn keep_recovered_address(
    machines: &Machines,
    key: &Fingerprint,
    previous: &str,
    found: &str,
) -> Result<bool, machines::MachinesError> {
    match machines.get(key) {
        Ok(machine) if machine.address == previous => machines.readdress(key, found).map(|_| true),
        Ok(_) | Err(machines::MachinesError::Unknown) => Ok(false),
        Err(error) => Err(error),
    }
}

/// The host part of `address`, a machine's name until the user gives it
/// another.
fn host(address: &str) -> &str {
    let host = address.rsplit_once(':').map_or(address, |(host, _)| host);
    host.trim_start_matches('[').trim_end_matches(']')
}

impl From<LinkError> for PhoneError {
    fn from(error: LinkError) -> Self {
        failed(error)
    }
}

fn machine_offers(rows: &[sessions::MachinePort], session: &str, port: u16) -> bool {
    rows.iter()
        .any(|p| p.previewable && p.session_id == session && p.number == port)
}
struct Preview {
    session: String,
    forward: tsumugi_net::PortForward,
    route: Arc<SelectedRoute>,
}
impl WatchState {
    fn offers(&self, session: &str, port: u16) -> bool {
        self.ports
            .as_ref()
            .is_some_and(|(id, ports)| id == session && ports.iter().any(|p| p.number == port))
    }
}
#[uniffi::export]
impl WorkWatch {
    pub fn previewing(&self) -> Option<u16> {
        self.state
            .lock()
            .unwrap()
            .preview
            .as_ref()
            .map(|p| p.forward.remote())
    }
    pub fn stop_preview(&self) {
        self.state.lock().unwrap().preview = None;
    }
}
#[uniffi::export]
impl Phone {
    pub fn preview(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        port: u16,
    ) -> Result<String, PhoneError> {
        let mut state = watch.state.lock().unwrap();
        let route = state
            .live
            .as_ref()
            .filter(|l| l.route.generation == generation)
            .ok_or_else(|| failed("The connection changed"))?
            .route
            .clone();
        let selected =
            state.offers(&session, port) && watch.selection.borrow().as_deref() == Some(&session);
        let listed = *watch.machine_ports_shown.borrow()
            && state
                .live
                .as_ref()
                .is_some_and(|l| machine_offers(&l.machine_ports, &session, port));
        if !selected && !listed {
            return Err(failed("The server is no longer listed"));
        }
        let _guard = self.runtime.enter();
        let forward = route
            .remote
            .forward_port(port)
            .map_err(|_| failed("Could not open the local preview port"))?;
        let url = format!("http://127.0.0.1:{}", forward.local());
        state.preview = Some(Preview {
            session,
            forward,
            route,
        });
        Ok(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_s_server_can_be_previewed_from_the_machine_s_list() {
        use tsumugi_protocol::testing::{listed, snapshot};
        let id = tsumugi_model::daemon::hex(7);
        let mut work = snapshot()
            .listed(listed().terminal(tsumugi_model::testing::shell(7, "/w")))
            .build();
        work.details.sessions.entry(id.clone()).or_default().ports =
            Some(vec![tsumugi_model::Port {
                port: 3000,
                host: "127.0.0.1".into(),
                ..Default::default()
            }]);
        let rows = sessions::machine_ports(&work);
        assert!(machine_offers(&rows, &id, 3000));
        assert!(!machine_offers(&rows, &id, 3001));
        assert!(!machine_offers(&rows, "a", 3000));
    }

    #[test]
    fn only_current_foreground_callbacks_can_publish_actionable_work() {
        let mut state = WatchState::default();
        assert!(state.can_publish(0));
        state.phase = DisplayPhase {
            revision: 1,
            foreground: false,
        };
        assert!(!state.can_publish(0));
        assert!(!state.can_publish(1));
        state.phase = DisplayPhase {
            revision: 2,
            foreground: true,
        };
        assert!(!state.can_publish(0));
        assert!(state.can_publish(2));
        state.stopped = true;
        assert!(!state.can_publish(2));
    }

    #[tokio::test]
    async fn a_stopped_display_or_superseded_attempt_does_not_start_network_work() {
        let (display, mut phase) = watch::channel(DisplayPhase {
            revision: 1,
            foreground: false,
        });
        assert_eq!(
            while_foreground(&mut phase, 1, async { panic!("started a paused attempt") }).await,
            None::<()>,
        );
        display.send_replace(DisplayPhase {
            revision: 2,
            foreground: true,
        });
        assert_eq!(
            while_foreground(&mut phase, 0, async { panic!("started a stale attempt") }).await,
            None::<()>,
        );
        assert_eq!(while_foreground(&mut phase, 2, async { 2 }).await, Some(2));
    }

    #[tokio::test(start_paused = true)]
    async fn update_polling_keeps_the_offer_and_deadline_when_the_same_route_resumes() {
        use tokio::sync::mpsc;
        use tokio::time::{Instant, advance};

        let identity = Identity::generate().unwrap();
        let route = |address| {
            Arc::new(UpdateRoute {
                remote: Remote::new(identity.clone(), Fingerprint::of(b"test"), address),
                bridge: None,
            })
        };
        let (routes, candidates) = watch::channel(Some(route("saved")));
        let (display, phase) = watch::channel(DisplayPhase::default());
        let (tell, mut told) = mpsc::unbounded_channel();
        let (poll, mut polled) = mpsc::unbounded_channel();
        let offer = AndroidUpdate {
            version_code: 2,
            size: 10,
            sha256: [42; 32],
        };
        let watch = tokio::spawn(watch_updates(
            candidates,
            phase,
            1,
            move |revision, offer| tell.send((revision, offer)).unwrap(),
            async move |remote: &Remote| {
                poll.send((remote.address().to_owned(), Instant::now()))
                    .unwrap();
                Some(offer)
            },
        ));

        let start = Instant::now();
        assert_eq!(told.recv().await, Some((0, None)));
        assert_eq!(polled.recv().await, Some(("saved".into(), start)));
        assert_eq!(told.recv().await, Some((0, Some(offer))));

        advance(Duration::from_secs(5)).await;
        display.send_replace(DisplayPhase {
            revision: 1,
            foreground: false,
        });
        advance(Duration::from_secs(5)).await;
        display.send_replace(DisplayPhase {
            revision: 2,
            foreground: true,
        });
        assert_eq!(told.recv().await, Some((2, Some(offer))));
        assert_eq!(
            polled.recv().await,
            Some(("saved".into(), start + UPDATE_RETURN))
        );
        let left_open = Instant::now();
        assert_eq!(
            polled.recv().await,
            Some(("saved".into(), left_open + UPDATE_INTERVAL))
        );

        display.send_replace(DisplayPhase {
            revision: 3,
            foreground: false,
        });
        advance(UPDATE_RETURN + Duration::from_secs(1)).await;
        assert!(polled.try_recv().is_err());
        let resumed = Instant::now();
        display.send_replace(DisplayPhase {
            revision: 4,
            foreground: true,
        });
        assert_eq!(told.recv().await, Some((4, Some(offer))));
        assert_eq!(polled.recv().await, Some(("saved".into(), resumed)));

        let changed = Instant::now();
        routes.send_replace(Some(route("discovered")));
        assert_eq!(told.recv().await, Some((4, None)));
        assert_eq!(polled.recv().await, Some(("discovered".into(), changed)));
        assert_eq!(told.recv().await, Some((4, Some(offer))));
        drop(display);
        watch.await.unwrap();
    }

    #[test]
    fn the_verified_tailcat_route_is_tried_once_before_the_local_fallback() {
        assert_eq!(
            route_attempts(true),
            [
                RouteAttempt::Tailcat,
                RouteAttempt::Saved,
                RouteAttempt::Discovery
            ],
        );
        assert_eq!(
            route_attempts(false),
            [
                RouteAttempt::Saved,
                RouteAttempt::Discovery,
                RouteAttempt::Tailcat
            ],
        );
    }

    #[test]
    fn a_notification_answer_for_a_stale_wait_has_no_route() {
        use tsumugi_protocol::{RemoteEndpoint, SessionState};

        let endpoint = RemoteEndpoint {
            instance: "test".into(),
            generation: "work".into(),
            pid: 1,
            socket: "/test".into(),
            build: "test".into(),
            protocols: vec![40],
        };
        let mut state: SessionState = serde_json::from_value(serde_json::json!({
            "id": "asking", "name": "Asking", "state": {"Waiting": "Input"},
            "rest": null, "wait": 9, "question_agent": "claude",
            "question": {"wait": 9, "questions": [{
                "header": "", "text": "Which way?", "options": [{"label": "Fast", "about": ""}],
                "multiple": false, "allows_own": false
            }]}
        }))
        .unwrap();
        let mut work = NotificationWork {
            route: Arc::new(SelectedRoute {
                remote: Remote::new(Identity::generate().unwrap(), Fingerprint::of(b"test"), ""),
                identity: RemoteInfo {
                    instance: "test".into(),
                    work: endpoint.clone(),
                    terminal: endpoint,
                },
                generation: "generation".into(),
                bridge: None,
            }),
            sessions: sessions::notification_sessions(&[state.clone()]),
        };
        let mut choice = OutgoingChoice {
            generation: "generation".into(),
            session: "asking".into(),
            agent: "claude".into(),
            wait: 8,
            choices: vec![QuestionChoice {
                picked: vec![1],
                own: None,
            }],
        };
        assert!(work.route_for_choice(&choice).is_none());
        choice.wait = 9;
        assert!(work.route_for_choice(&choice).is_some());
        let held = [HeldStartEntry::from(&held::tests::held())];
        let mut one = OutgoingChoice {
            session: held[0].id.clone(),
            wait: held[0].wait,
            choices: Vec::new(),
            generation: choice.generation.clone(),
            agent: choice.agent.clone(),
        };
        assert!(held_route(&work.route, &held, &one).is_some());
        one.wait += 1;
        assert!(held_route(&work.route, &held, &one).is_none());
        state.question = None;
        work.sessions = sessions::notification_sessions(&[state]);
        assert!(work.route_for_choice(&choice).is_none());
    }

    #[test]
    fn ordinary_hostnames_starting_with_tc_remain_local_addresses() {
        assert!(!is_tailcat("tc-work.local:47130"));
        assert!(!is_tailcat("tc-work"));
        assert!(!is_tailcat(&format!("tc{}.local", "a".repeat(70))));
        assert!(!is_tailcat(&format!("tc{}:47130", "a".repeat(70))));
        assert!(is_tailcat(&format!("tc{}", "a".repeat(80))));
    }

    #[test]
    fn a_proxy_failure_does_not_expose_the_local_bridge_address() {
        let failure = "Nothing answered at 127.0.0.1:39813".to_string();
        assert_eq!(
            connection_failure(failure.clone(), true),
            "Cannot reach the work machine through Tailcat"
        );
        assert_eq!(connection_failure(failure.clone(), false), failure);
    }

    #[test]
    fn a_tailcat_route_lives_until_the_last_reply_releases_it() {
        struct Bridge(Mutex<Vec<u16>>);
        impl Tailcat for Bridge {
            fn start(&self, _: String) -> u16 {
                1234
            }
            fn stop(&self, port: u16) {
                self.0.lock().unwrap().push(port);
            }
        }
        let bridge = Arc::new(Bridge(Mutex::new(Vec::new())));
        let watching = Route::new(bridge.clone(), "tcSecret").unwrap();
        let replying = watching.clone();
        assert_eq!(watching.address(), "127.0.0.1:1234");
        drop(watching);
        assert!(bridge.0.lock().unwrap().is_empty());
        drop(replying);
        assert_eq!(*bridge.0.lock().unwrap(), vec![1234]);
    }

    #[test]
    fn an_announcement_supplies_a_name_and_a_non_loopback_address() {
        let mut found = tsumugi_net::Found {
            name: "Work PC".into(),
            server: Fingerprint::of(b"work pc"),
            addresses: vec!["127.0.0.1:47130".parse().unwrap()],
        };
        assert!(advertised(&found).is_none());
        found.addresses.extend([
            "192.168.3.21:47130"
                .parse::<std::net::SocketAddr>()
                .unwrap(),
            "[fd00::1]:47130".parse().unwrap(),
        ]);
        assert_eq!(
            advertised(&found),
            Some(DiscoveredMachine {
                name: "Work PC".into(),
                address: "192.168.3.21:47130".into(),
            })
        );
    }

    #[test]
    fn a_recovered_address_does_not_overwrite_one_the_user_changed_or_revive_a_forgotten_machine() {
        let dir = tempfile::tempdir().unwrap();
        let machines = Machines::new(dir.path());
        let key = Fingerprint::of(b"work pc");
        let original = "old.local:47130";
        machines
            .keep(Machine {
                key,
                name: "Work PC".into(),
                address: original.into(),
                tailcat: None,
            })
            .unwrap();
        assert!(keep_recovered_address(&machines, &key, original, "new.local:47130").unwrap());
        assert_eq!(machines.get(&key).unwrap().address, "new.local:47130");
        machines.readdress(&key, "manual.local").unwrap();
        assert!(!keep_recovered_address(&machines, &key, "new.local:47130", original).unwrap());
        assert_eq!(machines.get(&key).unwrap().address, "manual.local:47130");
        machines.forget(&key).unwrap();
        assert!(!keep_recovered_address(&machines, &key, original, "new.local:47130").unwrap());
        assert!(machines.list().unwrap().is_empty());
    }

    #[test]
    fn a_machine_is_first_named_by_the_host_it_was_reached_at() {
        assert_eq!(host("work-box.local:47130"), "work-box.local");
        assert_eq!(host("[fd00::5]:47130"), "fd00::5");
    }
}
