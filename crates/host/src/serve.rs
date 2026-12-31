//! The work host's side of a connection to its socket: it says hello, and
//! then answers what it is asked. Each connection is a window of its own: a
//! window that says hello in a version both speak is sent the whole work as
//! it shows it and, from then on, every change to that in the order the
//! host made them; what one window asks, and what is asked and waited for,
//! is answered to the one that asked alone.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Deserialize;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tsumugi_protocol::{Answer, Ask, Event, Hello, Request, decode, encode};

use crate::watch::Watched;
use crate::work::{Host, WindowId};

/// What answers an ask.
pub type Asks = Arc<dyn Fn(Ask) -> Pin<Box<dyn Future<Output = Answer> + Send>> + Send + Sync>;

/// Where each window that said hello is sent its events, by its number.
type Windows = Arc<Mutex<HashMap<WindowId, Out>>>;

/// A line to write, holding its room in a bounded queue until written.
type Queued = (String, Option<OwnedSemaphorePermit>);

#[derive(Clone)]
struct Out {
    queue: mpsc::UnboundedSender<Queued>,
    room: Option<Arc<Semaphore>>,
    failed: watch::Sender<bool>,
}

impl Out {
    /// A remote connection's queue is `bounded`, so a reader that stops
    /// reading cannot make the host keep its events without end.
    fn new(bounded: bool) -> (Self, mpsc::UnboundedReceiver<Queued>, watch::Receiver<bool>) {
        let (queue, outgoing) = mpsc::unbounded_channel();
        let (failed, failure) = watch::channel(false);
        let room = bounded.then(|| Arc::new(Semaphore::new(64)));
        (
            Self {
                queue,
                room,
                failed,
            },
            outgoing,
            failure,
        )
    }

    fn send(&self, line: String) -> Result<(), ()> {
        let room = match &self.room {
            Some(room) => room.clone().try_acquire_owned().map(Some).map_err(|_| ()),
            None => Ok(None),
        };
        if line.len() > tsumugi_protocol::client::MAX_FRAME
            || room
                .and_then(|room| self.queue.send((line, room)).map_err(|_| ()))
                .is_err()
        {
            let _ = self.failed.send(true);
            return Err(());
        }
        Ok(())
    }
}

/// The host every connection reaches, the windows it sends events to, and
/// what answers the asks.
#[derive(Clone)]
pub struct Served {
    host: Arc<Mutex<Host>>,
    windows: Windows,
    next: Arc<AtomicU64>,
    asks: Asks,
    mutations: crate::mutation::Service,
    phone_login: crate::phone_login::Service,
    environments: Arc<tokio::sync::Mutex<HashMap<String, Served>>>,
    environment: Option<Arc<crate::environment::Environment>>,
}

/// What a connection asks that is not of the work protocol: its shape is the
/// same in every version, so any window can replace any work host.
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Op {
    Stop,
    Environment { id: String },
    Environments,
    ForgetEnvironment { id: String },
}

impl Served {
    /// `host` served, its asks answered by what `asks` makes of the way to
    /// the host and the windows.
    pub fn new(host: Host, asks: impl FnOnce(Watched) -> Asks) -> Self {
        let host = Arc::new(Mutex::new(host));
        let windows = Windows::default();
        let asks = asks(Watched::new(host.clone(), outbox(&windows)));
        Self {
            host,
            windows,
            next: Arc::new(AtomicU64::new(1)),
            asks,
            mutations: crate::mutation::Service::default(),
            phone_login: crate::phone_login::Service::default(),
            environments: Arc::default(),
            environment: crate::environment::current(),
        }
    }

    async fn environment(&self, id: &str) -> Result<Served, String> {
        let mut environments = self.environments.lock().await;
        if let Some(served) = environments.get(id) {
            return Ok(served.clone());
        }
        if environments.len() >= 256 {
            return Err("Too many open working environments".into());
        }
        let context =
            crate::environment::Environment::at(id, &tsumugi_model::paths::instance_state())?;
        // Served to every window that selects it, so what keeps it read is
        // not of the connection that happened to select it first.
        let served = crate::environment::asked_remotely(
            false,
            crate::environment::run(Some(context), async {
                crate::work_host::environment_served()
            }),
        )
        .await;
        environments.insert(id.into(), served.clone());
        Ok(served)
    }

    /// Forget the environment `id`, unless a session runs in it or a window
    /// has worked in it since this host started. The environments stay
    /// locked meanwhile, so none is selected while its folder goes.
    async fn forget_environment(&self, id: &str) -> Result<(), String> {
        let environments = self.environments.lock().await;
        let running = running_sessions().await;
        crate::environment::forget(
            &tsumugi_model::paths::instance_state(),
            id,
            running.as_ref(),
            environments.contains_key(id),
        )
    }

    pub(crate) async fn stop_phone_login(&self) {
        self.phone_login.shutdown().await;
    }

    /// The way to the host and the windows, for what keeps the work read.
    pub fn watched(&self) -> Watched {
        Watched::new(self.host.clone(), outbox(&self.windows))
    }

