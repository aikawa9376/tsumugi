//! What the app's Kotlin calls, through the bindings uniffi generates: the
//! phone with its key and its machines, pairing, watching a machine's waits
//! and replying to one.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use tsumugi_model::Agent;
use tsumugi_net::{Fingerprint, Identity, Remote};

use crate::link::{self, LinkError};
use crate::machines::{self, Machine, Machines};
use crate::pairing::{self, Step};
use crate::reply::{Outcome, Replies};
use crate::waits::{Answer, Waiting};

/// The longest a lost connection waits before it is tried again.
const BACKOFF: Duration = Duration::from_secs(30);
const DISCOVERY_WAIT: Duration = Duration::from_secs(3);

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

/// A private local bridge to a Tailcat address. Zero means invalid or unavailable.
#[uniffi::export(with_foreign)]
pub trait Tailcat: Send + Sync {
    fn start(&self, address: String) -> u16;
    fn stop(&self, port: u16);
}

struct SelectedRoute {
    remote: Remote,
    _bridge: Option<Arc<Route>>,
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

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum WaitAnswer {
    Reply,
    AtWindow { asks: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WaitEntry {
    pub session: String,
    pub wait: u64,
    pub name: String,
    pub workspace: String,
    /// What the user calls the agent.
    pub agent: String,
    /// The agent as a reply names it.
    pub agent_key: String,
    pub answer: WaitAnswer,
    pub last_user: Option<String>,
    pub last_agent: Option<String>,
}

impl From<Waiting> for WaitEntry {
    fn from(waiting: Waiting) -> Self {
        Self {
            session: waiting.session,
            wait: waiting.wait,
            name: waiting.name,
            workspace: waiting.workspace,
            agent: waiting.agent.label().into(),
            agent_key: waiting.agent.key().into(),
            answer: match waiting.answer {
                Answer::Reply => WaitAnswer::Reply,
                Answer::AtWindow { asks } => WaitAnswer::AtWindow { asks },
            },
            last_user: waiting.last_user,
            last_agent: waiting.last_agent,
        }
    }
}

/// How the connection to a machine stands.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Standing {
    Connecting,
    /// The waits told are the machine's as they are now.
    Live,
    /// Lost, and tried again shortly; the waits told last are as old as
    /// the last of them.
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

#[uniffi::export(with_foreign)]
pub trait WorkListener: Send + Sync {
    fn standing(&self, standing: Standing);
    fn waits(&self, waits: Vec<WaitEntry>);
}

#[uniffi::export(with_foreign)]
pub trait PairListener: Send + Sync {
    fn step(&self, step: PairStep);
    fn paired(&self, machine: MachineEntry);
    fn failed(&self, why: String);
}

/// This phone: its key, the machines it paired with, and the work it
/// runs.
#[derive(uniffi::Object)]
pub struct Phone {
    identity: Identity,
    machines: Arc<Mutex<Machines>>,
    runtime: tokio::runtime::Runtime,
    replies: Mutex<Replies>,
    tailcat: Arc<dyn Tailcat>,
    routes: Arc<Mutex<HashMap<Fingerprint, Weak<SelectedRoute>>>>,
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
            routes: Arc::default(),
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

    /// Watch the waits of the machine of `key`, telling `listener` how the
    /// connection stands and each time they change, connecting again while
    /// it is lost.
    pub fn watch(
        &self,
        key: String,
        multicast: Arc<dyn Multicast>,
        listener: Arc<dyn WorkListener>,
    ) -> Result<Arc<Task>, PhoneError> {
        let key = self::key(&key)?;
        let machine = self.machines.lock().unwrap().get(&key).map_err(failed)?;
        let mut remote = Remote::new(self.identity.clone(), key, machine.address.clone());
        let tailcat = self.tailcat.clone();
        let routes = self.routes.clone();
        let identity = self.identity.clone();
        let kept = self.machines.clone();
        let task = self.runtime.spawn(async move {
            let mut backoff = Duration::from_secs(1);
            let mut route: Option<Arc<Route>> = None;
            loop {
                listener.standing(Standing::Connecting);
                let selected = Arc::new(SelectedRoute {
                    remote: remote.clone(),
                    _bridge: route.clone(),
                });
                routes
                    .lock()
                    .unwrap()
                    .insert(key, Arc::downgrade(&selected));
                let mut live = false;
                let mut error = if remote.address().is_empty() {
                    LinkError::Lost("No local address".into())
                } else {
                    link::watch(&remote, |waits| {
                        if !live {
                            live = true;
                            listener.standing(Standing::Live);
                        }
                        listener.waits(waits.into_iter().map(WaitEntry::from).collect());
                    })
                    .await
                };
                {
                    let mut routes = routes.lock().unwrap();
                    if routes
                        .get(&key)
                        .is_some_and(|current| current.ptr_eq(&Arc::downgrade(&selected)))
                    {
                        routes.remove(&key);
                    }
                }
                if matches!(error, LinkError::Lost(_) | LinkError::OtherMachine) {
                    match recover(&identity, key, remote.address(), multicast.as_ref()).await {
                        Ok(Some(found)) => {
                            let saved = keep_recovered_address(
                                &kept.lock().unwrap(),
                                &key,
                                remote.address(),
                                found.address(),
                            );
                            match saved {
                                Ok(true) => {
                                    route = None;
                                    remote = found;
                                    backoff = Duration::from_secs(1);
                                    tokio::time::sleep(backoff).await;
                                    continue;
                                }
                                Ok(false) => {}
                                Err(failure) => error = LinkError::Lost(failure.to_string()),
                            }
                        }
                        Ok(None) => {}
                        Err(failure) => error = failure,
                    }
                }
                if matches!(error, LinkError::Lost(_) | LinkError::OtherMachine) && route.is_none()
                {
                    if let Some(secret) = &machine.tailcat {
                        if let Some(next) = Route::new(tailcat.clone(), secret) {
                            remote = Remote::new(identity.clone(), key, next.address());
                            route = Some(next);
                            continue;
                        }
                    }
                }
                if route.is_some() && error.passing() {
                    // Retry the direct route first on every reconnect.
                    route = None;
                    remote = Remote::new(identity.clone(), key, machine.address.clone());
                }
                if !error.passing() {
                    listener.standing(Standing::Refused {
                        why: error.to_string(),
                    });
                    return;
                }
                let why = if matches!(error, LinkError::Lost(_)) {
                    connection_failure(error.to_string(), selected._bridge.is_some())
                } else {
                    error.to_string()
                };
                listener.standing(Standing::Lost { why });
                if live {
                    backoff = Duration::from_secs(1);
                }
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(BACKOFF);
            }
        });
        Ok(Arc::new(Task {
            task: task.abort_handle(),
        }))
    }

    /// Reply `text` to the wait `wait` of `session`, whose agent is
    /// `agent`, on the machine of `key`. Waits for the outcome; called off
    /// the main thread.
    pub fn reply(
        &self,
        key: String,
        session: String,
        agent: String,
        wait: u64,
        text: String,
    ) -> ReplyOutcome {
        let not_sent = |why: String| ReplyOutcome::NotSent { why };
        let parsed = match self::key(&key) {
            Ok(key) => key,
            Err(error) => return not_sent(error.to_string()),
        };
        let selected = self
            .routes
            .lock()
            .unwrap()
            .get(&parsed)
            .and_then(Weak::upgrade);
        let Some(selected) = selected else {
            return not_sent("the work machine is not connected".into());
        };
        let remote = &selected.remote;
        let Some(agent) = Agent::parse(&agent) else {
            return not_sent(format!("no agent is called {agent}"));
        };
        if text.trim().is_empty() {
            return not_sent("the reply is empty".into());
        }
        if let Err(held) = self.replies.lock().unwrap().begin(&session, wait) {
            return ReplyOutcome::Held {
                why: held.to_string(),
            };
        }
        let mut outcome = self
            .runtime
            .block_on(link::reply(remote, &session, agent, wait, &text));
        if selected._bridge.is_some() {
            match &mut outcome {
                Outcome::NotSent { why } | Outcome::Unknown { why }
                    if why.contains("127.0.0.1:") =>
                {
                    *why = connection_failure(std::mem::take(why), true);
                }
                _ => {}
            }
        }
        self.replies.lock().unwrap().end(&session, wait, &outcome);
        outcome.into()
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

#[cfg(test)]
mod tests {
    use super::*;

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
