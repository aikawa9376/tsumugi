//! How the window reaches the work host: through its socket, starting one
//! where none answers and replacing one of another build, and connecting
//! again whenever it goes. Each connection opens with hello and with what
//! the window shows, so a host replaced meanwhile sends the whole work and
//! keeps read what the window shows. The link runs on a thread of its own,
//! so the window can wait for the first snapshot before it is drawn.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{mpsc, oneshot, watch};
use tsumugi_protocol::client::{Connection, ask_stop, hello};
use tsumugi_protocol::{Answer, Ask, Event, Request, SPOKEN, Told, WorkHost, judge};

mod events;
mod links;
mod remote;
mod route;
pub use events::Events;
pub use links::*;
pub use remote::{Phase as RemotePhase, Status as RemoteStatus, journal_root};
pub use route::*;

#[derive(Clone)]
enum Sending {
    Local(mpsc::UnboundedSender<Outgoing>),
    Remote(remote::Sender),
}

/// What an ask in flight is answered when the host goes before answering.
pub const GONE: &str = "The work host went away before it answered; try again";

/// A connection-bound ask reached no connection on which it could be sent.
pub const NOT_SENT: &str = "The work host disconnected before the request was sent";

struct Outgoing {
    request: Request,
    epoch: Option<u64>,
}

/// Each epoch describes the actual connection taking requests on this link.
struct ConnectionEpoch(watch::Sender<(u64, Option<bool>)>);

impl Default for ConnectionEpoch {
    fn default() -> Self {
        Self(watch::channel((0, None)).0)
    }
}

impl ConnectionEpoch {
    fn current(&self) -> Option<u64> {
        self.catch_up().map(|link| link.epoch)
    }

    fn catch_up(&self) -> Option<tsumugi_core::catch_up::Connection> {
        let (epoch, support) = *self.0.borrow();
        support.map(|supported| tsumugi_core::catch_up::Connection { epoch, supported })
    }

    fn set_connected(&self, support: Option<bool>) {
        self.0.send_if_modified(|state| {
            if state.1 == support {
                return false;
            }
            *state = (state.0 + 1, support);
            true
        });
    }
}

/// How long the link waits before trying the host again.
const AGAIN: Duration = Duration::from_millis(500);

fn refuse_foreground(supported: bool, request: &Request, waiting: &Waiting) -> bool {
    if !supported
        && let Request::Ask { asked, ask } = request
        && matches!(ask.as_ref(), Ask::ReadTerminalForeground { .. })
    {
        if let Some(waiter) = lock(waiting).remove(asked) {
            let _ = waiter.reply.send(Answer::Failed {
                text: "Update the work machine to use program-specific terminal keys".into(),
            });
        }
        return true;
    }
    false
}

fn refuse_layout(templates: bool, layout: bool, request: &Request, waiting: &Waiting) -> bool {
    let Request::Ask { asked, ask } = request else {
        return false;
    };
    let text = match ask.as_ref() {
        Ask::LayoutResult { .. } if !layout => "Update the work machine to arrange terminal panes",
        Ask::SaveLayoutTemplate { .. }
        | Ask::DeleteLayoutTemplate { .. }
        | Ask::StartLayout { .. }
        | Ask::ReleaseLayout { .. }
            if !templates =>
        {
            "Update the work machine to use saved layouts"
        }
        _ => return false,
    };
    if let Some(waiter) = lock(waiting).remove(asked) {
        let _ = waiter.reply.send(Answer::Failed { text: text.into() });
    }
    true
}

fn moves_terminal(request: &Request) -> bool {
    matches!(request, Request::SetTerminalFloating { .. })
        || matches!(request, Request::Ask { ask, .. } if matches!(ask.as_ref(), Ask::SetTerminalFloating { .. }))
}

/// How long a work host just started is given to say hello.
const STARTING: Duration = Duration::from_secs(5);

/// The work host the window works with: where it listens, and how it is
/// started.
#[derive(Debug, Clone)]
pub struct To {
    pub socket: PathBuf,
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Variables set for it, or taken from what it inherits where `None`.
    pub env: Vec<(String, Option<String>)>,
    /// This build, which a host kept has to be of.
    pub build: String,
}

struct Waiter {
    reply: oneshot::Sender<Answer>,
    /// This local ask must be answered even if it is still queued when the socket closes.
    local_bound: bool,
}

/// The asks awaiting answers, including those still queued, by their numbers.
type Waiting = Arc<Mutex<HashMap<u64, Waiter>>>;

/// The window's end of the link, shared by the windows it opens beside it.
#[derive(Clone)]
pub struct Link {
    requests: Sending,
    asked: Arc<AtomicU64>,
    waiting: Waiting,
    epoch: Arc<ConnectionEpoch>,
    daemon: tsumugi_term::Daemon,
    /// The name the environment was last called through the link.
    called: Arc<Mutex<Option<String>>>,
}

impl Link {
    /// Keep a link along `route`, a local work host being reached as
    /// `local` says for the socket it listens at, its terminal host's and
    /// the instance both serve, a remote one keeping the changes it sends
    /// in the journal at `journal`.
    pub fn selected(
        route: Route,
        local: impl FnOnce(PathBuf, &Path, &str) -> To,
        journal: PathBuf,
    ) -> (Link, Events, std::sync::mpsc::Receiver<()>) {
        let Route { scope, toward, .. } = route;
        match toward {
            Ok(Toward::Local {
                host,
                terminal,
                work,
            }) => {
                let to = local(host, &terminal, &work);
                Self::open(to, terminal, scope)
            }
            Ok(Toward::Remote(target)) => {
                remote::open(tsumugi_connect::Remote::new(&target), scope, journal)
            }
            Err(text) => remote::open(Err(text), scope, journal),
        }
    }