    fn lock(&self) -> MutexGuard<'_, Host> {
        self.host
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn windows(&self) -> MutexGuard<'_, HashMap<WindowId, Out>> {
        lock_windows(&self.windows)
    }

    /// Answer `stream` until it hangs up, or until it asks the host to stop,
    /// which `stop` is then told.
    pub(crate) async fn connection(
        &self,
        stream: tsumugi_sys::local::Stream,
        hello: &Hello,
        stop: mpsc::Sender<()>,
    ) {
        let mut active = self.clone();
        let window = WindowId(self.next.fetch_add(1, Ordering::Relaxed));
        let (read, mut write) = tokio::io::split(stream);
        let remote = crate::remote::active();
        let (out, mut outgoing, mut failure) = Out::new(remote);
        // One who asks without waiting for hello may have hung up already;
        // what it asked is read all the same.
        let mut hello = hello.clone();
        if remote {
            hello.mutation_epoch = Some(self.mutations.epoch());
        }
        let mut negotiated = None;
        let mut catch_up = false;
        let mut mobile_settings = false;
        let mut mobile_readiness = false;
        let mut bot_connector_login = false;
        let mut skills = false;
        let mut take_queued = false;
        let mut edits = crate::queue::Edits::default();
        let mut mcp_servers = false;
        let mut oauth = false;
        let mut review_resume = false;
        let mut review_scope = false;
        let mut reports = false;
        let mut ended_sessions = false;
        let mut ended_summaries = false;
        let mut lessons = false;
        let _ = out.send(encode(&hello));
        let mut writer = crate::environment::spawn(async move {
            while let Some((line, _room)) = outgoing.recv().await {
                let written = write.write_all(line.as_bytes());
                let written = if remote {
                    tokio::time::timeout(std::time::Duration::from_secs(5), written)
                        .await
                        .unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()))
                } else {
                    written.await
                };
                if written.is_err() {
                    break;
                }
            }
        });
        // Dropped once the connection hangs up, which ends what waits.
        let (hung_up, _) = watch::channel(());
        let mut lines = BufReader::new(read);
        let pending = remote.then(|| Arc::new(Semaphore::new(32)));
        loop {
            let line = tokio::select! {
                line = tsumugi_protocol::client::read_line(&mut lines) => match line {
                    Ok(Some(line)) => line,
                    _ => break,
                },
                _ = failure.changed() => break,
            };
            if let Ok(op) = serde_json::from_str(&line) {
                match op {
                    Op::Stop => {
                        let _ = out.send("{\"stopping\":true}\n".into());
                        let _ = stop.send(()).await;
                        break;
                    }
                    Op::Environment { id } => {
                        if negotiated.is_some() || active.environment.is_some() {
                            break;
                        }
                        let selected = self.environment(&id).await;
                        match selected {
                            Ok(next) => {
                                if crate::environment::select(
                                    next.environment.clone().expect("scoped service"),
                                )
                                .is_err()
                                {
                                    break;
                                }
                                let epoch = next.mutations.epoch();
                                active = next;
                                let _ = out.send(format!(
                                    "{}\n",
                                    serde_json::json!({"environment": id, "epoch": epoch})
                                ));
                            }
                            Err(error) => {
                                let _ =
                                    out.send(format!("{}\n", serde_json::json!({"error": error})));
                                break;
                            }
                        }
                        continue;
                    }
                    Op::Environments => {
                        let served = served_environments().await;
                        let _ =
                            out.send(format!("{}\n", serde_json::json!({"environments": served})));
                        continue;
                    }
                    Op::ForgetEnvironment { id } => {
                        let reply = match self.forget_environment(&id).await {
                            Ok(()) => serde_json::json!({"forgotten": id}),
                            Err(error) => serde_json::json!({"error": error}),
                        };
                        let _ = out.send(format!("{reply}\n"));
                        continue;
                    }
                }
            }
            let Ok(request) = decode::<Request>(&line) else {
                continue;
            };
            match request {
                Request::Call { name } => {
                    let id = active.environment.as_ref().map(|e| e.id.as_str());
                    let state = tsumugi_model::paths::instance_state();
                    if let Err(error) = crate::environment::call(&state, id, &name) {
                        tracing::warn!(%error, %name, "cannot keep the environment's name");
                    }
                }
                Request::Ask { asked, ask } => {
                    let permit = match &pending {
                        Some(pending) => match pending.clone().try_acquire_owned() {
                            Ok(permit) => Some(permit),
                            Err(_) => break,
                        },
                        None => None,
                    };
                    if remote && negotiated.is_none() {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "greet the work host before requesting work".into(),
                            },
                        }));
                        continue;
                    }
                    if negotiated < Some(tsumugi_protocol::PULL_REQUEST_HANDOFF)
                        && requests_reviewers(&ask)
                    {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "requesting reviewers requires pull request handoff support"
                                    .into(),
                            },
                        }));
                        continue;
                    }
                    if let Some(text) = pull_request_comments_refusal(&ask, negotiated, remote) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed { text: text.into() },
                        }));
                        continue;
                    }
                    if negotiated < Some(tsumugi_protocol::AUTO_NUDGE) && sets_auto_nudge(&ask) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "Auto-nudge requires protocol 103".into(),
                            },
                        }));
                        continue;
                    }
                    if catch_up_refused(&ask, negotiated, catch_up) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "The negotiated work protocol does not support Catch Up"
                                    .into(),
                            },
                        }));
                        continue;
                    }
                    if reports_refused(&ask, negotiated, reports) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "The negotiated work protocol does not support reports"
                                    .into(),
                            },
                        }));
                        continue;
                    }
                    if ended_summaries_refused(&ask, negotiated, ended_summaries) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "The negotiated work protocol does not support summaries of ended sessions"
                                    .into(),
                            },
                        }));
                        continue;
                    }
                    if ended_sessions_refused(&ask, negotiated, ended_sessions) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text:
                                    "The negotiated work protocol does not support ended sessions"
                                        .into(),
                            },
                        }));
                        continue;
                    }
                    if lessons_refused(&ask, negotiated, lessons) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "The negotiated work protocol does not support lessons"
                                    .into(),
                            },
                        }));
                        continue;
                    }
                    if mobile_settings_refused(&ask, negotiated, mobile_settings) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text:
                                    "Update both the client and the work host to edit settings with presets"
                                        .into(),
                            },
                        }));
                        continue;
                    }
                    if mobile_readiness_refused(&ask, negotiated, mobile_readiness) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text:
                                    "The negotiated work protocol does not support mobile readiness"
                                        .into(),
                            },
                        }));
                        continue;
                    }
                    if project_secrets_refused(&ask, negotiated) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "Project secrets require work protocol 89".into(),
                            },
                        }));
                        continue;
                    }
                    if slack_refused(&ask, negotiated) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "Slack messages require work protocol 88".into(),
                            },
                        }));
                        continue;
                    }
                    if bot_connector_login_refused(&ask, negotiated, bot_connector_login) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "The negotiated work protocol does not support signing in to connectors from the window"
                                    .into(),
                            },
                        }));
                        continue;
                    }
                    if !take_queued && takes_queued(&ask) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "The negotiated work protocol cannot remove queued messages"
                                    .into(),
                            },
                        }));
                        continue;
                    }
                    if skills_refused(&ask, negotiated, skills) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text:
                                    "The negotiated work protocol does not support managing skills"
                                        .into(),
                            },
                        }));
                        continue;
                    }
                    if oauth_refused(&ask, negotiated, oauth)
                        || mcp_servers_refused(&ask, negotiated, mcp_servers)
                    {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "The negotiated work protocol does not support MCP servers"
                                    .into(),
                            },
                        }));
                        continue;
                    }
                    if review_resume_refused(&ask, negotiated, review_resume) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "The negotiated work protocol does not support resuming a review"
                                    .into(),
                            },
                        }));
                        continue;
                    }
                    if review_scope_refused(&ask, negotiated, review_scope) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "The negotiated work protocol does not support reading a review's uncommitted changes alone"
                                    .into(),
                            },
                        }));
                        continue;
                    }
                    if obsidian_vault_refused(&ask, negotiated) {
                        let _ = out.send(encode(&Event::Answer {
                            asked,
                            answer: Answer::Failed {
                                text: "The negotiated work protocol does not support the Obsidian Vault setting".into(),
                            },
                        }));
                        continue;
                    }
                    match *ask {
                        ask @ (Ask::HoldQueued { .. }
                        | Ask::EditQueued { .. }
                        | Ask::ReleaseQueued { .. }) => {
                            let answer = edits
                                .apply(ask)
                                .unwrap_or_else(|text| Answer::Failed { text });
                            let _ = out.send(encode(&Event::Answer { asked, answer }));
                        }
                        Ask::PhoneLogin(request) => {
                            let service = self.phone_login.clone();
                            let out = out.clone();
                            let mut gone = hung_up.subscribe();
                            let allowed =
                                remote && negotiated >= Some(tsumugi_protocol::PHONE_LOGIN);
                            crate::environment::spawn(async move {
                                let _permit = permit;
                                let answer = if allowed {
                                    tokio::select! {
                                        answer = service.answer(request) => answer,
                                        _ = gone.changed() => return,
                                    }
                                } else {
                                    Answer::Failed { text: "phone login requires a paired connection speaking version 21 or newer".into() }
                                };
                                let _ = out.send(encode(&Event::Answer { asked, answer }));
                            });
                            continue;
                        }
                        Ask::MutationEpoch => {
                            let _ = out.send(encode(&Event::Answer {
                                asked,
                                answer: Answer::MutationEpoch {
                                    epoch: active.mutations.epoch(),
                                },
                            }));
                            continue;
                        }
                        Ask::MutationStatus { stamp } => {
                            let _ = out.send(encode(&Event::Answer {
                                asked,
                                answer: Answer::Mutation {
                                    status: active.mutations.query(&stamp),
                                },
                            }));
                            continue;
                        }
                        Ask::Apply { stamp, request } => {
                            let (service, served, out) =
                                (active.mutations.clone(), active.clone(), out.clone());
                            crate::environment::spawn(async move {
                                let _permit = permit;
                                let status = service
                                    .apply(stamp, *request, move |request| async move {
                                        match request {
                                            Request::Ask { ask, .. } => (served.asks)(*ask).await,
                                            request => {
                                                crate::jobs::apply(
                                                    &served.watched(),
                                                    window,
                                                    request,
                                                )
                                                .await
                                            }
                                        }
                                    })
                                    .await;
                                let _ = out.send(encode(&Event::Answer {
                                    asked,
                                    answer: Answer::Mutation { status },
                                }));
                            });
                            continue;
                        }
                        ask if remote && ask.mutates() => {
                            let _ = out.send(encode(&Event::Answer {
                                asked,
                                answer: Answer::Failed {
                                    text: "remote changes require an idempotent mutation request"
                                        .into(),
                                },
                            }));
                            continue;
                        }
                        ask => {
                            let (asks, out) = (active.asks.clone(), out.clone());
                            let waits = ask.waits();
                            let mut gone = hung_up.subscribe();
                            crate::environment::spawn(async move {
                                let _permit = permit;
                                let answering = asks(ask);
                                let answer = match waits {
                                    true => {
                                        tokio::select! { answer = answering => answer, _ = gone.changed() => return }
                                    }
                                    false => answering.await,
                                };
                                let answer = answer_for_peer(answer, negotiated);
                                let _ = out.send(encode(&Event::Answer { asked, answer }));
                            });
                        }
                    }
                }
                Request::WatchBarrier { .. }
                    if negotiated < Some(tsumugi_protocol::DISPLAY_WATCH_BARRIER) => {}
                request => {
                    if remote && request.mutates() {
                        let _ = out.send(encode(&Event::Told(tsumugi_protocol::Told::Failure {
                            text: "remote changes require an idempotent mutation request".into(),
                        })));
                        continue;
                    }
                    // Sent while the host is held, so each window is sent
                    // the changes in the order they were made, and one
                    // welcomed is sent each change after its snapshot and
                    // none before it.
                    let host = &mut *active.lock();
                    let (
                        advertised_catch_up,
                        advertised_mobile_settings,
                        advertised_readiness,
                        advertised_connector_login,
                        advertised_skills,
                        advertised_mcp_servers,
                        advertised_oauth,
                        advertised_review_resume,
                        advertised_review_scope,
                        advertised_reports,
                        advertised_ended_sessions,
                        advertised_ended_summaries,
                        advertised_lessons,
                    ) = match &request {
                        Request::Hello { versions } | Request::HelloSessionStates { versions } => (
                            versions.contains(&tsumugi_protocol::CATCH_UP),
                            versions.contains(&tsumugi_protocol::MOBILE_SETTINGS),
                            versions.contains(&tsumugi_protocol::MOBILE_READINESS),
                            versions.contains(&tsumugi_protocol::BOT_CONNECTOR_LOGIN),
                            versions.contains(&tsumugi_protocol::SKILLS),
                            versions.contains(&tsumugi_protocol::MCP_SERVERS),
                            versions.contains(&tsumugi_protocol::MCP_OAUTH),
                            versions.contains(&tsumugi_protocol::REVIEW_RESUME),
                            versions.contains(&tsumugi_protocol::REVIEW_SCOPE),
                            versions.contains(&tsumugi_protocol::REPORTS),
                            versions.contains(&tsumugi_protocol::ENDED_SESSIONS),
                            versions.contains(&tsumugi_protocol::ENDED_SUMMARIES),
                            versions.contains(&tsumugi_protocol::LESSONS),
                        ),
                        _ => (
                            false, false, false, false, false, false, false, false, false, false,
                            false, false, false,
                        ),
                    };
                    let advertised_take = matches!(&request,
                        Request::Hello { versions } | Request::HelloSessionStates { versions }
                            if versions.contains(&tsumugi_protocol::TAKE_QUEUED));
                    let sent = host.handle(window, request);
                    let welcomed = sent.iter().find_map(|(to, event)| match event {
                        Event::Welcome { version } if *to == window => Some(*version),
                        _ => None,
                    });
                    let mut windows = active.windows();
                    for (to, event) in sent {
                        if to == window {
                            let _ = out.send(encode(&event));
                        } else if let Some(other) = windows.get(&to) {
                            let _ = other.send(encode(&event));
                        }
                    }
                    if let Some(version) = welcomed {
                        catch_up = advertised_catch_up && hello.supports_catch_up(version);
                        mobile_settings =
                            advertised_mobile_settings && hello.supports_mobile_settings(version);
                        mobile_readiness =
                            advertised_readiness && hello.supports_mobile_readiness(version);
                        bot_connector_login = advertised_connector_login
                            && hello.supports_bot_connector_login(version);
                        take_queued = advertised_take
                            && version >= tsumugi_protocol::TAKE_QUEUED
                            && hello.speaks.contains(&tsumugi_protocol::TAKE_QUEUED);
                        skills = advertised_skills && hello.supports_skills(version);
                        oauth = advertised_oauth && hello.supports_mcp_oauth(version);
                        mcp_servers = advertised_mcp_servers && hello.supports_mcp_servers(version);
                        review_resume =
                            advertised_review_resume && hello.supports_review_resume(version);
                        review_scope =
                            advertised_review_scope && hello.supports_review_scope(version);
                        reports = advertised_reports && hello.supports_reports(version);
                        ended_sessions =
                            advertised_ended_sessions && hello.supports_ended_sessions(version);
                        ended_summaries =
                            advertised_ended_summaries && hello.supports_ended_summaries(version);
                        lessons = advertised_lessons && hello.supports_lessons(version);
                        negotiated = Some(version);
                        windows.insert(window, out.clone());
                    }
                }
            }
        }
        drop(edits);
        drop(hung_up);
        {
            let mut host = active.lock();
            active.windows().remove(&window);
            host.leave(window);
        }
        drop(out);
        if tokio::time::timeout(std::time::Duration::from_secs(5), &mut writer)
            .await
            .is_err()
        {
            writer.abort();
            let _ = writer.await;
        }
    }
}

