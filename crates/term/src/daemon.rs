//! The felis daemon sessions run in: serving it, and the one-shot asks
//! made of it, each over a connection of its own.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use felis_client_core::{AttachIntent, ConnectError, Connection, Offer, connect};
use felis_daemon::SessionPool;
use felis_daemon::serve::DaemonCaps;
use felis_protocol::MessageKind;
use felis_protocol::messages::{
    ConnToClientMsg, Correlation, GridMsg, RegionSource, RegionToClientMsg, RegionToDaemonMsg,
    RequestedDims, SpawnArgs, StopMode,
};
use felis_transport::local::{ReadHalf, WriteHalf};
use felis_transport::{Delivery, Endpoint, Incoming};

use crate::input::Event as _;
use crate::screen::{Overrides, screen_of_lines};
use crate::{Input, Palette, Screen};

enum Sending {
    Message(felis_protocol::messages::InputMsg),
    Pause(Duration),
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("terminal input is disabled for this connection")]
    InputDisabled,
    #[error("{0}")]
    Connect(#[from] ConnectError),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("cannot find {0} to start")]
    NotFound(String),
    #[error("the daemon at {0} did not start")]
    NotStarted(PathBuf),
    #[error("the daemon at {0} is forwarded; manage it on its host")]
    Forwarded(PathBuf),
    #[error("{0} is not a folder of yours alone, as a host's socket needs")]
    OpenFolder(PathBuf),
    #[error("{0}")]
    Protocol(String),
    #[error("startup preparation was refused and terminal {session:032x} was stopped: {reason}")]
    PreparationAborted { session: u128, reason: String },
    #[error("the daemon, process {0}, did not stop")]
    NotStopped(u32),
    #[error("{0} never reaches a program")]
    Unsent(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A session as the daemon lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: u128,
    pub tags: Vec<String>,
    /// The terminal title its program set.
    pub title: Option<String>,
    /// Its program has exited; the daemon lets the session go shortly.
    pub exited: bool,
    /// What its program last reported of itself, by OSC 7501.
    pub status: Option<Status>,
    /// When it was made, in the order the daemon made sessions.
    pub sequence: u64,
}

/// A program's report of how it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// `working`, `blocked`, `done`, `idle` or `error`; any other is unknown.
    pub state: String,
    /// What a `blocked` program waits on: `permission`, `question`, `auth`.
    pub kind: Option<String>,
    pub msg: Option<String>,
}

/// What to start a session with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spawn {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Set over tsumugi's own environment, which the program inherits.
    pub env: Vec<(String, String)>,
    pub tags: Vec<String>,
    pub cols: u16,
    pub rows: u16,
}

/// The daemon listening at a socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Daemon {
    socket: PathBuf,
    pub(crate) forwarded: bool,
    pub(crate) startup_lease: Option<PathBuf>,
    pub(crate) input: Option<crate::InputPermission>,
}

/// The id as the daemon takes it in a request.
pub(crate) fn hex(id: u128) -> String {
    format!("{id:032x}")
}

impl Daemon {
    pub fn new(socket: impl Into<PathBuf>) -> Self {
        Self {
            socket: socket.into(),
            forwarded: false,
            startup_lease: None,
            input: None,
        }
    }

    /// A terminal endpoint reached through a transport on this machine.
    /// Its identity and generation must be verified by the transport's owner.
    /// Local process discovery and daemon lifecycle operations are refused.
    pub fn forwarded(socket: impl Into<PathBuf>) -> Self {
        Self {
            socket: socket.into(),
            forwarded: true,
            startup_lease: None,
            input: None,
        }
    }

    fn require_local(&self) -> Result<()> {
        if self.forwarded {
            Err(Error::Forwarded(self.socket.clone()))
        } else {
            Ok(())
        }
    }