    pub fn daemon(&self) -> tsumugi_term::Daemon {
        self.daemon.clone()
    }
    pub fn remote_status(&self) -> Option<RemoteStatus> {
        match &self.requests {
            Sending::Local(_) => None,
            Sending::Remote(sender) => Some(sender.status()),
        }
    }
    pub fn retry_remote(&self) {
        if let Sending::Remote(sender) = &self.requests {
            sender.retry();
        }
    }
    /// Reach the work machine at `address` from now on; nothing for a link
    /// to this computer.
    pub fn move_remote(&self, address: &str) {
        if let Sending::Remote(sender) = &self.requests {
            sender.move_to(address);
        }
    }
    /// The port of this computer's loopback that reaches `port` of the work
    /// machine, for a link to one; none of this computer's reaches its own.
    pub fn forward_port(&self, port: u16) -> Result<u16, String> {
        match &self.requests {
            Sending::Remote(sender) => sender.forward_port(port),
            Sending::Local(_) => Ok(port),
        }
    }
    /// The port of the work machine that `local` of this computer reaches
    /// through a forward; none for a link to this computer.
    pub fn work_port(&self, local: u16) -> Option<u16> {
        match &self.requests {
            Sending::Remote(sender) => sender.work_port(local),
            Sending::Local(_) => None,
        }
    }
    pub fn query_remote(&self, stamp: tsumugi_protocol::MutationStamp) {
        if let Sending::Remote(sender) = &self.requests {
            sender.query(stamp);
        }
    }
    pub fn resolve_remote(
        &self,
        stamp: tsumugi_protocol::MutationStamp,
        checked: bool,
    ) -> impl Future<Output = Result<(), String>> + use<> {
        let sender = match &self.requests {
            Sending::Remote(sender) => Some(sender.clone()),
            Sending::Local(_) => None,
        };
        async move {
            match sender {
                Some(sender) => sender.resolve(stamp, checked).await,
                None => Err("This window uses local execution".into()),
            }
        }
    }
    pub fn remote_draft(
        &self,
        stamp: tsumugi_protocol::MutationStamp,
        forget: bool,
        checked: bool,
    ) -> impl Future<Output = Result<(), String>> + use<> {
        let sender = match &self.requests {
            Sending::Remote(sender) => Some(sender.clone()),
            _ => None,
        };
        async move {
            match sender {
                Some(sender) => sender.draft(stamp, forget, checked).await,
                None => Err("This window uses local execution".into()),
            }
        }
    }
    /// Keep a link to the work host `to`, asked for the environment `scope`,
    /// its terminal host at `terminal`, on a thread of its own: the link,
    /// what the host tells the window, and what is told once the window has
    /// first been sent the work.
    pub fn open(
        to: To,
        terminal: PathBuf,
        scope: Option<String>,
    ) -> (Link, Events, std::sync::mpsc::Receiver<()>) {
        Self::local(Endpoint::Managed(to), terminal, scope)
    }

    /// A preview may reconnect, but must never start or replace a host.
    pub fn observe(socket: PathBuf, terminal: PathBuf, scope: Option<String>) -> (Link, Events) {
        let (link, events, _) = Self::local(Endpoint::Existing(socket), terminal, scope);
        (link, events)
    }