/// The sessions running in each environment this host serves, by the
/// environment they run in; none where the terminal host does not answer.
async fn running_sessions() -> Option<std::collections::BTreeMap<Option<String>, usize>> {
    let sessions = crate::daemon::daemon().sessions().await.ok()?;
    let mut running = std::collections::BTreeMap::new();
    for session in sessions.into_iter().filter(|s| !s.exited) {
        let id = tsumugi_term::tags::value(&session.tags, crate::environment::TAG);
        *running.entry(id).or_insert(0) += 1;
    }
    Some(running)
}

/// The environments this host serves, each with the sessions running in it;
/// none counted where the terminal host does not answer.
async fn served_environments() -> Vec<tsumugi_protocol::ServedEnvironment> {
    let running = running_sessions().await.unwrap_or_default();
    crate::environment::served(&tsumugi_model::paths::instance_state(), &running)
}

fn lock_windows(windows: &Windows) -> MutexGuard<'_, HashMap<WindowId, Out>> {
    windows
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What tells a window that said hello an event, in the order it is told.
fn outbox(windows: &Windows) -> crate::watch::Outbox {
    let windows = windows.clone();
    Arc::new(move |window, event| {
        // A window gone, or not yet welcomed, is owed nothing.
        if let Some(out) = lock_windows(&windows).get(&window) {
            let _ = out.send(encode(&event));
        }
    })
}

