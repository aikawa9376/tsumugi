//! What the app's Kotlin calls, through the bindings uniffi generates: the
//! phone with its key and its machines, pairing, browsing work and sending prompts.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use tokio::time::Instant;
use tsumugi_model::Agent;
use tsumugi_model::github::PullKey;
use tsumugi_net::{AndroidUpdate, Fingerprint, Identity, Remote};
use tsumugi_protocol::{Answer, Ask, CommandsSight, HeldStart, PhoneLoginAsk, RemoteInfo};

use crate::bots::slack::{self, BotSlackView, SlackAction, SlackOutcome};
use crate::bots::{
    BotAction, BotAddress, BotChoices, BotConnectorState, BotEditOutcome, BotTidyState,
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
use crate::resources::ResourceOutcome;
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

/// A private local bridge to a Tailcat address. Zero means invalid or unavailable.
#[uniffi::export(with_foreign)]
pub trait Tailcat: Send + Sync {
    fn start(&self, address: String) -> u16;
    fn stop(&self, port: u16);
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
    pub console_input_supported: bool,
    pub terminal_console_supported: bool,
    /// Omitted when unchanged or unavailable. An empty list clears the view.
    pub terminals: Option<Vec<sessions::TerminalEntry>>,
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

mod bots;
mod console;
mod issues;
mod pages;
mod queries;
mod replies;
mod review_resume;
mod routes;
mod voice_input;
mod watch;
mod widget;

pub use replies::QueuedEdit;
pub use routes::DisplayRoute;
use routes::*;
pub use watch::WorkWatch;
use watch::*;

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
}
impl From<LinkError> for PhoneError {
    fn from(error: LinkError) -> Self {
        failed(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::watch;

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

    #[derive(Default)]
    struct RecordingBridge(Mutex<Vec<(&'static str, u16)>>);

    impl Tailcat for RecordingBridge {
        fn start(&self, _: String) -> u16 {
            self.0.lock().unwrap().push(("start", 1234));
            1234
        }

        fn stop(&self, port: u16) {
            self.0.lock().unwrap().push(("stop", port));
        }
    }

    impl RecordingBridge {
        fn route(self: &Arc<Self>) -> Arc<UpdateRoute> {
            let bridge = Route::new(self.clone(), "tcSecret").unwrap();
            Arc::new(UpdateRoute {
                remote: Remote::new(
                    Identity::generate().unwrap(),
                    Fingerprint::of(b"test"),
                    bridge.address(),
                ),
                bridge: Some(bridge),
            })
        }

        fn assert_stopped(&self) {
            assert_eq!(*self.0.lock().unwrap(), [("start", 1234), ("stop", 1234)]);
        }
    }

    #[tokio::test]
    async fn failed_gateway_probes_never_publish_a_bridge_or_keep_it_during_backoff_or_refusal() {
        for error in [
            LinkError::Lost("offline".into()),
            LinkError::NotPaired,
            LinkError::OtherMachine,
        ] {
            let bridge = Arc::new(RecordingBridge::default());
            let route = bridge.route();
            let (candidate, routes) = watch::channel(None);
            let (_display, mut phase) = watch::channel(DisplayPhase {
                revision: 1,
                foreground: true,
            });
            let result = probe_gateway(&candidate, &route, &mut phase, 1, async |_: &Remote| {
                assert!(routes.borrow().is_none());
                Err(error.clone())
            })
            .await;
            assert!(matches!(result, Some(Err(e)) if e == error));
            publish_update_route(&candidate, update_fallback(None, route, &error));
            assert!(!routes.has_changed().unwrap());
            bridge.assert_stopped();
        }
    }

    #[tokio::test]
    async fn suspending_a_gateway_probe_releases_the_previous_update_route_and_the_attempt() {
        let old = Arc::new(RecordingBridge::default());
        let bridge = Arc::new(RecordingBridge::default());
        let route = bridge.route();
        let (candidate, routes) = watch::channel(Some(old.route()));
        let (display, mut phase) = watch::channel(DisplayPhase {
            revision: 1,
            foreground: true,
        });
        let result = probe_gateway(&candidate, &route, &mut phase, 1, async |_: &Remote| {
            display.send_replace(DisplayPhase {
                revision: 2,
                foreground: false,
            });
            std::future::pending().await
        })
        .await;
        assert!(result.is_none());
        drop(route);
        assert!(routes.borrow().is_none());
        old.assert_stopped();
        bridge.assert_stopped();
    }

    #[test]
    fn a_gateway_without_compatible_work_keeps_one_update_offer_and_the_download_bridge() {
        for error in [
            LinkError::WorkUnavailable,
            LinkError::AppTooOld,
            LinkError::HostTooOld,
        ] {
            let bridge = Arc::new(RecordingBridge::default());
            let route = bridge.route();
            let (candidate, mut routes) = watch::channel(None);
            publish_update_route(&candidate, update_fallback(None, route, &error));
            let download = routes.borrow_and_update().clone().unwrap();
            let retry = Arc::new(UpdateRoute {
                remote: download.remote.clone(),
                bridge: download.bridge.clone(),
            });
            publish_update_route(&candidate, update_fallback(None, retry, &error));
            assert!(!routes.has_changed().unwrap());
            publish_update_route(&candidate, None);
            assert_eq!(*bridge.0.lock().unwrap(), [("start", 1234)]);
            drop(download);
            bridge.assert_stopped();
        }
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