    fn local(
        to: Endpoint,
        terminal: PathBuf,
        scope: Option<String>,
    ) -> (Link, Events, std::sync::mpsc::Receiver<()>) {
        let (requests, asked) = mpsc::unbounded_channel();
        let (told, events) = mpsc::unbounded_channel();
        let (greeted, first) = std::sync::mpsc::channel();
        let waiting = Waiting::default();
        let epoch = Arc::<ConnectionEpoch>::default();
        let keeping = Keep {
            epoch: epoch.clone(),
            to,
            scope,
            asked,
            told,
            waiting: waiting.clone(),
            greeted: Some(greeted),
        };
        let started = std::thread::Builder::new()
            .name("tsumugi work host link".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(keeping.run());
            });
        if let Err(e) = started {
            tracing::warn!(error = %e, "cannot reach the work host");
        }
        let link = Link {
            requests: Sending::Local(requests),
            asked: Arc::default(),
            waiting,
            epoch,
            daemon: tsumugi_term::Daemon::new(terminal),
            called: Arc::default(),
        };
        (link, Events::Local(events), first)
    }

    /// Send `request`, now or once the host answers again.
    pub fn send(&self, request: Request) {
        // A link whose thread is gone has nothing to send through.
        match &self.requests {
            Sending::Local(sender) => {
                let _ = sender.send(Outgoing {
                    request,
                    epoch: None,
                });
            }
            Sending::Remote(sender) => sender.send(request, &self.waiting),
        }
    }

    /// Tell the host the environment is called `name`, unless the link
    /// already told it so.
    pub fn call(&self, name: &str) {
        let mut called = lock(&self.called);
        if called.as_deref() != Some(name) {
            *called = Some(name.into());
            self.send(Request::Call { name: name.into() });
        }
    }

    /// Ask `ask`, now or once the host answers again, and what came of it.
    pub fn ask(&self, ask: Ask) -> impl Future<Output = Answer> + use<> {
        self.ask_with_prompt(ask, None)
    }

    pub fn catch_up_connection(&self) -> Option<tsumugi_core::catch_up::Connection> {
        self.epoch.catch_up()
    }

    pub fn watch_connection(&self) -> watch::Receiver<(u64, Option<bool>)> {
        self.epoch.0.subscribe()
    }

    pub async fn ask_catch_up_on(
        &self,
        epoch: u64,
        operation: tsumugi_core::catch_up::Operation,
    ) -> Answer {
        use tsumugi_core::catch_up::{Connection, Operation};
        if self.catch_up_connection()
            != Some(Connection {
                epoch,
                supported: true,
            })
        {
            return Answer::Failed {
                text: NOT_SENT.into(),
            };
        }
        if matches!(operation, Operation::Acknowledge(_)) && self.writable_epoch() != Some(epoch) {
            return Answer::Failed {
                text: "Changes are unavailable on this connection".into(),
            };
        }
        match tokio::time::timeout(
            Duration::from_secs(35),
            self.ask_through(operation.ask(), None, Some(epoch)),
        )
        .await
        {
            Ok(answer) => answer,
            Err(_) if matches!(operation, Operation::Acknowledge(_)) => Answer::Unconfirmed {
                text: "The work host did not confirm acknowledgment in time".into(),
            },
            Err(_) => Answer::Failed {
                text: "The Catch Up read timed out".into(),
            },
        }
    }

    /// A batch may only keep sending on the connection it began on.
    pub fn writable_epoch(&self) -> Option<u64> {
        if self.remote_status().is_some_and(|status| !status.writable) {
            return None;
        }
        self.epoch.current()
    }

    pub async fn ask_on(&self, epoch: u64, ask: Ask) -> Option<Answer> {
        if self.writable_epoch() != Some(epoch) {
            return None;
        }
        Some(self.ask_through(ask, None, Some(epoch)).await)
    }

    pub fn ask_with_prompt(
        &self,
        ask: Ask,
        prompt: Option<tsumugi_connect::journal::PromptContext>,
    ) -> impl Future<Output = Answer> + use<> {
        self.ask_through(ask, prompt, None)
    }

    fn ask_through(
        &self,
        ask: Ask,
        prompt: Option<tsumugi_connect::journal::PromptContext>,
        epoch: Option<u64>,
    ) -> impl Future<Output = Answer> + use<> {
        let asked = self.asked.fetch_add(1, Ordering::Relaxed) + 1;
        let (answer, answered) = oneshot::channel();
        let local_bound = epoch.is_some() && matches!(&self.requests, Sending::Local(_));
        let admitted = {
            // The socket closes its epoch and removes its waiters under this same lock.
            let mut waiting = lock(&self.waiting);
            if local_bound && self.epoch.current() != epoch {
                false
            } else {
                waiting.insert(
                    asked,
                    Waiter {
                        reply: answer,
                        local_bound,
                    },
                );
                true
            }
        };
        if admitted {
            let request = Request::Ask {
                asked,
                ask: Box::new(ask),
            };
            match &self.requests {
                Sending::Remote(sender) => {
                    sender.send_prompt(request, prompt, epoch, &self.waiting)
                }
                Sending::Local(sender) => {
                    if sender.send(Outgoing { request, epoch }).is_err() {
                        lock(&self.waiting).remove(&asked);
                    }
                }
            }
        }
        async move {
            answered.await.unwrap_or_else(|_| Answer::Failed {
                text: if epoch.is_some() { NOT_SENT } else { GONE }.into(),
            })
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Why an ask answered `answer` is not done, to an ask that is only done or
/// failed; nothing when it is done.
pub fn failure(answer: Answer) -> Option<String> {
    match answer {
        Answer::Done => None,
        answer => Some(refusal(answer)),
    }
}

/// Why `answer`, not the one an ask waited for, is not it: what the host
/// said when it failed, and otherwise the answer itself.
pub fn refusal(answer: Answer) -> String {
    match answer {
        Answer::Failed { text } => text,
        answer => format!("the work host answered {answer:?}"),
    }
}

/// What the link says again to a host it connects to after the first: what
/// the window shows, when the user last typed and what the environment is
/// called, as it last said them.
#[derive(Debug, Default)]
struct Shown {
    watch: Option<Request>,
    typed: Option<Request>,
    call: Option<Request>,
}

impl Shown {
    fn note(&mut self, request: &Request) {
        match request {
            Request::Watch(_) => self.watch = Some(request.clone()),
            Request::Typed { .. } => self.typed = Some(request.clone()),
            Request::Call { .. } => self.call = Some(request.clone()),
            _ => {}
        }
    }

    fn again(&self) -> impl Iterator<Item = &Request> {
        self.watch
            .iter()
            .chain(self.typed.iter())
            .chain(self.call.iter())
    }
}

enum Endpoint {
    Managed(To),
    Existing(PathBuf),
}

/// The link's own thread.
struct Keep {
    to: Endpoint,
    scope: Option<String>,
    asked: mpsc::UnboundedReceiver<Outgoing>,
    epoch: Arc<ConnectionEpoch>,
    told: mpsc::UnboundedSender<Event>,
    waiting: Waiting,
    greeted: Option<std::sync::mpsc::Sender<()>>,
}

impl Keep {
    /// Keep the window linked to the host until the window closes.
    async fn run(mut self) {
        let mut shown = Shown::default();
        while !self.asked.is_closed() {
            let connection = match self.connect().await {
                Ok(connection) => connection,
                Err(text) => {
                    self.tell(Told::Failure { text });
                    tokio::time::sleep(AGAIN).await;
                    continue;
                }
            };
            match self.serve(connection, &mut shown).await {
                Served::Closed => return,
                Served::Gone => tokio::time::sleep(AGAIN).await,
            }
        }
    }

    async fn connect(&self) -> Result<Connection, String> {
        let socket = match &self.to {
            Endpoint::Existing(socket) => socket,
            Endpoint::Managed(to) => {
                ensure(to)
                    .await
                    .map_err(|e| format!("cannot start the work host: {e}"))?;
                &to.socket
            }
        };
        Connection::open_in(socket, self.scope.as_deref())
            .await
            .map_err(|e| format!("cannot reach the work host: {e}"))
    }

    /// Pass what the window asks to the host and what it tells to the
    /// window, until either goes.
    async fn serve(&mut self, connection: Connection, shown: &mut Shown) -> Served {
        let Connection {
            mut events,
            mut requests,
            hello,
            ..
        } = connection;
        let mut catch_up = false;
        let mut terminal_names = false;
        let mut terminal_foreground = false;
        let mut layout_templates = false;
        let mut window_layout = false;
        let mut terminal_floating = false;
        let mut auto_nudge = false;
        let mut dismiss_reply = false;
        let mut tidy_and_end = false;
        let mut in_flight = HashSet::new();
        let greeting = Request::Hello {
            versions: SPOKEN.to_vec(),
        };
        for request in std::iter::once(&greeting).chain(shown.again()) {
            if requests.send(request).await.is_err() {
                return Served::Gone;
            }
        }
        let gone = loop {
            tokio::select! {
                event = events.next() => match event {
                    Ok(Some(event)) => {
                        if let Event::Welcome { version } = event {
                            catch_up = hello.supports_catch_up(version);
                            terminal_names = hello.supports_terminal_names(version);
                            terminal_foreground = hello.supports_terminal_foreground(version);
                            layout_templates = hello.supports_layout_templates(version);
                            window_layout = hello.supports_window_layout(version);
                            terminal_floating = hello.supports_terminal_floating(version);
                            auto_nudge = version >= tsumugi_protocol::AUTO_NUDGE && hello.speaks.contains(&tsumugi_protocol::AUTO_NUDGE);
                            dismiss_reply = hello.supports_reply_wait_dismiss(version);
                            tidy_and_end = hello.supports_tidy_and_end(version);
                        }
                        self.take(event, &mut in_flight, catch_up);
                    },
                    Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                        self.tell(Told::Failure { text: error.to_string() });
                        self.asked.close();
                        break Served::Closed;
                    }
                    _ => break Served::Gone,
                },
                request = self.asked.recv() => match request {
                    // The window greets through the link, which greets
                    // every host it connects to.
                    Some(Outgoing { request: Request::Hello { .. }, .. }) => {}
                    Some(Outgoing { request, epoch }) => {
                        if let Some(bound) = epoch
                            && Some(bound) != self.epoch.current()
                        {
                            if let Request::Ask { asked, .. } = request
                                && let Some(waiting) = lock(&self.waiting).remove(&asked)
                            {
                                let _ = waiting.reply.send(Answer::Failed { text: NOT_SENT.into() });
                            }
                            continue;
                        }
                        if !terminal_names && matches!(request, Request::RenameTerminal { .. }) {
                            let text = "Update the work machine to rename a terminal".into();
                            self.tell(Told::Notice { text });
                            continue;
                        }
                        if refuse_foreground(terminal_foreground, &request, &self.waiting) { continue; }
                        if refuse_layout(layout_templates, window_layout, &request, &self.waiting) { continue; }
                        if !terminal_floating && moves_terminal(&request) {
                            if let Request::Ask { asked, .. } = request
                                && let Some(waiting) = lock(&self.waiting).remove(&asked)
                            {
                                let _ = waiting.reply.send(Answer::Failed { text: "Update the work machine to move a shell".into() });
                            }
                            continue;
                        }
                        if !auto_nudge && let Request::Ask { asked, ask } = &request
                            && matches!(ask.as_ref(), Ask::SetSessionAutoNudge { .. })
                        {
                            if let Some(waiting) = lock(&self.waiting).remove(asked) {
                                let _ = waiting.reply.send(Answer::Failed { text: "Update the work host to use Auto-nudge".into() });
                            }
                            continue;
                        }
                        if !dismiss_reply && let Request::Ask { asked, ask } = &request
                            && matches!(ask.as_ref(), Ask::DismissReplyWait { .. })
                        {
                            if let Some(waiting) = lock(&self.waiting).remove(asked) {
                                let _ = waiting.reply.send(Answer::Failed { text: "Update the work host to dismiss a reply wait".into() });
                            }
                            continue;
                        }
                        if !tidy_and_end && let Request::Ask { asked, ask } = &request
                            && matches!(ask.as_ref(), Ask::TidyBot { end_chat: true, .. })
                        {
                            if let Some(waiting) = lock(&self.waiting).remove(asked) {
                                let _ = waiting.reply.send(Answer::Failed { text: "Update the work host to use Tidy & end".into() });
                            }
                            continue;
                        }
                        shown.note(&request);
                        if let Request::Ask { asked, .. } = &request {
                            in_flight.insert(*asked);
                        }
                        if requests.send(&request).await.is_err() {
                            break Served::Gone;
                        }
                    }
                    None => break Served::Closed,
                },
            }
        };
        let mut waiting = lock(&self.waiting);
        self.epoch.set_connected(None);
        for (asked, waiter) in waiting.extract_if(|asked, waiter| {
            matches!(gone, Served::Closed) || waiter.local_bound || in_flight.contains(asked)
        }) {
            let result = match (waiter.local_bound, in_flight.contains(&asked)) {
                (true, true) => Answer::Unconfirmed {
                    text: "The work host disconnected before confirming the change".into(),
                },
                (true, false) => Answer::Failed {
                    text: NOT_SENT.into(),
                },
                (false, _) => Answer::Failed { text: GONE.into() },
            };
            let _ = waiter.reply.send(result);
        }
        gone
    }

    /// `event`, told by the host: an answer to whoever asked, anything else
    /// to the window.
    fn take(&mut self, event: Event, in_flight: &mut HashSet<u64>, catch_up: bool) {
        match event {
            Event::Answer { asked, answer } => {
                in_flight.remove(&asked);
                if let Some(waiting) = lock(&self.waiting).remove(&asked) {
                    let _ = waiting.reply.send(answer);
                }
            }
            event => {
                let snapshot = matches!(event, Event::Snapshot(_));
                if snapshot {
                    self.epoch.set_connected(Some(catch_up));
                }
                // A window that stopped listening has closed.
                let _ = self.told.send(event);
                if snapshot && let Some(greeted) = self.greeted.take() {
                    let _ = greeted.send(());
                }
            }
        }
    }

    fn tell(&self, told: Told) {
        let _ = self.told.send(Event::Told(told));
    }
}

/// How serving a connection ended.
enum Served {
    /// The host went.
    Gone,
    /// The window closed.
    Closed,
}

/// Make sure a work host of this build answers as `to` says: start one where
/// none does, and replace one of another build, or one this build cannot
/// work with, which ends no session.
async fn ensure(to: &To) -> Result<(), String> {
    let said = hello(&to.socket).await;
    match judge(said.as_ref().map(Option::as_ref), &to.build) {
        WorkHost::Keep => return Ok(()),
        WorkHost::Replace => {
            tsumugi_term::stop_listening(&to.socket, || async { Ok(ask_stop(&to.socket).await?) })
                .await
                .map_err(|e| e.to_string())?;
        }
        WorkHost::Absent => {}
    }
    start(&to.socket, &to.program, &to.args, &to.env).await
}

/// Start `program` with `args` and `env` apart from the window as the work
/// host at `socket`, and wait until it says hello.
async fn start(
    socket: &Path,
    program: &Path,
    args: &[String],
    env: &[(String, Option<String>)],
) -> Result<(), String> {
    tsumugi_term::own_dir(socket).map_err(|e| e.to_string())?;
    tsumugi_term::detached_with(program, args, env).map_err(|e| e.to_string())?;
    let until = tokio::time::Instant::now() + STARTING;
    while tokio::time::Instant::now() < until {
        if let Some(Some(_)) = hello(socket).await {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err(format!(
        "the work host at {} did not start",
        socket.display()
    ))
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tsumugi_protocol::testing::snapshot;
    use tsumugi_protocol::{Hello, Sight, decode, encode};

    use super::*;

    #[test]
    fn terminal_foreground_stays_off_old_connections() {
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::ReadTerminalForeground { id: 1 }),
        };
        let waiting = Waiting::default();
        assert!(refuse_foreground(false, &request, &waiting));
        assert!(!refuse_foreground(true, &request, &waiting));
        assert!(!refuse_foreground(false, &Request::Snapshot, &waiting));
    }

    #[test]
    fn layout_replies_need_window_layout_even_if_templates_are_supported() {
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::LayoutResult {
                call: 7,
                result: Ok(()),
            }),
        };
        let waiting = Waiting::default();
        assert!(refuse_layout(true, false, &request, &waiting));
        assert!(!refuse_layout(false, true, &request, &waiting));
    }

    #[test]
    fn layout_requests_stop_before_an_old_connection() {
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::DeleteLayoutTemplate { id: "x".into() }),
        };
        let waiting = Waiting::default();
        assert!(refuse_layout(false, true, &request, &waiting));
        assert!(!refuse_layout(true, false, &request, &waiting));
        assert!(!refuse_layout(false, false, &Request::Snapshot, &waiting));
    }

    const BUILD: &str = "0.0.0 (test)";

    #[test]
    fn an_ask_done_has_no_failure_and_any_other_answer_says_why() {
        assert_eq!(failure(Answer::Done), None);
        assert_eq!(
            failure(Answer::Failed {
                text: "no room".into()
            }),
            Some("no room".to_string())
        );
        let odd = Answer::LoginStanding {
            standing: tsumugi_model::profile::LoginStanding::LoggedIn,
        };
        assert_eq!(
            failure(odd.clone()),
            Some(format!("the work host answered {odd:?}"))
        );
        assert_eq!(
            refusal(odd.clone()),
            format!("the work host answered {odd:?}")
        );
    }

    #[tokio::test]
    async fn tidy_and_end_is_refused_before_it_reaches_an_old_local_host() {
        use tsumugi_protocol::LESSONS;

        let dir = short_dir();
        let socket = dir.path().join("h.sock");
        let listener = tsumugi_sys::local::Listener::bind(&socket).unwrap();
        let (link, mut events, _) = Link::open(to(&socket), dir.path().join("felis.sock"), None);
        let mut old = Accepted::with_versions(&listener, &[LESSONS]).await;
        assert!(matches!(old.asked().await, Request::Hello { .. }));
        old.tell(&Event::Welcome { version: LESSONS }).await;
        old.tell(&snapshot().into()).await;
        told(&mut events).await;
        told(&mut events).await;
        let answer = tokio::time::timeout(
            Duration::from_secs(2),
            link.ask(Ask::TidyBot {
                id: "b".into(),
                end_chat: true,
            }),
        )
        .await
        .unwrap();
        assert!(matches!(answer, Answer::Failed { text } if text.contains("Tidy & end")));
        link.send(Request::RenameTerminal { id: 9, name: None });
        assert!(
            matches!(told(&mut events).await, Event::Told(Told::Notice { text }) if text.contains("Update the work machine"))
        );
        let answer = tokio::time::timeout(
            Duration::from_secs(2),
            link.ask(Ask::SetTerminalFloating {
                id: 1,
                floating: true,
            }),
        )
        .await
        .unwrap();
        assert!(
            matches!(answer, Answer::Failed { text } if text.contains("Update the work machine"))
        );
        let answer = tokio::time::timeout(
            Duration::from_secs(2),
            link.ask(Ask::DismissReplyWait {
                session: "s".into(),
            }),
        )
        .await
        .unwrap();
        assert!(matches!(answer, Answer::Failed { text } if text.contains("reply wait")));
    }

    #[tokio::test]
    async fn catch_up_reads_only_on_the_supported_connection_it_started_on() {
        use tsumugi_core::catch_up::Operation;
        use tsumugi_protocol::TASK_OVERLAPS;

        let dir = short_dir();
        let socket = dir.path().join("h.sock");
        let listener = tsumugi_sys::local::Listener::bind(&socket).unwrap();
        let (link, mut events, _) = Link::open(to(&socket), dir.path().join("felis.sock"), None);
        let mut old = Accepted::with_versions(&listener, &[TASK_OVERLAPS]).await;
        assert!(matches!(old.asked().await, Request::Hello { .. }));
        old.tell(&Event::Welcome {
            version: TASK_OVERLAPS,
        })
        .await;
        old.tell(&snapshot().into()).await;
        told(&mut events).await;
        told(&mut events).await;
        let old_connection = link.catch_up_connection().unwrap();
        assert!(!old_connection.supported);
        assert!(matches!(
            link.ask_catch_up_on(old_connection.epoch, Operation::Read)
                .await,
            Answer::Failed { .. }
        ));
        drop(old);

        let mut current = Accepted::from(&listener).await;
        assert!(matches!(current.asked().await, Request::Hello { .. }));
        current
            .tell(&Event::Welcome {
                version: TASK_OVERLAPS,
            })
            .await;
        current.tell(&snapshot().into()).await;
        told(&mut events).await;
        told(&mut events).await;
        let connection = link.catch_up_connection().unwrap();
        assert!(connection.supported);
        assert_ne!(connection.epoch, old_connection.epoch);
        assert!(matches!(
            link.ask_catch_up_on(old_connection.epoch, Operation::Read)
                .await,
            Answer::Failed { .. }
        ));

        let read = link.ask_catch_up_on(connection.epoch, Operation::Read);
        let host = async {
            let Request::Ask { asked, ask } = current.asked().await else {
                panic!("expected a read")
            };
            assert_eq!(*ask, Ask::ReadCatchUp);
            current
                .tell(&Event::Answer {
                    asked,
                    answer: Answer::Failed {
                        text: "read reached this connection".into(),
                    },
                })
                .await;
        };
        let (result, ()) = tokio::join!(read, host);
        assert_eq!(
            result,
            Answer::Failed {
                text: "read reached this connection".into()
            }
        );
    }

    /// A folder for a socket, whose path has to be short.
    fn short_dir() -> tempfile::TempDir {
        let dir = tempfile::Builder::new()
            .prefix("tsumugi-")
            .tempdir_in(tsumugi_sys::local::temp_dir())
            .unwrap();
        tsumugi_sys::fs::set_mode(dir.path(), 0o700).unwrap();
        dir
    }

    fn to(socket: &Path) -> To {
        To {
            socket: socket.into(),
            // Never started: a host of this build always answers.
            program: "/usr/bin/false".into(),
            args: Vec::new(),
            env: Vec::new(),
            build: BUILD.into(),
        }
    }

    /// One connection to a host that says hello as this build, the requests
    /// it is sent read as they come.
    struct Accepted {
        first: Option<String>,
        lines: tokio::io::Lines<BufReader<tokio::io::ReadHalf<tsumugi_sys::local::Stream>>>,
        write: tokio::io::WriteHalf<tsumugi_sys::local::Stream>,
    }

    impl Accepted {
        /// The next connection that is not a look at the hello alone.
        async fn from(listener: &tsumugi_sys::local::Listener) -> Self {
            Self::with_versions(listener, SPOKEN).await
        }

        async fn with_versions(
            listener: &tsumugi_sys::local::Listener,
            versions: &[tsumugi_protocol::Version],
        ) -> Self {
            loop {
                let stream = listener.accept().await.unwrap();
                let (read, mut write) = tokio::io::split(stream);
                let hello = Hello {
                    speaks: versions.to_vec(),
                    build: BUILD.into(),
                    endpoint: None,
                    terminal: None,
                    mutation_epoch: None,
                };
                if write.write_all(encode(&hello).as_bytes()).await.is_err() {
                    continue;
                }
                let mut lines = BufReader::new(read).lines();
                // A look at the hello hangs up without asking anything.
                let Ok(Ok(Some(first))) =
                    tokio::time::timeout(Duration::from_secs(5), lines.next_line()).await
                else {
                    continue;
                };
                return Self {
                    first: Some(first),
                    lines,
                    write,
                };
            }
        }

        /// The environment the window asked for first, granted.
        async fn environment(&mut self) -> String {
            let first = self.first.take().expect("nothing was asked");
            let asked: serde_json::Value = serde_json::from_str(&first).unwrap();
            assert_eq!(asked["op"], "environment", "asked {first} first");
            let id = asked["id"].as_str().unwrap().to_string();
            let granted = serde_json::json!({"environment": id, "epoch": 1});
            self.write
                .write_all(format!("{granted}\n").as_bytes())
                .await
                .unwrap();
            id
        }

        async fn asked(&mut self) -> Request {
            if let Some(first) = self.first.take() {
                return decode(first).unwrap();
            }
            let line = tokio::time::timeout(Duration::from_secs(5), self.lines.next_line())
                .await
                .expect("nothing was asked")
                .unwrap()
                .expect("the window hung up");
            decode(line).unwrap()
        }

        async fn tell(&mut self, event: &Event) {
            self.write
                .write_all(encode(event).as_bytes())
                .await
                .unwrap();
        }
    }

    fn watch(session: &str) -> Request {
        Request::Watch(Box::new(Sight {
            session: Some(session.into()),
            ..Default::default()
        }))
    }

    async fn told(events: &mut Events) -> Event {
        tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .expect("nothing was told")
            .unwrap()
    }

    #[tokio::test]
    async fn dropping_the_last_link_stops_retries_when_the_host_is_unreachable() {
        let dir = short_dir();
        let blocked = dir.path().join("file");
        std::fs::write(&blocked, "").unwrap();
        let (link, mut events, _) = Link::open(
            to(&blocked.join("h.sock")),
            dir.path().join("felis.sock"),
            None,
        );
        assert!(matches!(
            told(&mut events).await,
            Event::Told(Told::Failure { .. })
        ));
        drop(link);
        assert!(
            tokio::time::timeout(Duration::from_secs(2), events.recv())
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn unreadable_work_or_answers_end_the_link_but_future_events_are_skipped() {
        for kind in ["snapshot", "patch", "answer"] {
            let dir = short_dir();
            let socket = dir.path().join("h.sock");
            let listener = tsumugi_sys::local::Listener::bind(&socket).unwrap();
            let (_link, mut events, _first) =
                Link::open(to(&socket), dir.path().join("felis.sock"), None);
            let mut host = Accepted::from(&listener).await;
            host.write
                .write_all(b"{\"type\":\"future\"}\n")
                .await
                .unwrap();
            host.tell(&Event::Pong).await;
            assert_eq!(told(&mut events).await, Event::Pong);
            let line = serde_json::json!({"type":kind, "seq":"bad", "asked":"bad"});
            host.write
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
            assert!(
                matches!(told(&mut events).await, Event::Told(Told::Failure { text }) if text.contains("incompatible"))
            );
            assert!(
                tokio::time::timeout(Duration::from_secs(2), events.recv())
                    .await
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[tokio::test]
    async fn the_window_greets_the_host_and_is_told_it_was_sent_the_work() {
        let dir = short_dir();
        let socket = dir.path().join("h.sock");
        let listener = tsumugi_sys::local::Listener::bind(&socket).unwrap();
        let (link, mut events, first) =
            Link::open(to(&socket), dir.path().join("felis.sock"), None);
        let mut host = Accepted::from(&listener).await;
        assert!(matches!(host.asked().await, Request::Hello { .. }));
        // The window's own greeting is the link's to say.
        link.send(Request::Hello {
            versions: SPOKEN.to_vec(),
        });
        link.send(Request::Snapshot);
        assert_eq!(host.asked().await, Request::Snapshot);
        host.tell(&Event::from(snapshot())).await;
        assert_eq!(told(&mut events).await, Event::from(snapshot()));
        first
            .recv_timeout(Duration::from_secs(5))
            .expect("not told of the first snapshot");
    }

    #[tokio::test]
    async fn links_to_two_environments_each_ask_their_own_hosts_for_their_own_environment() {
        let dir = short_dir();
        let (a, b) = (dir.path().join("a.sock"), dir.path().join("b.sock"));
        let (listener_a, listener_b) = (
            tsumugi_sys::local::Listener::bind(&a).unwrap(),
            tsumugi_sys::local::Listener::bind(&b).unwrap(),
        );
        let (link_a, _events_a, _) = Link::open(
            to(&a),
            dir.path().join("a-felis.sock"),
            Some("scope-a".into()),
        );
        let (link_b, _events_b, _) = Link::open(
            to(&b),
            dir.path().join("b-felis.sock"),
            Some("scope-b".into()),
        );
        let mut host_a = Accepted::from(&listener_a).await;
        let mut host_b = Accepted::from(&listener_b).await;
        assert_eq!(host_a.environment().await, "scope-a");
        assert_eq!(host_b.environment().await, "scope-b");
        assert!(matches!(host_a.asked().await, Request::Hello { .. }));
        assert!(matches!(host_b.asked().await, Request::Hello { .. }));
        assert_eq!(link_a.daemon().socket(), dir.path().join("a-felis.sock"));
        assert_eq!(link_b.daemon().socket(), dir.path().join("b-felis.sock"));
    }

    #[tokio::test]
    async fn one_environment_s_host_going_leaves_the_other_s_link_answering() {
        let dir = short_dir();
        let (a, b) = (dir.path().join("a.sock"), dir.path().join("b.sock"));
        let (listener_a, listener_b) = (
            tsumugi_sys::local::Listener::bind(&a).unwrap(),
            tsumugi_sys::local::Listener::bind(&b).unwrap(),
        );
        let (link_a, _events_a, _) = Link::open(to(&a), dir.path().join("a-felis.sock"), None);
        let (link_b, _events_b, _) = Link::open(to(&b), dir.path().join("b-felis.sock"), None);
        let mut host_a = Accepted::from(&listener_a).await;
        let mut host_b = Accepted::from(&listener_b).await;
        host_a.asked().await;
        host_b.asked().await;
        let lost = link_a.ask(Ask::TerminalHost);
        assert!(matches!(host_a.asked().await, Request::Ask { .. }));
        drop(host_a);
        drop(listener_a);
        assert_eq!(lost.await, Answer::Failed { text: GONE.into() });
        let answered = link_b.ask(Ask::TerminalHost);
        let Request::Ask { asked, .. } = host_b.asked().await else {
            panic!("not asked");
        };
        host_b
            .tell(&Event::Answer {
                asked,
                answer: Answer::Done,
            })
            .await;
        assert_eq!(answered.await, Answer::Done);
    }

    #[tokio::test]
    async fn bulk_issues_asks_distinguish_a_lost_answer_and_do_not_cross_into_a_reconnect() {
        let dir = short_dir();
        let socket = dir.path().join("h.sock");
        let listener = tsumugi_sys::local::Listener::bind(&socket).unwrap();
        let (link, mut events, _) = Link::open(to(&socket), dir.path().join("felis.sock"), None);
        let mut host = Accepted::from(&listener).await;
        host.asked().await;
        assert!(link.writable_epoch().is_none());
        host.tell(&Event::from(snapshot())).await;
        told(&mut events).await;
        let epoch = link.writable_epoch().unwrap();
        let change = || Ask::DoneLocalIssue {
            id: "stable".into(),
        };
        let mut answer = std::pin::pin!(link.ask_on(epoch, change()));
        tokio::select! {
            answer = &mut answer => panic!("answered before reaching the host: {answer:?}"),
            request = host.asked() => assert!(matches!(request, Request::Ask { ask, .. } if *ask == change())),
        }
        drop(host);
        assert!(matches!(answer.await, Some(Answer::Unconfirmed { .. })));
        assert_eq!(link.ask_on(epoch, change()).await, None);

        let mut reconnected = Accepted::from(&listener).await;
        assert!(matches!(reconnected.asked().await, Request::Hello { .. }));
        reconnected.tell(&Event::from(snapshot())).await;
        told(&mut events).await;
        assert_ne!(link.writable_epoch(), Some(epoch));
        assert_eq!(link.ask_on(epoch, change()).await, None);
        assert_eq!(
            link.ask_through(change(), None, Some(epoch)).await,
            Answer::Failed {
                text: NOT_SENT.into()
            }
        );
        link.send(Request::Snapshot);
        assert_eq!(reconnected.asked().await, Request::Snapshot);
    }

    #[tokio::test]
    async fn bulk_issues_queued_asks_are_refused_while_the_host_is_down_and_never_replayed() {
        let dir = short_dir();
        let socket = dir.path().join("h.sock");
        let listener = tsumugi_sys::local::Listener::bind(&socket).unwrap();
        let (link, mut events, _) = Link::open(to(&socket), dir.path().join("felis.sock"), None);
        let mut host = Accepted::from(&listener).await;
        host.asked().await;
        host.tell(&Event::from(snapshot())).await;
        told(&mut events).await;
        let epoch = link.writable_epoch().unwrap();

        // Hold the outgoing requests between admission and the socket writer.
        let (sender, mut queued) = mpsc::unbounded_channel();
        let mut delayed = link.clone();
        delayed.requests = Sending::Local(sender);
        let bound = delayed.ask_through(
            Ask::DoneLocalIssue {
                id: "stable".into(),
            },
            None,
            Some(epoch),
        );
        let unsent = queued.try_recv().unwrap();
        let ordinary = delayed.ask(Ask::TerminalHost);
        let ordinary_request = queued.try_recv().unwrap();
        drop(host);

        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), bound)
                .await
                .unwrap(),
            Answer::Failed {
                text: NOT_SENT.into()
            }
        );
        assert!(link.writable_epoch().is_none());
        let late = link.ask_through(Ask::DoneLocalIssue { id: "late".into() }, None, Some(epoch));
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), late)
                .await
                .unwrap(),
            Answer::Failed {
                text: NOT_SENT.into()
            }
        );
        let Sending::Local(outgoing) = &link.requests else {
            unreachable!()
        };
        outgoing
            .send(unsent)
            .unwrap_or_else(|_| panic!("the link closed"));
        outgoing
            .send(ordinary_request)
            .unwrap_or_else(|_| panic!("the link closed"));

        let mut reconnected = Accepted::from(&listener).await;
        assert!(matches!(reconnected.asked().await, Request::Hello { .. }));
        reconnected.tell(&Event::from(snapshot())).await;
        let Request::Ask { asked, ask } = reconnected.asked().await else {
            panic!("the ordinary ask was lost");
        };
        assert_eq!(*ask, Ask::TerminalHost);
        reconnected
            .tell(&Event::Answer {
                asked,
                answer: Answer::Done,
            })
            .await;
        assert_eq!(ordinary.await, Answer::Done);
    }

    #[tokio::test]
    async fn a_host_replaced_is_greeted_and_told_again_what_the_window_shows() {
        let dir = short_dir();
        let socket = dir.path().join("h.sock");
        let listener = tsumugi_sys::local::Listener::bind(&socket).unwrap();
        let (link, mut events, _) = Link::open(to(&socket), dir.path().join("felis.sock"), None);
        let mut host = Accepted::from(&listener).await;
        host.asked().await;
        link.send(watch("a"));
        link.send(watch("b"));
        link.send(Request::ReadAgain);
        for _ in 0..3 {
            host.asked().await;
        }
        drop(host);
        let mut again = Accepted::from(&listener).await;
        assert!(matches!(again.asked().await, Request::Hello { .. }));
        assert_eq!(again.asked().await, watch("b"));
        let snapshot = Event::from(snapshot());
        again.tell(&snapshot).await;
        assert_eq!(told(&mut events).await, snapshot);
    }

    #[tokio::test]
    async fn a_host_replaced_is_told_again_the_name_the_window_last_called_its_environment() {
        let dir = short_dir();
        let socket = dir.path().join("h.sock");
        let listener = tsumugi_sys::local::Listener::bind(&socket).unwrap();
        let (link, _events, _) = Link::open(to(&socket), dir.path().join("felis.sock"), None);
        let mut host = Accepted::from(&listener).await;
        host.asked().await;
        let call = |name: &str| Request::Call { name: name.into() };
        link.send(call("Work"));
        link.send(call("Work box"));
        for _ in 0..2 {
            host.asked().await;
        }
        drop(host);
        let mut again = Accepted::from(&listener).await;
        assert!(matches!(again.asked().await, Request::Hello { .. }));
        assert_eq!(again.asked().await, call("Work box"));
    }

    #[tokio::test]
    async fn an_ask_is_answered_by_its_number_and_one_in_flight_fails_when_the_host_goes() {
        let dir = short_dir();
        let socket = dir.path().join("h.sock");
        let listener = tsumugi_sys::local::Listener::bind(&socket).unwrap();
        let (link, _events, _) = Link::open(to(&socket), dir.path().join("felis.sock"), None);
        let mut host = Accepted::from(&listener).await;
        host.asked().await;
        let answered = link.ask(Ask::TerminalHost);
        let Request::Ask { asked, .. } = host.asked().await else {
            panic!("not asked");
        };
        host.tell(&Event::Answer {
            asked,
            answer: Answer::Done,
        })
        .await;
        assert_eq!(answered.await, Answer::Done);
        let unanswered = link.ask(Ask::TerminalHost);
        assert!(matches!(host.asked().await, Request::Ask { .. }));
        drop(host);
        assert_eq!(unanswered.await, Answer::Failed { text: GONE.into() });
    }
}