fn pull_request_comments_refusal(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    remote: bool,
) -> Option<&'static str> {
    match ask {
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => pull_request_comments_refusal(ask, negotiated, remote),
            _ => None,
        },
        Ask::RefreshPullRequestComments { .. } if remote => {
            Some("pull request bridge hints require the local command entry")
        }
        Ask::ReadPullRequestComments { .. }
        | Ask::SendPullRequestComments { .. }
        | Ask::RefreshPullRequestComments { .. }
            if negotiated.is_some_and(|v| v < tsumugi_protocol::PULL_REQUEST_COMMENTS) =>
        {
            Some("pull request comments require work protocol 47")
        }
        Ask::StartSession(start)
            if start.pull_request_comments_draft.is_some()
                && negotiated.is_some_and(|v| v < tsumugi_protocol::PULL_REQUEST_COMMENTS) =>
        {
            Some("pull request comments require work protocol 47")
        }
        _ => None,
    }
}

fn answer_for_peer(mut answer: Answer, version: Option<tsumugi_protocol::Version>) -> Answer {
    if version.is_some_and(|version| version < tsumugi_protocol::TASK_OVERLAPS)
        && let Answer::Readiness(read) = &mut answer
    {
        read.task_overlaps.clear();
    }
    answer
}

fn sets_auto_nudge(ask: &Ask) -> bool {
    match ask {
        Ask::SetSessionAutoNudge { .. } => true,
        Ask::Apply { request, .. } => {
            matches!(&**request,Request::Ask{ask,..} if sets_auto_nudge(ask))
        }
        _ => false,
    }
}

fn catch_up_refused(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    advertised: bool,
) -> bool {
    if advertised && negotiated >= Some(tsumugi_protocol::CATCH_UP) {
        return false;
    }
    match ask {
        Ask::ReadCatchUp | Ask::AcknowledgeCatchUp { .. } => true,
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => catch_up_refused(ask, negotiated, advertised),
            _ => false,
        },
        _ => false,
    }
}

fn reports_refused(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    advertised: bool,
) -> bool {
    if advertised && negotiated >= Some(tsumugi_protocol::REPORTS) {
        return false;
    }
    match ask {
        Ask::ReadReport { .. } => true,
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => reports_refused(ask, negotiated, advertised),
            _ => false,
        },
        _ => false,
    }
}

fn lessons_refused(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    advertised: bool,
) -> bool {
    if advertised && negotiated >= Some(tsumugi_protocol::LESSONS) {
        return false;
    }
    match ask {
        Ask::ApplyLesson { .. } | Ask::DismissLesson { .. } => true,
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => lessons_refused(ask, negotiated, advertised),
            _ => false,
        },
        _ => false,
    }
}

fn ended_sessions_refused(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    advertised: bool,
) -> bool {
    if advertised && negotiated >= Some(tsumugi_protocol::ENDED_SESSIONS) {
        return false;
    }
    match ask {
        Ask::ReadEndedSession { .. } => true,
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => ended_sessions_refused(ask, negotiated, advertised),
            _ => false,
        },
        _ => false,
    }
}

fn ended_summaries_refused(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    advertised: bool,
) -> bool {
    if advertised && negotiated >= Some(tsumugi_protocol::ENDED_SUMMARIES) {
        return false;
    }
    match ask {
        Ask::SummarizeEndedSession { .. } => true,
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => ended_summaries_refused(ask, negotiated, advertised),
            _ => false,
        },
        _ => false,
    }
}

fn mobile_settings_refused(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    advertised: bool,
) -> bool {
    if advertised && negotiated >= Some(tsumugi_protocol::PRESETS) {
        return false;
    }
    match ask {
        Ask::SaveSettings { .. } | Ask::SaveSettingsChecked { .. } => {
            negotiated < Some(tsumugi_protocol::PRESETS)
        }
        Ask::ReadMobileSettings | Ask::PatchMobileSettings { .. } => true,
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => mobile_settings_refused(ask, negotiated, advertised),
            _ => false,
        },
        _ => false,
    }
}

fn mobile_readiness_refused(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    advertised: bool,
) -> bool {
    if advertised && negotiated >= Some(tsumugi_protocol::MOBILE_READINESS) {
        return false;
    }
    match ask {
        Ask::ReadMobileReadiness { .. } => true,
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => mobile_readiness_refused(ask, negotiated, advertised),
            _ => false,
        },
        _ => false,
    }
}

fn project_secrets_refused(ask: &Ask, negotiated: Option<tsumugi_protocol::Version>) -> bool {
    match ask {
        Ask::ListProjectSecrets { .. }
        | Ask::SaveProjectSecret { .. }
        | Ask::DeleteProjectSecret { .. } => negotiated < Some(tsumugi_protocol::PROJECT_SECRETS),
        Ask::Apply { request, .. } => {
            matches!(&**request,Request::Ask{ask,..} if project_secrets_refused(ask,negotiated))
        }
        _ => false,
    }
}

fn slack_refused(ask: &Ask, negotiated: Option<tsumugi_protocol::Version>) -> bool {
    match ask {
        Ask::ReadBotSlack { .. } | Ask::ChangeBotSlack { .. } => {
            negotiated < Some(tsumugi_protocol::BOT_SLACK)
        }
        Ask::Apply { request, .. } => {
            matches!(&**request, Request::Ask { ask, .. } if slack_refused(ask, negotiated))
        }
        _ => false,
    }
}

fn bot_connector_login_refused(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    advertised: bool,
) -> bool {
    if advertised && negotiated >= Some(tsumugi_protocol::BOT_CONNECTOR_LOGIN) {
        return false;
    }
    match ask {
        Ask::SetBotConnectorClient { .. }
        | Ask::StartBotConnectorLogin { .. }
        | Ask::FinishBotConnectorLogin { .. }
        | Ask::SignOutBotConnector { .. } => true,
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => bot_connector_login_refused(ask, negotiated, advertised),
            _ => false,
        },
        _ => false,
    }
}

fn takes_queued(ask: &Ask) -> bool {
    match ask {
        Ask::HoldQueued { .. }
        | Ask::EditQueued { .. }
        | Ask::ReleaseQueued { .. }
        | Ask::TakeQueued { .. } => true,
        Ask::Apply { request, .. } => {
            matches!(&**request, Request::Ask { ask, .. } if takes_queued(ask))
        }
        _ => false,
    }
}

fn skills_refused(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    advertised: bool,
) -> bool {
    let supported = advertised && negotiated >= Some(tsumugi_protocol::SKILLS);
    match ask {
        Ask::CheckSkillUpdate { .. } => {
            !supported || negotiated < Some(tsumugi_protocol::SKILL_UPDATES)
        }
        Ask::InstallExternalSkill { token, .. } if token.update.is_some() => {
            !supported || negotiated < Some(tsumugi_protocol::SKILL_UPDATES)
        }
        Ask::ListSkills
        | Ask::PreviewSkill { .. }
        | Ask::ChangeShippedSkills { .. }
        | Ask::SearchSkills { .. }
        | Ask::ResolveExternalSkill { .. }
        | Ask::InstallExternalSkill { .. }
        | Ask::DeleteSkill { .. } => !supported,
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => skills_refused(ask, negotiated, advertised),
            _ => false,
        },
        _ => false,
    }
}