    pub fn with_input(mut self, permission: crate::InputPermission) -> Self {
        self.input = Some(permission);
        self
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Serve sessions at `socket` until the process ends, telling `running`
    /// every `every` how many of them have a program still running.
    pub async fn serve(
        socket: &Path,
        every: Duration,
        mut running: impl FnMut(usize) + Send + 'static,
    ) -> Result<()> {
        own_dir(socket)?;
        let pool = Arc::new(tokio::sync::Mutex::new(SessionPool::new()));
        // felis tells no one of a session starting, so the pool is counted
        // on a timer rather than on its changes.
        let counted = Arc::clone(&pool);
        // Cancelling the server must also drop the counter's share of the pool.
        let mut counting = tokio::task::JoinSet::new();
        counting.spawn(async move {
            let mut tick = tokio::time::interval(every);
            loop {
                tick.tick().await;
                let handles = counted.lock().await.live_handles();
                running(handles.iter().filter(|h| !h.meta_snapshot().exited).count());
            }
        });
        let served = felis_daemon::serve_unix(
            Endpoint::from(tsumugi_sys::local::address(socket)),
            DaemonCaps::default(),
            pool,
        )
        .await;
        served.map_err(|e| Error::Protocol(e.to_string()))
    }

    /// Make sure a daemon answers, starting `program` with `args` apart
    /// from tsumugi when none does.
    pub async fn start(&self, program: &Path, args: &[String]) -> Result<()> {
        self.require_local()?;
        if self.ops().await.is_ok() {
            return Ok(());
        }
        own_dir(&self.socket)?;
        detached(program, args)?;
        for _ in 0..100 {
            if self.ops().await.is_ok() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(Error::NotStarted(self.socket.clone()))
    }

    /// The local daemon's process, whatever it answers, if any does.
    /// A forwarded endpoint never identifies its transport as that process.
    pub fn pid(&self) -> Option<u32> {
        if self.forwarded {
            None
        } else {
            listening(&self.socket)
        }
    }

    /// What tells the local daemon running now from any before or after it,
    /// if one runs; none for a forwarded endpoint, as for [`Daemon::pid`].
    pub fn generation(&self) -> Option<String> {
        if self.forwarded {
            None
        } else {
            tsumugi_sys::local::server_generation(&self.socket)
        }
    }

    /// Stop the daemon, ending every session it holds, and wait until its
    /// process is gone; whether one was listening to stop.
    pub async fn stop(&self) -> Result<bool> {
        self.stop_with_handshake_timeout(ASK_STOP).await
    }

    /// Like [`Self::stop`], with a limit on the initial handshake alone.
    pub async fn stop_with_handshake_timeout(&self, handshake: Duration) -> Result<bool> {
        self.require_local()?;
        // A daemon from before felis could be asked to stop, or one too busy
        // to answer, is signalled instead. One that answers is given the time
        // it takes its sessions down in: signalled meanwhile, it would end
        // without killing a program that ignores the hangup, and leave it
        // running with no daemon to stop it.
        stop_listening_within(&self.socket, TAKING_DOWN, || async {
            let mut ops = tokio::time::timeout(handshake, self.ops())
                .await
                .map_err(|_| Error::Protocol("the daemon did not answer".into()))??;
            ops.daemon_stop(StopMode::Force).await?;
            Ok(())
        })
        .await
    }

    /// Whether the daemon has been told to stop and is taking its sessions
    /// down: what ends meanwhile, it ends, and the program did not.
    pub async fn draining(&self) -> Result<bool> {
        Ok(self.ops().await?.daemon_status().await?.draining)
    }

    /// Stop the daemon if one listens, then start `program` with `args` as
    /// [`Daemon::start`] does.
    pub async fn restart(&self, program: &Path, args: &[String]) -> Result<()> {
        self.stop().await?;
        self.start(program, args).await
    }

    async fn connect(&self, offer: Offer) -> Result<Connection<ReadHalf, WriteHalf>> {
        Ok(connect(
            Endpoint::from(tsumugi_sys::local::address(&self.socket)),
            offer,
        )
        .await?)
    }

    async fn ops(&self) -> Result<Connection<ReadHalf, WriteHalf>> {
        self.connect(Offer::ops()).await
    }

    pub(crate) async fn window(&self) -> Result<Connection<ReadHalf, WriteHalf>> {
        self.connect(Offer::window(false)).await
    }

    /// A window sent the screen only as it asks for frames.
    pub(crate) async fn paced_window(&self) -> Result<Connection<ReadHalf, WriteHalf>> {
        self.connect(Offer::window(true)).await
    }

    /// Felis samples the process group when it builds its roster.
    pub async fn foreground(&self, id: u128) -> Result<Option<String>> {
        Ok(self
            .ops()
            .await?
            .list_sessions()
            .await?
            .into_iter()
            .find(|row| row.id == id && !row.exited)
            .and_then(|row| row.foreground))
    }

    /// Every session the daemon holds, oldest first.
    pub async fn sessions(&self) -> Result<Vec<Session>> {
        let mut listed = self.ops().await?.list_sessions().await?;
        listed.sort_by_key(|s| s.sequence);
        Ok(listed
            .into_iter()
            .map(|s| Session {
                id: s.id,
                tags: s.tags,
                title: s.title,
                exited: s.exited,
                status: s
                    .program_status
                    .into_iter()
                    .find(|r| r.id.is_empty())
                    .map(|r| Status {
                        state: r.state,
                        kind: r.kind,
                        msg: r.msg,
                    }),
                sequence: s.sequence.get(),
            })
            .collect())
    }

    /// Start a session, returning its id.
    pub async fn spawn(&self, spawn: Spawn) -> Result<u128> {
        Ok(self.ops().await?.spawn_session(spawn_args(spawn)).await?.id)
    }

    /// End a session, hanging up its program.
    pub async fn end(&self, id: u128) -> Result<()> {
        self.ops().await?.destroy_session(hex(id)).await?;
        Ok(())
    }

    /// Change a session's tags.
    pub async fn tag(&self, id: u128, add: Vec<String>, remove: Vec<String>) -> Result<()> {
        self.ops().await?.set_tags(hex(id), add, remove).await?;
        Ok(())
    }

    /// Everything a session keeps, from its oldest line scrolled off to
    /// the bottom of its screen, in its colours, as `cols` columns wide.
    pub async fn everything(&self, id: u128, cols: u16, palette: &Palette) -> Result<Screen> {
        self.everything_in(id, cols, palette, &Overrides::default())
            .await
    }

    /// [`Daemon::everything`], with the colours its program set over
    /// `palette`.
    pub(crate) async fn everything_in(
        &self,
        id: u128,
        cols: u16,
        palette: &Palette,
        overrides: &Overrides,
    ) -> Result<Screen> {
        let rows = self.kept_styled(id).await?;
        // Thousands of lines take tens of milliseconds, which the caller's
        // thread, the window's, has not to spare.
        let (palette, overrides) = (palette.clone(), overrides.clone());
        tokio::task::spawn_blocking(move || {
            screen_of_lines(rows.join("\n").as_bytes(), cols, &palette, &overrides)
        })
        .await
        .map_err(|e| Error::Io(std::io::Error::other(e)))
    }

    /// The text on a session's screen, a line a row.
    pub async fn visible(&self, id: u128) -> Result<Vec<String>> {
        self.rows(id, RegionSource::Visible, false).await
    }

    /// The text on a session's screen, a line a row, with the styles it is
    /// drawn in as escape sequences.
    pub async fn visible_styled(&self, id: u128) -> Result<Vec<String>> {
        self.rows(id, RegionSource::Visible, true).await
    }

    /// The text a session keeps, from its oldest line scrolled off to the
    /// bottom of its screen, a line a row.
    pub async fn kept(&self, id: u128) -> Result<Vec<String>> {
        self.rows(id, RegionSource::Scrollback, false).await
    }

    /// The same rows as [`Daemon::kept`], with styles as escape sequences.
    pub async fn kept_styled(&self, id: u128) -> Result<Vec<String>> {
        self.rows(id, RegionSource::Scrollback, true).await
    }

    /// Send `bytes` to a session's program as typed keys, with no pane
    /// attached, returning once the session has taken them.
    pub async fn press(&self, id: u128, bytes: &[u8]) -> Result<()> {
        use felis_protocol::messages::InputMsg;
        self.send_input(id, &[Sending::Message(InputMsg::KeyBytes(bytes.to_vec()))])
            .await
    }

    /// Send `input` to a session's program in order, each key as the
    /// program's modes ask, with no pane attached, returning once the
    /// session has taken it all; nothing is sent when a key never reaches a
    /// program.
    pub async fn input(&self, id: u128, input: &[Input]) -> Result<()> {
        use felis_protocol::messages::InputMsg;
        let msgs = input
            .iter()
            .map(|i| match i {
                Input::Text(text) => Ok(Sending::Message(InputMsg::KeyBytes(
                    text.as_bytes().to_vec(),
                ))),
                Input::Paste(text) => {
                    Ok(Sending::Message(InputMsg::Paste(text.as_bytes().to_vec())))
                }
                Input::Key(key) => key
                    .event()
                    .map(|key| Sending::Message(InputMsg::Key(key)))
                    .ok_or_else(|| Error::Unsent(key.key.clone())),
                Input::Pause(wait) => Ok(Sending::Pause(*wait)),
            })
            .collect::<Result<Vec<_>>>()?;
        self.send_input(id, &msgs).await
    }

    async fn send_input(&self, id: u128, msgs: &[Sending]) -> Result<()> {
        tokio::time::timeout(Duration::from_secs(30), self.send_input_inner(id, msgs))
            .await
            .map_err(|_| Error::Protocol("terminal input confirmation timed out".into()))?
    }

    async fn send_input_inner(&self, id: u128, msgs: &[Sending]) -> Result<()> {
        let ticket = match &self.input {
            Some(permission) => Some(permission.ticket().ok_or(Error::InputDisabled)?),
            None => None,
        };
        let lease = crate::input::lease(&self.socket, id);
        let _held = lease.lock().await;
        use felis_protocol::messages::SessionToDaemonMsg;
        let mut conn = self.ops().await?;
        conn.attach(id, AttachIntent::Deliberate).await?;
        // Input sent before the attach's burst is read can be dropped when
        // the daemon finds the connection's outbox full.
        rehydrated(&mut conn).await?;
        for msg in msgs {
            if let Some(ticket) = ticket
                && !self.input.as_ref().unwrap().allows(ticket)
            {
                return Err(Error::InputDisabled);
            }
            match msg {
                Sending::Message(msg) => conn.writer.send_unflushed(msg).await.map_err(proto)?,
                Sending::Pause(wait) => {
                    conn.input_fence().await?;
                    tokio::time::sleep(*wait).await;
                }
            }
        }
        conn.input_fence().await?;
        conn.writer
            .send(&SessionToDaemonMsg::Detach)
            .await
            .map_err(proto)?;
        Ok(())
    }

    /// Plain text with continuations stitched by the daemon.
    pub async fn region(&self, id: u128, source: RegionSource) -> Result<String> {
        self.region_with_styles(id, source, false).await
    }

    /// A joined region, optionally retaining its colour and decoration.
    pub async fn region_with_styles(
        &self,
        id: u128,
        source: RegionSource,
        ansi: bool,
    ) -> Result<String> {
        let request = RegionToDaemonMsg::Request { source, ansi };
        self.capture(id, request)
            .await?
            .pop()
            .ok_or_else(|| Error::Protocol("missing region reply".into()))
    }

    async fn rows(&self, id: u128, source: RegionSource, ansi: bool) -> Result<Vec<String>> {
        self.capture(
            id,
            RegionToDaemonMsg::Rows {
                source,
                ansi,
                max_rows: None,
            },
        )
        .await
    }

    async fn capture(&self, id: u128, request: RegionToDaemonMsg) -> Result<Vec<String>> {
        let mut conn = self.ops().await?;
        conn.attach(id, AttachIntent::Deliberate).await?;
        rehydrated(&mut conn).await?;
        // One answer goes by the number of its request, a run of rows by its
        // stream: the daemon ends a connection that mixes them up.
        if matches!(request, RegionToDaemonMsg::Request { .. }) {
            let number = conn.driver.issue_request().map_err(proto)?;
            conn.writer
                .send_correlated(&request, Correlation::request(number))
                .await
                .map_err(proto)?;
        } else {
            conn.open_stream(&request).await?;
        }
        let mut rows = Vec::new();
        loop {
            let Some(frame) = conn.next_frame().await? else {
                return Err(Error::Protocol("the daemon hung up".into()));
            };
            match conn.driver.classify(&frame).map_err(proto)? {
                Incoming::Control(ConnToClientMsg::End { .. }) => return Ok(rows),
                Incoming::Control(ConnToClientMsg::Error { detail, .. }) => {
                    return Err(Error::Protocol(detail));
                }
                Incoming::Payload(p) if p.kind == MessageKind::Region => {
                    if let Delivery::Deliver(d) =
                        conn.driver.decode::<RegionToClientMsg>(&p).map_err(proto)?
                    {
                        match d.msg {
                            RegionToClientMsg::Row { text, ansi, .. } => {
                                rows.push(ansi.unwrap_or(text))
                            }
                            RegionToClientMsg::Reply { data, .. } => {
                                return Ok(vec![String::from_utf8_lossy(&data).into_owned()]);
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// What starts a session as the daemon takes it.
pub(crate) fn spawn_args(spawn: Spawn) -> SpawnArgs {
    SpawnArgs {
        command: spawn.program,
        args: spawn.args,
        cwd: spawn.cwd.to_string_lossy().into_owned(),
        env: spawn.env,
        dims: Some(RequestedDims {
            rows: u32::from(spawn.rows.max(1)),
            cols: u32::from(spawn.cols.max(1)),
            pixel_w: 0,
            pixel_h: 0,
        }),
        env_base: felis_client_core::env_base::capture(),
        tags: spawn.tags,
    }
}

/// Start `program` with `args` apart from this process: in a session of its
/// own, and a child of the system rather than of tsumugi, so neither closing
/// tsumugi nor ending its process tree, as a tool stopping it does, ends the
/// program.
pub fn detached(program: &Path, args: &[String]) -> std::io::Result<()> {
    detached_with(program, args, &[])
}

/// [`detached`], with the variables `env` sets, or takes away where `None`.
#[cfg(unix)]
pub fn detached_with(
    program: &Path,
    args: &[String],
    env: &[(String, Option<String>)],
) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    // The shell leads a new session, starts the program in the background
    // and exits, leaving the program to the system.
    let mut shell = std::process::Command::new("/bin/sh");
    shell
        .arg("-c")
        .arg(r#""$0" "$@" </dev/null >/dev/null 2>&1 &"#)
        .arg(program)
        .args(args);
    with_env(&mut shell, env);
    // SAFETY: setsid(2) only changes the forked child's own session and is
    // safe to call between fork and exec.
    unsafe {
        shell.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let status = shell.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "cannot start {}",
            program.display()
        )))
    }
}

fn with_env(command: &mut std::process::Command, env: &[(String, Option<String>)]) {
    for (name, value) in env {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
}

/// The process listening at `socket`, whatever it answers, if any does.
pub fn listening(socket: &Path) -> Option<u32> {
    tsumugi_sys::local::server_pid(socket)
}

/// Stop the process listening at `socket` and wait until it is gone, asking
/// it with `ask` first and signalling it when that fails or it does not end;
/// whether one was listening to stop.
pub async fn stop_listening<F>(socket: &Path, ask: impl FnOnce() -> F) -> Result<bool>
where
    F: std::future::Future<Output = Result<()>>,
{
    stop_listening_within(socket, ASK_STOP, ask).await
}

/// [`stop_listening`], giving `ask` up to `within` to be answered.
async fn stop_listening_within<F>(
    socket: &Path,
    within: Duration,
    ask: impl FnOnce() -> F,
) -> Result<bool>
where
    F: std::future::Future<Output = Result<()>>,
{
    let Some(pid) = listening(socket) else {
        return Ok(false);
    };
    let asked = tokio::time::timeout(within, ask()).await;
    if matches!(asked, Ok(Ok(()))) && gone(pid, STOPPING).await {
        return Ok(true);
    }
    for signal in [tsumugi_sys::process::terminate, tsumugi_sys::process::kill] {
        signal(pid);
        if gone(pid, STOPPING).await {
            return Ok(true);
        }
    }
    Err(Error::NotStopped(pid))
}

/// How long a daemon is given to take the request to stop.
const ASK_STOP: Duration = Duration::from_secs(2);

/// How long a terminal host that took the request to stop is given to take
/// its sessions down and answer. felis hangs up on each session's program
/// in turn and kills one still running two seconds later, so a few programs
/// that ignore the hangup take this long.
const TAKING_DOWN: Duration = Duration::from_secs(15);

/// How long a daemon asked or signalled to stop is given to end.
const STOPPING: Duration = Duration::from_secs(3);

/// Start `program` with `args` apart from this process, with no console of
/// its own and in a process group of its own, so neither closing tsumugi nor
/// a Ctrl-C sent to its console ends the program.
#[cfg(windows)]
pub fn detached_with(
    program: &Path,
    args: &[String],
    env: &[(String, Option<String>)],
) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    let mut command = std::process::Command::new(program);
    with_env(&mut command, env);
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(drop)
}

/// Make the folder `socket` is in, for the files kept beside it; the pipe
/// itself is in no folder, and felis gives it an access list of this user
/// alone.
#[cfg(windows)]
pub fn own_dir(socket: &Path) -> Result<()> {
    if let Some(dir) = socket.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    Ok(())
}

/// Whether process `pid` ends within `within`.
async fn gone(pid: u32, within: Duration) -> bool {
    let until = tokio::time::Instant::now() + within;
    loop {
        if !tsumugi_sys::process::alive(pid) {
            return true;
        }
        if tokio::time::Instant::now() >= until {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Make the folder `socket` is in, open to no one else, as tsumugi's hosts
/// listen only in such a folder; one already there has to be so.
#[cfg(unix)]
pub fn own_dir(socket: &Path) -> Result<()> {
    use tsumugi_sys::fs::{DirBuilderExt, MetadataExt};
    let Some(dir) = socket.parent().filter(|d| !d.as_os_str().is_empty()) else {
        return Ok(());
    };
    if let Some(above) = dir.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(above)?;
    }
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        // The umask may have taken more than the others' bits away.
        Ok(()) => tsumugi_sys::fs::set_mode(dir, 0o700)?,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    // An existing folder is the user's to open or close: tightening it would
    // hide whatever set it loose, and a shared one such as /tmp cannot be.
    let meta = std::fs::metadata(dir)?;
    let me = tsumugi_sys::euid();
    if !meta.is_dir() || meta.uid() != me || meta.mode() & 0o777 != 0o700 {
        return Err(Error::OpenFolder(dir.to_path_buf()));
    }
    Ok(())
}

fn proto(e: impl std::fmt::Display) -> Error {
    Error::Protocol(e.to_string())
}

/// Read past the burst an attach ships with the session's modes, to the
/// frame that says it is done.
async fn rehydrated(conn: &mut Connection<ReadHalf, WriteHalf>) -> Result<()> {
    loop {
        let Some(frame) = conn.next_frame().await? else {
            return Err(Error::Protocol("the daemon hung up".into()));
        };
        let Incoming::Payload(p) = conn.driver.classify(&frame).map_err(proto)? else {
            continue;
        };
        if p.kind == MessageKind::Grid
            && let Delivery::Deliver(d) = conn.driver.decode::<GridMsg>(&p).map_err(proto)?
            && d.msg == GridMsg::RehydrateEnd
        {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_program_started_apart_is_the_system_s_child_in_a_session_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("ids");
        let started = dir.path().join("started");
        let executable = std::env::current_exe().unwrap();
        detached(Path::new("/bin/sh"), &[
            "-c".into(),
            "TSUMUGI_TEST_DETACHED_OUTPUT=\"$1\" TSUMUGI_TEST_DETACHED_STARTED=\"$3\" exec \"$2\" --exact daemon::tests::detached_identity_fixture --ignored --nocapture".into(),
            "tsumugi-detached-test".into(),
            out.to_string_lossy().into_owned(),
            executable.to_string_lossy().into_owned(),
            started.to_string_lossy().into_owned(),
        ]).unwrap();
        // The shell that started it has ended by now, so the program has been
        // given its lasting parent.
        std::fs::write(&started, "").unwrap();
        for _ in 0..200 {
            if let Ok(text) = std::fs::read_to_string(&out)
                && !text.trim().is_empty()
            {
                let ids: Vec<u32> = text
                    .split_whitespace()
                    .map(|id| id.parse().unwrap())
                    .collect();
                let (parent, session) = (ids[0], ids[1]);
                // The system is init, or the nearest ancestor that is a child
                // subreaper, such as a systemd user manager, which takes
                // orphans in init's place. Such a reaper is always an ancestor
                // of this process, which started the program.
                assert!(
                    parent == 1 || ancestors(std::process::id()).contains(&parent),
                    "its parent is the system: {text}"
                );
                assert_ne!(parent, std::process::id(), "not a child of this process");
                // SAFETY: getsid(0) only queries the current process.
                let ours = unsafe { libc::getsid(0) } as u32;
                assert_ne!(session, ours, "a session of its own: {text}");
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the program never ran");
    }

    /// The processes above `pid` in the tree, nearest first, as `ps` reports
    /// them (/proc is not there on macOS).
    #[cfg(unix)]
    fn ancestors(pid: u32) -> Vec<u32> {
        let mut found = Vec::new();
        let mut at = pid;
        while at > 1 {
            let out = std::process::Command::new("ps")
                .args(["-o", "ppid=", "-p", &at.to_string()])
                .output()
                .unwrap();
            let parent: u32 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
            found.push(parent);
            at = parent;
        }
        found
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "subprocess fixture reads only its own process identity"]
    fn detached_identity_fixture() {
        // Told once the shell that started this has ended, or not at all when
        // the test that would tell has failed.
        let started = std::env::var_os("TSUMUGI_TEST_DETACHED_STARTED").unwrap();
        for _ in 0..200 {
            if Path::new(&started).exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: these calls only query the current process and have no preconditions.
        let (parent, session, process) =
            unsafe { (libc::getppid(), libc::getsid(0), libc::getpid()) };
        // Moved into place, so the test never reads part of it.
        let out = std::env::var_os("TSUMUGI_TEST_DETACHED_OUTPUT").unwrap();
        let whole = Path::new(&out).with_extension("whole");
        std::fs::write(&whole, format!("{parent} {session} {process}\n")).unwrap();
        std::fs::rename(whole, out).unwrap();
    }

    fn mode(dir: &Path) -> u32 {
        use tsumugi_sys::fs::PermissionsExt;
        std::fs::metadata(dir).unwrap().permissions().mode() & 0o777
    }

    fn with_mode(dir: &Path, mode: u32) {
        tsumugi_sys::fs::set_mode(dir, mode).unwrap();
    }

    #[test]
    fn a_folder_made_for_the_socket_is_open_to_no_one_else() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("state").join("felis");
        own_dir(&dir.join("daemon.sock")).unwrap();
        assert_eq!(mode(&dir), 0o700);
    }

    #[test]
    #[cfg_attr(windows, ignore = "checks Unix folder modes")]
    fn a_folder_of_the_user_s_own_is_taken_as_it_is_or_refused_but_never_changed() {
        let tmp = tempfile::tempdir().unwrap();
        with_mode(tmp.path(), 0o700);
        own_dir(&tmp.path().join("daemon.sock")).unwrap();
        with_mode(tmp.path(), 0o755);
        let refused = own_dir(&tmp.path().join("daemon.sock")).unwrap_err();
        assert!(matches!(refused, Error::OpenFolder(_)), "{refused}");
        assert_eq!(mode(tmp.path()), 0o755);
    }

    #[test]
    #[cfg_attr(windows, ignore = "checks Unix folder modes")]
    fn a_shared_folder_such_as_tmp_is_refused_and_left_alone() {
        let before = mode(Path::new("/tmp/"));
        let refused = own_dir(Path::new("/tmp/tsumugi-daemon.sock")).unwrap_err();
        assert!(matches!(refused, Error::OpenFolder(_)), "{refused}");
        assert_eq!(mode(Path::new("/tmp/")), before);
    }
}