fn oauth_refused(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    advertised: bool,
) -> bool {
    match ask {
        Ask::McpOAuth { .. } => !advertised || negotiated < Some(tsumugi_protocol::MCP_OAUTH),
        Ask::Apply { request, .. } => {
            matches!(&**request,Request::Ask{ask,..} if oauth_refused(ask,negotiated,advertised))
        }
        _ => false,
    }
}

fn mcp_servers_refused(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    advertised: bool,
) -> bool {
    if advertised && negotiated >= Some(tsumugi_protocol::MCP_SERVERS) {
        return false;
    }
    match ask {
        Ask::ReadMcpServers
        | Ask::SaveMcpServers { .. }
        | Ask::SearchMcpRegistry { .. }
        | Ask::ProbeMcpServer { .. }
        | Ask::DiscoverMcpServers => true,
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => mcp_servers_refused(ask, negotiated, advertised),
            _ => false,
        },
        _ => false,
    }
}

fn review_resume_refused(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    advertised: bool,
) -> bool {
    if advertised && negotiated >= Some(tsumugi_protocol::REVIEW_RESUME) {
        return false;
    }
    match ask {
        Ask::ReadReviewResume { .. }
        | Ask::MoveReviewPosition { .. }
        | Ask::ReadReviewSince { .. }
        | Ask::ConfirmReviewPoint { .. }
        | Ask::ReadReviewCommentHistory { .. } => true,
        Ask::ReadMobileReview { read, .. } => matches!(
            read,
            tsumugi_protocol::MobileReviewRead::Resume
                | tsumugi_protocol::MobileReviewRead::Since
                | tsumugi_protocol::MobileReviewRead::Comments
        ),
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => review_resume_refused(ask, negotiated, advertised),
            _ => false,
        },
        _ => false,
    }
}

/// A review of its uncommitted changes alone is read only by a peer that
/// advertised version 70, as a host without it would answer the default change
/// to the same ask.
fn review_scope_refused(
    ask: &Ask,
    negotiated: Option<tsumugi_protocol::Version>,
    advertised: bool,
) -> bool {
    if advertised && negotiated >= Some(tsumugi_protocol::REVIEW_SCOPE) {
        return false;
    }
    match ask {
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => review_scope_refused(ask, negotiated, advertised),
            _ => false,
        },
        ask => !ask.review_range().is_default(),
    }
}

fn obsidian_vault_refused(ask: &Ask, negotiated: Option<tsumugi_protocol::Version>) -> bool {
    if negotiated.is_none_or(|version| version >= tsumugi_protocol::OBSIDIAN_VAULT) {
        return false;
    }
    match ask {
        Ask::ReadObsidianVault | Ask::SetObsidianVault { .. } => true,
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => obsidian_vault_refused(ask, negotiated),
            _ => false,
        },
        _ => false,
    }
}

fn requests_reviewers(ask: &Ask) -> bool {
    match ask {
        Ask::GitHubWrite {
            write: tsumugi_model::github::Write::Reviewers { .. },
            ..
        } => true,
        Ask::Apply { request, .. } => match &**request {
            Request::Ask { ask, .. } => requests_reviewers(ask),
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obsidian_vault_asks_require_work_protocol_support_even_when_stamped() {
        use tsumugi_protocol::{
            BOT_EDIT_CHECKED, MutationStamp, OBSIDIAN_VAULT, ObsidianVaultEdit,
        };

        let set = Ask::SetObsidianVault {
            edit: ObsidianVaultEdit::Clear,
        };
        let stamped = Ask::Apply {
            stamp: MutationStamp {
                instance: "host".into(),
                work: "work".into(),
                terminal: "term".into(),
                epoch: 1,
                id: "mutation".into(),
            },
            request: Box::new(Request::Ask {
                asked: 1,
                ask: Box::new(set.clone()),
            }),
        };
        for ask in [Ask::ReadObsidianVault, set, stamped] {
            assert!(obsidian_vault_refused(&ask, Some(BOT_EDIT_CHECKED)));
            assert!(!obsidian_vault_refused(&ask, Some(OBSIDIAN_VAULT)));
        }
        assert!(!obsidian_vault_refused(
            &Ask::ReadBotChat { id: "bot".into() },
            Some(BOT_EDIT_CHECKED)
        ));
    }

    #[test]
    fn the_pull_request_hint_is_local_and_an_earlier_peer_cannot_claim_a_draft() {
        use tsumugi_protocol::{PULL_REQUEST_COMMENTS, PULL_REQUEST_HANDOFF};

        let pull = tsumugi_model::github::PullKey {
            repository: "o/r".into(),
            number: 3,
        };
        let hint = Ask::RefreshPullRequestComments {
            project: "p".into(),
            bot: "b".into(),
            pull: pull.clone(),
        };
        assert!(pull_request_comments_refusal(&hint, Some(PULL_REQUEST_COMMENTS), true).is_some());
        assert!(pull_request_comments_refusal(&hint, Some(PULL_REQUEST_COMMENTS), false).is_none());
        assert!(pull_request_comments_refusal(&hint, None, false).is_none());
        let draft = Ask::StartSession(Box::new(tsumugi_protocol::SessionStart {
            pull_request_comments_draft: Some(tsumugi_protocol::PullRequestCommentsDraftClaim {
                pull,
                revision: "old".into(),
            }),
            ..Default::default()
        }));
        assert!(pull_request_comments_refusal(&draft, Some(PULL_REQUEST_HANDOFF), false).is_some());
        assert!(pull_request_comments_refusal(&draft, Some(PULL_REQUEST_COMMENTS), true).is_none());
    }

    #[test]
    fn a_local_window_is_queued_whatever_its_reader_lags_and_a_remote_one_is_bounded() {
        let (local, _outgoing, failure) = Out::new(false);
        for _ in 0..1000 {
            assert!(local.send("event\n".into()).is_ok());
        }
        assert!(!*failure.borrow());
        let (remote, _outgoing, failure) = Out::new(true);
        for _ in 0..64 {
            assert!(remote.send("event\n".into()).is_ok());
        }
        assert!(remote.send("event\n".into()).is_err());
        assert!(*failure.borrow());
    }
}

#[cfg(test)]
#[test]
fn task_overlap_readiness_preserves_existing_facts_for_older_peers() {
    use tsumugi_model::repository::{Change, Rev};
    use tsumugi_protocol::{
        OBSIDIAN_VAULT, ReadinessRead, TASK_OVERLAPS, TaskOverlap, TaskOverlapLevel,
        TaskOverlapReason, TaskOverlapSide,
    };
    let side = |number| TaskOverlapSide {
        number,
        worktree: format!("/task/{number}").into(),
        rev: Rev::WorkingCopy,
        change: Change {
            path: "file".into(),
            status: "M".into(),
            from: None,
        },
    };
    let read = ReadinessRead {
        unmerged_worktrees: Some(vec![]),
        task_overlaps: vec![TaskOverlap {
            path: "file".into(),
            level: TaskOverlapLevel::File,
            reason: TaskOverlapReason::Path,
            sides: [side(1), side(2)],
        }],
        ..ReadinessRead::default()
    };
    for version in [None, Some(OBSIDIAN_VAULT), Some(TASK_OVERLAPS)] {
        let answer = answer_for_peer(Answer::Readiness(read.clone()), version);
        let Answer::Readiness(answer) = answer else {
            panic!("readiness was lost")
        };
        assert_eq!(answer.unmerged_worktrees, read.unmerged_worktrees);
        assert_eq!(
            answer.task_overlaps.is_empty(),
            version == Some(OBSIDIAN_VAULT)
        );
    }
}

#[cfg(test)]
#[test]
fn catch_up_rejects_old_peers_and_checks_every_stamped_ask() {
    use tsumugi_protocol::{CATCH_UP, MutationStamp, OBSIDIAN_VAULT, TASK_OVERLAPS};

    let stamp = MutationStamp {
        instance: "test".into(),
        work: "test".into(),
        terminal: "test".into(),
        epoch: 0,
        id: "test".into(),
    };
    let wrap = |ask| Ask::Apply {
        stamp: stamp.clone(),
        request: Box::new(Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        }),
    };
    for ask in [
        Ask::ReadCatchUp,
        Ask::AcknowledgeCatchUp { through: 2 },
        wrap(wrap(Ask::AcknowledgeCatchUp { through: 2 })),
    ] {
        assert!(catch_up_refused(&ask, None, false));
        assert!(catch_up_refused(&ask, Some(OBSIDIAN_VAULT), true));
        assert!(catch_up_refused(&ask, Some(TASK_OVERLAPS), false));
        assert!(!catch_up_refused(&ask, Some(TASK_OVERLAPS), true));
        assert!(!catch_up_refused(&ask, Some(CATCH_UP), true));
    }
    assert!(!catch_up_refused(
        &Ask::TerminalHost,
        Some(TASK_OVERLAPS),
        false
    ));
}

#[cfg(test)]
#[test]
fn mobile_settings_rejects_old_peers_and_checks_every_stamped_ask() {
    use tsumugi_protocol::{
        CATCH_UP, MOBILE_SETTINGS, MobileSettingsPatch, MutationStamp, TASK_OVERLAPS,
    };

    let stamp = MutationStamp {
        instance: "test".into(),
        work: "test".into(),
        terminal: "test".into(),
        epoch: 0,
        id: "test".into(),
    };
    let wrap = |ask| Ask::Apply {
        stamp: stamp.clone(),
        request: Box::new(Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        }),
    };
    let patch = Ask::PatchMobileSettings {
        expected_revision: "missing".into(),
        patch: Box::new(MobileSettingsPatch::default()),
    };
    for ask in [
        Ask::SaveSettings {
            text: String::new(),
        },
        Ask::ReadMobileSettings,
        patch.clone(),
        wrap(wrap(patch)),
    ] {
        assert!(mobile_settings_refused(&ask, None, false));
        assert!(mobile_settings_refused(&ask, Some(CATCH_UP), true));
        assert!(mobile_settings_refused(&ask, Some(TASK_OVERLAPS), false));
        assert!(mobile_settings_refused(&ask, Some(TASK_OVERLAPS), true));
        assert!(mobile_settings_refused(&ask, Some(MOBILE_SETTINGS), true));
        assert!(!mobile_settings_refused(
            &ask,
            Some(tsumugi_protocol::PRESETS),
            true
        ));
    }
    assert!(!mobile_settings_refused(
        &Ask::TerminalHost,
        Some(TASK_OVERLAPS),
        false
    ));
}

#[cfg(test)]
#[test]
fn mobile_readiness_rejects_old_peers_and_checks_every_stamped_ask() {
    use tsumugi_protocol::{
        CATCH_UP, MOBILE_READINESS, MOBILE_SETTINGS, MutationStamp, TASK_OVERLAPS,
    };

    let stamp = MutationStamp {
        instance: "test".into(),
        work: "test".into(),
        terminal: "test".into(),
        epoch: 0,
        id: "test".into(),
    };
    let wrap = |ask| Ask::Apply {
        stamp: stamp.clone(),
        request: Box::new(Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        }),
    };
    let ask = Ask::ReadMobileReadiness {
        path: "/repo/topic".into(),
    };
    for ask in [ask.clone(), wrap(wrap(ask))] {
        assert!(mobile_readiness_refused(&ask, None, false));
        assert!(mobile_readiness_refused(&ask, Some(CATCH_UP), true));
        assert!(mobile_readiness_refused(&ask, Some(MOBILE_SETTINGS), true));
        // Both peers speaking 57 is not enough without the advertisement.
        assert!(mobile_readiness_refused(&ask, Some(TASK_OVERLAPS), false));
        assert!(mobile_readiness_refused(
            &ask,
            Some(MOBILE_READINESS),
            false
        ));
        assert!(!mobile_readiness_refused(
            &ask,
            Some(MOBILE_READINESS),
            true
        ));
    }
    assert!(!mobile_readiness_refused(
        &Ask::ReadMobileSettings,
        Some(TASK_OVERLAPS),
        false
    ));
}

#[cfg(test)]
#[test]
fn connector_sign_in_rejects_old_peers_and_checks_every_stamped_ask() {
    use tsumugi_protocol::{
        BOT_CONNECTOR_LOGIN, MOBILE_READINESS, MutationStamp, Secret, TASK_OVERLAPS,
    };

    let stamp = MutationStamp {
        instance: "test".into(),
        work: "test".into(),
        terminal: "test".into(),
        epoch: 0,
        id: "test".into(),
    };
    let wrap = |ask| Ask::Apply {
        stamp: stamp.clone(),
        request: Box::new(Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        }),
    };
    let (project, bot, connector) = (String::from("p"), String::from("b"), String::from("slack"));
    let asks = [
        Ask::SetBotConnectorClient {
            project: project.clone(),
            bot: bot.clone(),
            connector: connector.clone(),
            client_id: "id".into(),
            client_secret: Secret::new("secret"),
        },
        Ask::StartBotConnectorLogin {
            project: project.clone(),
            bot: bot.clone(),
            connector: connector.clone(),
        },
        Ask::FinishBotConnectorLogin {
            project: project.clone(),
            bot: bot.clone(),
            connector: connector.clone(),
            redirected: "x".into(),
        },
        Ask::SignOutBotConnector {
            project,
            bot,
            connector,
        },
    ];
    for ask in asks {
        for ask in [ask.clone(), wrap(wrap(ask))] {
            assert!(bot_connector_login_refused(&ask, None, false));
            assert!(bot_connector_login_refused(&ask, Some(TASK_OVERLAPS), true));
            assert!(bot_connector_login_refused(
                &ask,
                Some(MOBILE_READINESS),
                true
            ));
            // Both peers speaking 58 is not enough without the advertisement.
            assert!(bot_connector_login_refused(
                &ask,
                Some(BOT_CONNECTOR_LOGIN),
                false
            ));
            assert!(!bot_connector_login_refused(
                &ask,
                Some(BOT_CONNECTOR_LOGIN),
                true
            ));
        }
    }
    // The read the sheet already makes is not gated, so an older host keeps
    // the script it answers with.
    let read = Ask::ReadBotConnectors {
        project: "p".into(),
        bot: "b".into(),
    };
    assert!(!bot_connector_login_refused(&read, None, false));
}

#[cfg(test)]
#[test]
fn skills_asks_are_refused_without_the_advertisement_also_inside_a_stamped_request() {
    use tsumugi_protocol::{ISSUE_AFTER_EDIT, MutationStamp, SKILLS};

    let stamp = MutationStamp {
        instance: "test".into(),
        work: "test".into(),
        terminal: "test".into(),
        epoch: 0,
        id: "test".into(),
    };
    let wrap = |ask| Ask::Apply {
        stamp: stamp.clone(),
        request: Box::new(Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        }),
    };
    let asks = [
        Ask::ListSkills,
        Ask::PreviewSkill {
            place: "p".into(),
            name: "n".into(),
        },
        Ask::ChangeShippedSkills {
            skills: vec![],
            places: vec![],
            update: true,
            force: false,
        },
        Ask::SearchSkills { query: "q".into() },
        Ask::ResolveExternalSkill {
            source: "a/b".into(),
            skill: None,
            reference: None,
            name: None,
            target: "t".into(),
        },
        Ask::InstallExternalSkill {
            token: tsumugi_model::skills::ProposalToken {
                update: None,
                source: "a/b".into(),
                commit: "0".repeat(40),
                path: String::new(),
                name: "n".into(),
                target: "t".into(),
                digest: "0".repeat(64),
            },
            confirmed: true,
        },
        Ask::DeleteSkill {
            place: "p".into(),
            name: "n".into(),
        },
    ];
    for ask in asks {
        for ask in [ask.clone(), wrap(wrap(ask))] {
            assert!(skills_refused(&ask, None, false));
            assert!(skills_refused(&ask, Some(ISSUE_AFTER_EDIT), true));
            // Both peers speaking 61 is not enough without the advertisement.
            assert!(skills_refused(&ask, Some(SKILLS), false));
            assert!(!skills_refused(&ask, Some(SKILLS), true));
        }
    }
    assert!(!skills_refused(&Ask::UsageProfiles, None, false));
}

#[cfg(test)]
#[test]
fn mcp_servers_reject_old_peers_and_check_every_stamped_ask() {
    use tsumugi_protocol::{ISSUE_AFTER_EDIT, MCP_SERVERS, MutationStamp};

    let stamp = MutationStamp {
        instance: "test".into(),
        work: "test".into(),
        terminal: "test".into(),
        epoch: 0,
        id: "test".into(),
    };
    let wrap = |ask| Ask::Apply {
        stamp: stamp.clone(),
        request: Box::new(Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        }),
    };
    let asks = [
        Ask::ReadMcpServers,
        Ask::SaveMcpServers {
            expected_revision: "r".into(),
            servers: vec![],
            reviewed: vec![],
        },
        Ask::SearchMcpRegistry {
            query: "files".into(),
            cursor: None,
            limit: None,
        },
        Ask::ProbeMcpServer { id: "a".into() },
        Ask::DiscoverMcpServers,
    ];
    for ask in asks {
        for ask in [ask.clone(), wrap(wrap(ask))] {
            assert!(mcp_servers_refused(&ask, None, false));
            assert!(mcp_servers_refused(&ask, Some(ISSUE_AFTER_EDIT), true));
            // Both peers speaking 64 is not enough without the advertisement.
            assert!(mcp_servers_refused(&ask, Some(MCP_SERVERS), false));
            assert!(!mcp_servers_refused(&ask, Some(MCP_SERVERS), true));
        }
    }
    let login = Ask::McpOAuth {
        id: "a".into(),
        action: Box::new(tsumugi_protocol::McpOAuthAction::Status),
    };
    for ask in [login.clone(), wrap(login)] {
        assert!(oauth_refused(&ask, Some(MCP_SERVERS), true));
        assert!(oauth_refused(
            &ask,
            Some(tsumugi_protocol::MCP_OAUTH),
            false
        ));
        assert!(!oauth_refused(
            &ask,
            Some(tsumugi_protocol::MCP_OAUTH),
            true
        ));
    }
    assert!(!mcp_servers_refused(&Ask::ReadCatchUp, None, false));
}

#[cfg(test)]
#[test]
fn review_resume_rejects_old_peers_and_checks_every_stamped_ask() {
    use tsumugi_model::repository::Rev;
    use tsumugi_model::review_resume::ReviewPosition;
    use tsumugi_protocol::{
        ISSUE_AFTER_EDIT, MCP_SERVERS, MobileReviewRead, MutationStamp, REVIEW_RESUME, ReviewScope,
    };

    let stamp = MutationStamp {
        instance: "test".into(),
        work: "test".into(),
        terminal: "test".into(),
        epoch: 0,
        id: "test".into(),
    };
    let wrap = |ask| Ask::Apply {
        stamp: stamp.clone(),
        request: Box::new(Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        }),
    };
    let scope = || ReviewScope {
        worktree: "/w".into(),
        rev: Rev::WorkingCopy,
    };
    let mobile = |read| Ask::ReadMobileReview {
        session: "one".into(),
        read,
        range: Default::default(),
    };
    let asks = [
        Ask::ReadReviewResume { scope: scope() },
        Ask::MoveReviewPosition {
            scope: scope(),
            guide: "g".into(),
            based_on: 0,
            position: ReviewPosition {
                section: 0,
                title: "Core".into(),
                item: None,
                path: None,
            },
        },
        Ask::ReadReviewSince { scope: scope() },
        Ask::ConfirmReviewPoint {
            scope: scope(),
            token: "t".into(),
        },
        Ask::ReadReviewCommentHistory { scope: scope() },
        mobile(MobileReviewRead::Resume),
        mobile(MobileReviewRead::Since),
        mobile(MobileReviewRead::Comments),
    ];
    for ask in asks {
        for ask in [ask.clone(), wrap(wrap(ask))] {
            assert!(review_resume_refused(&ask, None, false));
            assert!(review_resume_refused(&ask, Some(MCP_SERVERS), true));
            assert!(review_resume_refused(&ask, Some(ISSUE_AFTER_EDIT), true));
            // Both peers speaking 66 is not enough without the advertisement.
            assert!(review_resume_refused(&ask, Some(REVIEW_RESUME), false));
            assert!(!review_resume_refused(&ask, Some(REVIEW_RESUME), true));
        }
    }
    // Normal review is left alone, old or new.
    for ask in [
        mobile(MobileReviewRead::Overview),
        mobile(MobileReviewRead::Count),
        Ask::ReadCatchUp,
    ] {
        assert!(!review_resume_refused(&ask, None, false));
    }
}

#[cfg(test)]
#[test]
fn an_uncommitted_review_is_refused_without_the_advertisement_also_inside_a_stamped_request() {
    use tsumugi_model::repository::Rev;
    use tsumugi_protocol::{
        MobileReviewRead, MutationStamp, REVIEW_RESUME, REVIEW_SCOPE, ReviewRange, ReviewScope,
        SESSION_CONSOLE,
    };

    let stamp = MutationStamp {
        instance: "test".into(),
        work: "test".into(),
        terminal: "test".into(),
        epoch: 0,
        id: "test".into(),
    };
    let wrap = |ask| Ask::Apply {
        stamp: stamp.clone(),
        request: Box::new(Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        }),
    };
    let scope = || ReviewScope {
        worktree: "/w".into(),
        rev: Rev::WorkingCopy,
    };
    let range = ReviewRange::Uncommitted;
    let asks = [
        Ask::ReadMobileReview {
            session: "one".into(),
            read: MobileReviewRead::Overview,
            range,
        },
        Ask::ReadMobileReview {
            session: "one".into(),
            read: MobileReviewRead::Resume,
            range,
        },
        Ask::StartMobileReviewGuide {
            session: "one".into(),
            scope: scope(),
            range,
        },
        Ask::SendMobileReview {
            session: "one".into(),
            scope: scope(),
            preview: "p".into(),
            range,
        },
    ];
    for ask in asks {
        for ask in [ask.clone(), wrap(wrap(ask))] {
            assert!(review_scope_refused(&ask, None, false));
            assert!(review_scope_refused(&ask, Some(SESSION_CONSOLE), true));
            assert!(review_scope_refused(&ask, Some(REVIEW_RESUME), true));
            // Both peers speaking 70 is not enough without the advertisement.
            assert!(review_scope_refused(&ask, Some(REVIEW_SCOPE), false));
            assert!(!review_scope_refused(&ask, Some(REVIEW_SCOPE), true));
        }
    }
    // The default change is read by every peer, and so is any other ask.
    for ask in [
        Ask::ReadMobileReview {
            session: "one".into(),
            read: MobileReviewRead::Overview,
            range: ReviewRange::Worktree,
        },
        Ask::ReadMobileReview {
            session: "one".into(),
            read: MobileReviewRead::Count,
            range: ReviewRange::Worktree,
        },
        Ask::ReadCatchUp,
    ] {
        assert!(!review_scope_refused(&ask, None, false));
        assert!(!review_scope_refused(&wrap(ask), None, false));
    }
}

#[cfg(test)]
#[test]
fn a_report_is_refused_without_the_advertisement_also_inside_a_stamped_request() {
    use tsumugi_protocol::{CI_FAILURES, MutationStamp, REPORTS};

    let read = Ask::ReadReport { id: 1 };
    let stamped = Ask::Apply {
        stamp: MutationStamp {
            instance: "test".into(),
            work: "test".into(),
            terminal: "test".into(),
            epoch: 0,
            id: "test".into(),
        },
        request: Box::new(Request::Ask {
            asked: 1,
            ask: Box::new(read.clone()),
        }),
    };
    for ask in [read, stamped] {
        assert!(reports_refused(&ask, None, false));
        assert!(reports_refused(&ask, Some(CI_FAILURES), true));
        assert!(reports_refused(&ask, Some(REPORTS), false));
        assert!(!reports_refused(&ask, Some(REPORTS), true));
    }
    assert!(!reports_refused(&Ask::ReadCatchUp, None, false));
}

#[cfg(test)]
#[test]
fn an_ended_session_is_refused_without_the_advertisement_also_inside_a_stamped_request() {
    use tsumugi_protocol::{ENDED_SESSIONS, MutationStamp, VOICE_INPUT};

    let read = Ask::ReadEndedSession {
        code: "f9vu".parse().unwrap(),
    };
    let stamped = Ask::Apply {
        stamp: MutationStamp {
            instance: "test".into(),
            work: "test".into(),
            terminal: "test".into(),
            epoch: 0,
            id: "test".into(),
        },
        request: Box::new(Request::Ask {
            asked: 1,
            ask: Box::new(read.clone()),
        }),
    };
    for ask in [read, stamped] {
        assert!(ended_sessions_refused(&ask, None, false));
        assert!(ended_sessions_refused(&ask, Some(VOICE_INPUT), true));
        assert!(ended_sessions_refused(&ask, Some(ENDED_SESSIONS), false));
        assert!(!ended_sessions_refused(&ask, Some(ENDED_SESSIONS), true));
    }
    assert!(!ended_sessions_refused(&Ask::ReadCatchUp, None, false));
}

#[cfg(test)]
#[test]
fn a_summary_of_an_ended_session_is_refused_without_the_advertisement_also_inside_a_stamped_request()
 {
    use tsumugi_protocol::{ENDED_SESSIONS, ENDED_SUMMARIES, MutationStamp};

    let summarize = Ask::SummarizeEndedSession {
        code: "f9vu".parse().unwrap(),
    };
    let stamped = Ask::Apply {
        stamp: MutationStamp {
            instance: "test".into(),
            work: "test".into(),
            terminal: "test".into(),
            epoch: 0,
            id: "test".into(),
        },
        request: Box::new(Request::Ask {
            asked: 1,
            ask: Box::new(summarize.clone()),
        }),
    };
    for ask in [summarize, stamped] {
        assert!(ended_summaries_refused(&ask, None, false));
        assert!(ended_summaries_refused(&ask, Some(ENDED_SESSIONS), true));
        assert!(ended_summaries_refused(&ask, Some(ENDED_SUMMARIES), false));
        assert!(!ended_summaries_refused(&ask, Some(ENDED_SUMMARIES), true));
    }
    let read = Ask::ReadEndedSession {
        code: "f9vu".parse().unwrap(),
    };
    assert!(!ended_summaries_refused(&read, Some(ENDED_SESSIONS), false));
}

#[cfg(test)]
#[test]
fn the_asks_for_a_lesson_are_refused_without_the_advertisement_also_inside_a_stamped_request() {
    use tsumugi_model::LessonDestination;
    use tsumugi_protocol::{ENDED_SESSIONS, LESSONS, MutationStamp};

    let stamped = |ask: &Ask| Ask::Apply {
        stamp: MutationStamp {
            instance: "test".into(),
            work: "test".into(),
            terminal: "test".into(),
            epoch: 0,
            id: "test".into(),
        },
        request: Box::new(Request::Ask {
            asked: 1,
            ask: Box::new(ask.clone()),
        }),
    };
    let apply = Ask::ApplyLesson {
        id: 1,
        title: "t".into(),
        lesson: "l".into(),
        destination: LessonDestination::Obsidian,
    };
    let dismiss = Ask::DismissLesson { id: 1 };
    for ask in [stamped(&apply), apply, stamped(&dismiss), dismiss] {
        assert!(lessons_refused(&ask, None, false));
        assert!(lessons_refused(&ask, Some(ENDED_SESSIONS), true));
        assert!(lessons_refused(&ask, Some(LESSONS), false));
        assert!(!lessons_refused(&ask, Some(LESSONS), true));
    }
    assert!(!lessons_refused(&Ask::ReadCatchUp, None, false));
}

#[test]
fn slack_requires_a_ready_version_even_inside_a_stamp() {
    use tsumugi_protocol::{BOT_SLACK, MutationStamp, ORDERED_FALLBACKS};
    let read = Ask::ReadBotSlack {
        project: "p".into(),
        bot: "b".into(),
    };
    let wrapped = Ask::Apply {
        stamp: MutationStamp {
            instance: "i".into(),
            work: "w".into(),
            terminal: "t".into(),
            epoch: 0,
            id: "id".into(),
        },
        request: Box::new(Request::Ask {
            asked: 1,
            ask: Box::new(read.clone()),
        }),
    };
    for ask in [read, wrapped] {
        assert!(slack_refused(&ask, None));
        assert!(slack_refused(&ask, Some(ORDERED_FALLBACKS)));
        assert!(!slack_refused(&ask, Some(BOT_SLACK)));
    }
}
