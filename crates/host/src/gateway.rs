//! The gateway that lets paired clients reach this instance's hosts over the
//! network, and the private socket its operator manages it through.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tsumugi_net::{
    Admin, AdminAnswer, Fingerprint, Gateway, GatewayFiles, Hosts, HostsNow, Identity,
    PAIRING_PERIOD, Pairing, PeerFile, Waiting, ask_gateway,
};

/// The port a gateway listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 47130;
const MAX_ADMIN_LINE: u64 = 4096;

/// A gateway serving its listeners and its admin socket.
pub struct Running {
    pub server: Fingerprint,
    pub listening: Vec<std::net::SocketAddr>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
    admin: PathBuf,
    _lock: std::fs::File,
    announcing: Arc<AtomicBool>,
}

impl Running {
    /// Tells the operator, when asked, whether it announces itself now.
    pub fn announcing(&self, announcing: bool) {
        self.announcing.store(announcing, Ordering::Relaxed);
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.tasks.iter().for_each(|task| task.abort());
        let _ = std::fs::remove_file(&self.admin);
    }
}

/// Starts a gateway with the files in `files`, listening on `listen`.
pub async fn start(
    files: &GatewayFiles,
    listen: &[std::net::SocketAddr],
    hosts: Arc<dyn Hosts>,
) -> std::io::Result<Running> {
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(files.admin.with_extension("lock"))?;
    lock.try_lock().map_err(std::io::Error::other)?;
    match ask_gateway(&files.admin, &Admin::Status).await {
        Ok(_) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrInUse,
                "gateway already running",
            ));
        }
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) => {}
        Err(error) => return Err(error),
    }
    let identity = Identity::load_or_create(&files.key).map_err(std::io::Error::other)?;
    let peers = Arc::new(PeerFile::open(&files.peers).map_err(std::io::Error::other)?);
    let pairing = Arc::new(Pairing::new(identity.fingerprint(), peers.clone()));
    let gateway = Gateway::new(
        &identity,
        peers.clone(),
        pairing.clone(),
        hosts,
        Some(files.android_apk.clone()),
    )
    .map_err(std::io::Error::other)?;
    let mut listeners = Vec::new();
    let mut listening = Vec::new();
    for address in listen {
        let listener = TcpListener::bind(address).await?;
        listening.push(listener.local_addr()?);
        listeners.push(listener);
    }
    let admin = crate::work_host::bind_private(&files.admin)?;
    let mut tasks = Vec::new();
    for listener in listeners {
        let gateway = gateway.clone();
        tasks.push(tokio::spawn(async move {
            let _ = gateway.listen(listener).await;
        }));
    }
    let announcing = Arc::new(AtomicBool::new(false));
    let served = Arc::new(Served {
        server: identity.fingerprint(),
        listening: listening.clone(),
        pairing,
        peers,
        gateway,
        announcing: announcing.clone(),
    });
    tasks.push(tokio::spawn(async move {
        while let Ok(stream) = admin.accept().await {
            let served = served.clone();
            tokio::spawn(async move {
                let _ = served.answer(stream).await;
            });
        }
    }));
    Ok(Running {
        server: identity.fingerprint(),
        listening,
        tasks,
        admin: files.admin.clone(),
        _lock: lock,
        announcing,
    })
}

/// How often the gateway looks whether the instance's hosts run.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_secs(2);

/// Start the instance's work host, which starts its terminal host, whenever
/// none runs, so that paired clients find them after the machine starts.
/// One already running is left as it is whatever its build: the windows on
/// this machine replace it as they need, and it outlives the gateway.
async fn keep_hosts_up() {
    use crate::work_host::{serve_args, socket, standing, start, tsumugi_program};
    loop {
        if standing(&socket()).await == tsumugi_protocol::WorkHost::Absent
            && let Err(e) = start(&socket(), &tsumugi_program(), &serve_args()).await
        {
            tracing::warn!(error = %e, "cannot start the work host");
        }
        tokio::time::sleep(LOOK_AGAIN).await;
    }
}

/// The hosts of this instance, found through their discovery files.
/// Says once, until they are found again, that they are not: a paired client
/// cut off right after its handshake learns no more than that.
#[derive(Default)]
struct Discovered {
    missing: AtomicBool,
}

impl Hosts for Discovered {
    fn current(&self) -> Result<HostsNow, String> {
        let info = match crate::remote::info() {
            Ok(info) => {
                if self.missing.swap(false, Ordering::Relaxed) {
                    tracing::info!("paired clients reach the hosts again");
                }
                info
            }
            Err(error) => {
                if !self.missing.swap(true, Ordering::Relaxed) {
                    tracing::warn!(%error, "paired clients cannot reach the hosts");
                }
                return Err(error.to_string());
            }
        };
        Ok(HostsNow {
            info: serde_json::to_vec(&info).map_err(|error| error.to_string())?,
            work: info.work.socket,
            terminal: info.terminal.socket,
        })
    }
}

/// Runs the commands that serve and manage the paired gateway.
pub fn cli(operation: crate::cli::RemoteCommand) -> i32 {
    use crate::cli::RemoteCommand;
    let dir = crate::remote::root();
    let done = (|| -> std::io::Result<i32> {
        if !matches!(operation, RemoteCommand::Tailcat { .. }) {
            tsumugi_sys::fs::private_dir(&dir)?;
        }
        let files = GatewayFiles::in_dir(&dir);
        use crate::cli::block_on;
        match operation {
            RemoteCommand::Gateway { listen, advertise } => {
                block_on(serve(&files, listen, advertise))?
            }
            RemoteCommand::Tailcat { pair } => block_on(tailcat(&files, pair))?,
            RemoteCommand::Pair => block_on(pair(&files))?,
            RemoteCommand::Devices => devices(&files),
            RemoteCommand::Revoke(prefix) => block_on(revoke(&files, &prefix))?,
            RemoteCommand::PublishApk { apk, build_tools } => {
                publish_apk(&files.android_apk, &apk, &build_tools)?;
                Ok(0)
            }
            _ => unreachable!("not a gateway command"),
        }
    })();
    done.unwrap_or_else(|error| crate::cli::failed(error, 1))
}

fn publish_apk(publication: &Path, apk: &Path, tools: &Path) -> io::Result<()> {
    // Verify a private snapshot so a concurrent build cannot replace the
    // bytes between reading the metadata, checking the signer and publishing.
    let dir = tempfile::tempdir_in(publication.parent().expect("gateway directory"))?;
    let staged = dir.path().join("update.apk");
    let mut input = std::fs::File::open(apk)?.take(tsumugi_net::MAX_ANDROID_APK_SIZE + 1);
    let mut output = std::fs::File::create(&staged)?;
    let size = io::copy(&mut input, &mut output)?;
    drop(output);
    if size > tsumugi_net::MAX_ANDROID_APK_SIZE {
        return Err(io::Error::other("Android update is too large"));
    }
    let badging = build_tool(
        Command::new(tools.join("aapt2"))
            .args(["dump", "badging"])
            .arg(&staged),
        "aapt2",
    )?;
    let version_code = apk_version_code(&badging)?;
    build_tool(
        Command::new(tools.join("apksigner"))
            .arg("verify")
            .arg(&staged),
        "apksigner",
    )?;
    let offer = tsumugi_net::publish_apk(publication, version_code, std::fs::File::open(&staged)?)?;
    println!(
        "Published Android version {} ({} bytes)",
        offer.version_code, offer.size
    );
    Ok(())
}

fn build_tool(command: &mut Command, name: &str) -> io::Result<String> {
    tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Other);
    let output = command
        .output()
        .map_err(|err| io::Error::other(format!("cannot run {name}: {err}")))?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "{name} failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim(),
        )));
    }
    String::from_utf8(output.stdout).map_err(io::Error::other)
}

fn apk_version_code(badging: &str) -> io::Result<u32> {
    const APP: &str = "io.github.aikawa9376.tsumugi.android";
    let package = badging
        .lines()
        .find_map(|line| line.strip_prefix("package: "))
        .ok_or_else(|| io::Error::other("APK has no package information"))?;
    let attribute = |name: &str| {
        package
            .strip_prefix(name)
            .or_else(|| {
                package
                    .split_once(&format!(" {name}"))
                    .map(|(_, value)| value)
            })
            .and_then(|value| value.split_once('\'').map(|(value, _)| value))
    };
    if attribute("name='") != Some(APP)
        || attribute("split='").is_some_and(|split| !split.is_empty())
    {
        return Err(io::Error::other(
            "expected a standalone Tsumugi Android APK",
        ));
    }
    attribute("versionCode='")
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| io::Error::other("APK has no valid Android version code"))
}

async fn serve(
    files: &GatewayFiles,
    listen: Option<String>,
    advertise: bool,
) -> std::io::Result<i32> {
    let addresses: Vec<std::net::SocketAddr> = match listen {
        Some(address) => vec![address.parse().map_err(std::io::Error::other)?],
        // Every interface: a client is let in only with a paired key, so a
        // narrower bind would buy little and break on a changed address.
        None => vec![(std::net::Ipv6Addr::UNSPECIFIED, DEFAULT_PORT).into()],
    };
    let running = match start(files, &addresses, Arc::new(Discovered::default())).await {
        Err(error) if listen_was_default(&addresses) => {
            let fallback = [(std::net::Ipv4Addr::UNSPECIFIED, DEFAULT_PORT).into()];
            start(files, &fallback, Arc::new(Discovered::default()))
                .await
                .map_err(|_| error)?
        }
        running => running?,
    };
    let listening: Vec<String> = running.listening.iter().map(ToString::to_string).collect();
    tracing::info!(
        server = %running.server,
        listening = %listening.join(", "),
        "gateway listening"
    );
    // Kept for as long as the gateway serves; dropping it withdraws it.
    let _announced = if advertise {
        let name = format!("Tsumugi on {}", tsumugi_net::host_name());
        match tsumugi_net::advertise(&name, running.server, &running.listening) {
            Ok(announced) => {
                running.announcing(true);
                tokio::spawn(watch_announcing());
                Some(announced)
            }
            Err(error) => {
                tracing::warn!(%error, "cannot announce the gateway on the local network");
                None
            }
        }
    } else {
        None
    };
    keep_hosts_up().await;
    Ok(0)
}

/// How often a gateway that cannot reach the local network tries again.
const ANNOUNCING_RETRY: Duration = Duration::from_secs(60);

/// Tells the operator when the announcement cannot leave this machine, and
/// again once it can.
async fn watch_announcing() {
    let mut was = None;
    loop {
        let now = tokio::task::spawn_blocking(tsumugi_net::can_multicast)
            .await
            .unwrap_or_else(|error| Err(std::io::Error::other(error)));
        match announcing(was, &now) {
            Some(Announcing::Failing(error)) => tracing::warn!(
                %error,
                hint = LOCAL_NETWORK_HINT,
                "the gateway cannot announce itself on the local network"
            ),
            Some(Announcing::Again) => {
                tracing::info!("the gateway announces itself on the local network now")
            }
            None => {}
        }
        if now.is_ok() {
            return;
        }
        was = Some(false);
        tokio::time::sleep(ANNOUNCING_RETRY).await;
    }
}

/// What a user does to let the gateway reach the local network.
const LOCAL_NETWORK_HINT: &str = if cfg!(target_os = "macos") {
    "allow Tsumugi to find devices on local networks in System Settings > Privacy & Security > Local Network"
} else {
    ""
};

/// What the operator is told when announcing changed.
enum Announcing<'a> {
    Failing(&'a std::io::Error),
    Again,
}

/// What to tell the operator when the announcement could last leave this
/// machine as `was` says and now does as `now` says.
fn announcing(was: Option<bool>, now: &std::io::Result<()>) -> Option<Announcing<'_>> {
    match (was, now) {
        (Some(false), Err(_)) | (Some(true) | None, Ok(())) => None,
        (_, Err(error)) => Some(Announcing::Failing(error)),
        (Some(false), Ok(())) => Some(Announcing::Again),
    }
}

fn listen_was_default(addresses: &[std::net::SocketAddr]) -> bool {
    addresses == [(std::net::Ipv6Addr::UNSPECIFIED, DEFAULT_PORT).into()]
}

fn short(fingerprint: &Fingerprint) -> String {
    fingerprint.to_string()[..16].to_string()
}

// Only an address reported by this instance's private admin socket may be
// forwarded; wildcard listeners are reached through their loopback address.
fn tailcat_target(listening: &[String]) -> std::io::Result<std::net::SocketAddr> {
    listening
        .iter()
        .filter_map(|s| s.parse::<std::net::SocketAddr>().ok())
        .find(|a| a.port() != 0)
        .map(|mut a| {
            if a.ip().is_unspecified() {
                a.set_ip(if a.is_ipv4() {
                    std::net::Ipv4Addr::LOCALHOST.into()
                } else {
                    std::net::Ipv6Addr::LOCALHOST.into()
                });
            }
            a
        })
        .ok_or_else(|| std::io::Error::other("the gateway reported no usable TCP listener"))
}

struct Child(std::process::Child);
impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(unix)]
fn tailcat_shutdown() -> std::io::Result<impl std::future::Future<Output = i32>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => 130,
            _ = terminate.recv() => 143,
        }
    })
}

#[cfg(not(unix))]
fn tailcat_shutdown() -> std::io::Result<impl std::future::Future<Output = i32>> {
    Ok(async {
        let _ = tokio::signal::ctrl_c().await;
        130
    })
}

async fn tailcat_gateway_status(
    admin: &Path,
    service_managed: bool,
) -> io::Result<Option<(Fingerprint, Vec<String>)>> {
    let mut waiting = false;
    loop {
        match ask_gateway(admin, &Admin::Status).await {
            Ok(AdminAnswer::Status {
                server, listening, ..
            }) => return Ok(Some((server, listening))),
            Ok(_) => return Err(io::Error::other("unexpected gateway status")),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
            {
                if !service_managed {
                    return Ok(None);
                }
            }
            Err(error) => return Err(error),
        }
        if !waiting {
            eprintln!("Waiting for the gateway service.");
            waiting = true;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

struct TailcatAddress(PathBuf);

impl TailcatAddress {
    fn prepare(path: PathBuf) -> io::Result<Self> {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut options = std::fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.write(true).create_new(true).open(&path)?;
        Ok(Self(path))
    }
}

impl Drop for TailcatAddress {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn tailcat(files: &GatewayFiles, pair_requested: bool) -> std::io::Result<i32> {
    use std::io::IsTerminal;
    use std::process::{Command, Stdio};
    let shutdown = tailcat_shutdown()?;
    tokio::pin!(shutdown);
    tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Other);
    let mut version_command = tokio::process::Command::new("tailcat");
    version_command.arg("version").kill_on_drop(true);
    let version = tokio::select! {
        code = &mut shutdown => return Ok(code),
        result = version_command.output() => result,
    }.map_err(|e| {
        std::io::Error::other(format!("cannot run tailcat ({e}); install Tailcat v0.8.0 from https://github.com/tailscale/tailcat/releases/tag/v0.8.0 and put it on PATH"))
    })?;
    if !version.status.success()
        || !String::from_utf8_lossy(&version.stdout)
            .trim()
            .trim_start_matches('v')
            .eq("0.8.0")
    {
        return Err(std::io::Error::other(
            "Tailcat v0.8.0 is required; install it from https://github.com/tailscale/tailcat/releases/tag/v0.8.0",
        ));
    }
    tsumugi_sys::fs::private_dir(
        files
            .key
            .parent()
            .ok_or_else(|| std::io::Error::other("missing gateway directory"))?,
    )?;
    let _tailcat_lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(files.key.with_file_name("tailcat.lock"))?;
    _tailcat_lock
        .try_lock()
        .map_err(|_| std::io::Error::other("Tailcat is already running for this instance"))?;
    let address_path = files.key.with_file_name("tailcat.addr");
    let mut address = TailcatAddress::prepare(address_path.clone())?;
    let key = files.key.with_file_name("tailcat.private.json");
    if !key.exists() {
        eprintln!("Creating a persistent Tailcat address; choosing a relay may take a moment.");
        tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Other);
        let mut genkey = tokio::process::Command::new("tailcat");
        genkey
            .arg("genkey")
            .arg(format!("--key={}", key.display()))
            .arg("--fixed-region")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .kill_on_drop(true);
        let status = tokio::select! {
            code = &mut shutdown => return Ok(code),
            result = genkey.status() => result?,
        };
        if !status.success() {
            return Err(std::io::Error::other("Tailcat could not create its key"));
        }
    }
    let service_managed = crate::service::gateway_installed()?;
    let mut pair_requested = pair_requested;
    loop {
        let status = tokio::select! {
            code = &mut shutdown => return Ok(code),
            status = tailcat_gateway_status(&files.admin, service_managed) => status?,
        };
        let mut owned = None;
        let mut announcement = None;
        let (server, listening) = if let Some(status) = status {
            status
        } else {
            let addresses = [(std::net::Ipv4Addr::UNSPECIFIED, DEFAULT_PORT).into()];
            let running = start(files, &addresses, Arc::new(Discovered::default())).await?;
            let name = format!("Tsumugi on {}", tsumugi_net::host_name());
            match tsumugi_net::advertise(&name, running.server, &running.listening) {
                Ok(a) => {
                    running.announcing(true);
                    announcement = Some(a);
                }
                Err(e) => eprintln!("Cannot announce the gateway on the local network: {e}"),
            }
            let listening = running.listening.iter().map(ToString::to_string).collect();
            let server = running.server;
            owned = Some(running);
            (server, listening)
        };
        let target = tailcat_target(&listening)?;
        let mapping = format!("{DEFAULT_PORT}:{target}");
        let mut command = Command::new("tailcat");
        // Tailcat also prints the secret to stderr, which services append to a log.
        if io::stderr().is_terminal() {
            command.arg("serve").arg("--qr");
        } else {
            command.arg("serve").stderr(Stdio::null());
        }
        let tunnel = Child(
            command
                .env("TAILCAT_ADDR_FILE", &address.0)
                .arg(format!("--key={}", key.display()))
                .arg(mapping)
                .stdin(Stdio::null())
                .spawn()?,
        );
        let pairing = if std::mem::take(&mut pair_requested) {
            Some(Child(
                Command::new(std::env::current_exe()?)
                    .args(["remote", "pair", "--instance", &crate::paths::instance()])
                    .spawn()?,
            ))
        } else {
            None
        };
        let hosts = owned.as_ref().map(|_| tokio::spawn(keep_hosts_up()));
        let result =
            monitor_tailcat(files, tunnel, pairing, server, listening, &mut shutdown).await;
        drop(address);
        if let Some(task) = hosts {
            task.abort();
        }
        drop((announcement, owned));
        if let Some(code) = result? {
            return Ok(code);
        }
        if !service_managed {
            return Err(io::Error::other(
                "the selected gateway stopped or changed; Tailcat has been stopped",
            ));
        }
        address = TailcatAddress::prepare(address_path.clone())?;
    }
}

async fn close_pairing(files: &GatewayFiles) {
    let _ = tokio::time::timeout(
        Duration::from_secs(1),
        ask_gateway(&files.admin, &Admin::Close),
    )
    .await;
}

async fn monitor_tailcat(
    files: &GatewayFiles,
    mut tunnel: Child,
    mut pairing: Option<Child>,
    server: Fingerprint,
    listening: Vec<String>,
    shutdown: impl std::future::Future<Output = i32>,
) -> io::Result<Option<i32>> {
    tokio::pin!(shutdown);
    let result = async {
        loop {
            if let Some(status) = tunnel.0.try_wait()? {
                break if status.success() { Ok(Some(0)) } else {
                    Err(std::io::Error::other(format!("Tailcat exited with {status}")))
                };
            }
            if let Some(child) = &mut pairing && let Some(status) = child.0.try_wait()? {
                if !status.success() {
                    close_pairing(files).await;
                    eprintln!("Pairing ended without success; run `tsumugi remote pair` to try again.");
                }
                pairing = None;
            }
            tokio::select! {
                code = &mut shutdown => break Ok(Some(code)),
                _ = tokio::time::sleep(Duration::from_millis(200)) => {},
            }
            if !matches!(tokio::time::timeout(Duration::from_secs(1), ask_gateway(&files.admin, &Admin::Status)).await,
                Ok(Ok(AdminAnswer::Status { server: current, listening: ref addresses, .. }))
                    if current == server && addresses == &listening)
            {
                break Ok(None);
            }
        }
    }.await;
    drop(tunnel);
    if pairing.is_some() {
        drop(pairing);
        close_pairing(files).await;
    }
    result
}

async fn pair(files: &GatewayFiles) -> std::io::Result<i32> {
    let not_running = |error: std::io::Error| {
        std::io::Error::other(format!(
            "cannot reach the gateway ({error}); start it with `tsumugi remote gateway`"
        ))
    };
    ask_gateway(
        &files.admin,
        &Admin::Open {
            seconds: PAIRING_PERIOD.as_secs(),
        },
    )
    .await
    .map_err(not_running)?;
    if let AdminAnswer::Status {
        server, listening, ..
    } = ask_gateway(&files.admin, &Admin::Status).await?
    {
        println!("This work machine is {}", short(&server));
        println!("Listening on {}", listening.join(", "));
    }
    println!("Waiting for a pairing request; press Ctrl-C to stop.");
    let result = loop {
        let waiting = match ask_gateway(&files.admin, &Admin::Requests).await? {
            AdminAnswer::Requests(waiting) => waiting,
            AdminAnswer::Failed(text) => break Err(std::io::Error::other(text)),
            _ => break Err(std::io::Error::other("unexpected answer")),
        };
        let Some(request) = waiting.into_iter().next() else {
            if !matches!(
                ask_gateway(&files.admin, &Admin::Status).await?,
                AdminAnswer::Status { open: true, .. }
            ) {
                break Err(std::io::Error::other(
                    "pairing closed before a request came",
                ));
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            continue;
        };
        println!(
            "Request from \"{}\" ({})",
            request.name,
            short(&request.client)
        );
        print!("Type the code shown on that machine, or press Enter to refuse: ");
        std::io::Write::flush(&mut std::io::stdout())?;
        let typed = tokio::task::spawn_blocking(|| {
            let mut line = String::new();
            std::io::stdin()
                .read_line(&mut line)
                .map(|read| (read > 0).then_some(line))
        })
        .await
        .map_err(std::io::Error::other)??;
        let Some(typed) = typed else {
            ask_gateway(&files.admin, &Admin::Reject { id: request.id }).await?;
            break Err(std::io::Error::other(
                "the input closed before a code was typed",
            ));
        };
        let typed = typed.trim();
        if typed.is_empty() {
            ask_gateway(&files.admin, &Admin::Reject { id: request.id }).await?;
            println!("Refused.");
            continue;
        }
        let approve = Admin::Approve {
            id: request.id,
            code: typed.to_string(),
        };
        match ask_gateway(&files.admin, &approve).await? {
            AdminAnswer::Paired(client) => {
                println!("Paired \"{}\" ({})", request.name, short(&client));
                break Ok(0);
            }
            AdminAnswer::Failed(text) => println!("Not paired: {text}"),
            _ => println!("Not paired."),
        }
    };
    let _ = ask_gateway(&files.admin, &Admin::Close).await;
    result
}

fn devices(files: &GatewayFiles) -> std::io::Result<i32> {
    let peers = PeerFile::open(&files.peers)
        .map_err(std::io::Error::other)?
        .list();
    if peers.is_empty() {
        println!("No client is paired with this work machine");
    }
    for paired in peers {
        println!("{}  {}", paired.fingerprint, paired.name);
    }
    Ok(0)
}

async fn revoke(files: &GatewayFiles, prefix: &str) -> std::io::Result<i32> {
    if prefix.len() < 8 {
        return Err(std::io::Error::other(
            "name at least the first 8 characters of the fingerprint",
        ));
    }
    let peers = PeerFile::open(&files.peers).map_err(std::io::Error::other)?;
    let matching: Vec<_> = peers
        .list()
        .into_iter()
        .filter(|paired| paired.fingerprint.to_string().starts_with(prefix))
        .collect();
    let [paired] = matching.as_slice() else {
        return Err(std::io::Error::other(if matching.is_empty() {
            "no paired client has that fingerprint"
        } else {
            "more than one paired client starts with that; give more of it"
        }));
    };
    tsumugi_net::revoke_paired(files, paired.fingerprint)
        .await
        .map_err(std::io::Error::other)?;
    println!(
        "Revoked \"{}\" ({})",
        paired.name,
        short(&paired.fingerprint)
    );
    Ok(0)
}

struct Served {
    server: Fingerprint,
    listening: Vec<std::net::SocketAddr>,
    pairing: Arc<Pairing>,
    peers: Arc<PeerFile>,
    gateway: Arc<Gateway>,
    announcing: Arc<AtomicBool>,
}

impl Served {
    async fn answer(&self, stream: tsumugi_sys::local::Stream) -> std::io::Result<()> {
        let (read, mut write) = tokio::io::split(stream);
        let mut line = String::new();
        BufReader::new(read)
            .take(MAX_ADMIN_LINE)
            .read_line(&mut line)
            .await?;
        let answer = match serde_json::from_str::<Admin>(&line) {
            Ok(admin) => self.handle(admin).await,
            Err(error) => AdminAnswer::Failed(error.to_string()),
        };
        let mut line = serde_json::to_vec(&answer).map_err(std::io::Error::other)?;
        line.push(b'\n');
        write.write_all(&line).await
    }

    async fn handle(&self, admin: Admin) -> AdminAnswer {
        match admin {
            Admin::Open { seconds } => {
                self.pairing.open(Duration::from_secs(seconds));
                AdminAnswer::Done
            }
            Admin::Close => {
                self.pairing.close();
                AdminAnswer::Done
            }
            Admin::Requests => AdminAnswer::Requests(
                self.pairing
                    .requests()
                    .into_iter()
                    .map(|request| Waiting {
                        paired: tsumugi_net::Peers::admits(&*self.peers, &request.client),
                        id: request.id,
                        name: request.name,
                        client: request.client,
                    })
                    .collect(),
            ),
            Admin::Approve { id, code } => match code.parse() {
                Ok(code) => {
                    let name = self
                        .pairing
                        .requests()
                        .into_iter()
                        .find(|request| request.id == id)
                        .map(|request| request.name)
                        .unwrap_or_default();
                    match self.pairing.approve(id, code).await {
                        Ok(client) => {
                            tracing::info!(%name, %client, "paired");
                            AdminAnswer::Paired(client)
                        }
                        Err(error) => {
                            tracing::info!(%name, %error, "did not pair");
                            AdminAnswer::Failed(error.to_string())
                        }
                    }
                }
                Err(error) => AdminAnswer::Failed(error.to_string()),
            },
            Admin::Reject { id } => match self.pairing.reject(id) {
                Ok(()) => AdminAnswer::Done,
                Err(error) => AdminAnswer::Failed(error.to_string()),
            },
            Admin::Revoke { fingerprint } => match self.peers.revoke(&fingerprint) {
                Ok(_) => {
                    tracing::info!(%fingerprint, "revoked and ended its connections");
                    self.gateway.disconnect(&fingerprint);
                    AdminAnswer::Done
                }
                Err(error) => AdminAnswer::Failed(error.to_string()),
            },
            Admin::Status => {
                let remaining = self.pairing.open_remaining();
                AdminAnswer::Status {
                    server: self.server,
                    listening: self.listening.iter().map(ToString::to_string).collect(),
                    open: remaining.is_some(),
                    open_remaining_secs: remaining.map(|d| d.as_secs().max(1)),
                    announcing: self.announcing.load(Ordering::Relaxed),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_net::Enroll;

    struct NoHosts;

    impl Hosts for NoHosts {
        fn current(&self) -> Result<HostsNow, String> {
            Ok(HostsNow {
                info: b"{}".to_vec(),
                work: "/nonexistent/w".into(),
                terminal: "/nonexistent/t".into(),
            })
        }
    }

    async fn started() -> (tempfile::TempDir, GatewayFiles, Running) {
        let dir = tempfile::Builder::new()
            .prefix("ag-")
            .tempdir_in(tsumugi_sys::local::temp_dir())
            .unwrap();
        let files = GatewayFiles::in_dir(dir.path());
        let running = start(&files, &["127.0.0.1:0".parse().unwrap()], Arc::new(NoHosts))
            .await
            .unwrap();
        (dir, files, running)
    }

    #[test]
    fn the_operator_is_told_once_when_announcing_fails_and_once_when_it_works_again() {
        let failed = || Err(std::io::Error::other("No route to host"));
        assert!(announcing(None, &Ok(())).is_none());
        let failing = failed();
        assert!(matches!(
            announcing(None, &failing),
            Some(Announcing::Failing(error)) if error.to_string() == "No route to host"
        ));
        assert!(announcing(Some(false), &failed()).is_none());
        assert!(matches!(
            announcing(Some(false), &Ok(())),
            Some(Announcing::Again)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn tailcat_replaces_stale_addresses_and_removes_them_on_drop() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tailcat.addr");
        std::fs::write(&path, "obsolete").unwrap();
        let guard = TailcatAddress::prepare(path.clone()).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        drop(guard);
        assert!(!path.exists());
    }

    #[test]
    fn tailcat_only_targets_a_reported_listener() {
        assert_eq!(
            tailcat_target(&["0.0.0.0:2345".into()])
                .unwrap()
                .to_string(),
            "127.0.0.1:2345"
        );
        assert_eq!(
            tailcat_target(&["[::]:3456".into()]).unwrap().to_string(),
            "[::1]:3456"
        );
        assert_eq!(
            tailcat_target(&["192.0.2.4:5678".into()])
                .unwrap()
                .to_string(),
            "192.0.2.4:5678"
        );
        assert!(tailcat_target(&["invalid".into()]).is_err());
    }

    #[tokio::test]
    async fn tailcat_waits_for_an_installed_gateway_service() {
        let (_dir, files, running) = started().await;
        drop(running);

        assert!(
            tailcat_gateway_status(&files.admin, false)
                .await
                .unwrap()
                .is_none()
        );
        let waiting = tailcat_gateway_status(&files.admin, true);
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut waiting)
                .await
                .is_err()
        );

        let running = start(&files, &["127.0.0.1:0".parse().unwrap()], Arc::new(NoHosts))
            .await
            .unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(5), waiting)
                .await
                .unwrap()
                .unwrap(),
            Some((running.server, vec![running.listening[0].to_string()]))
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn tailcat_releases_the_tunnel_when_the_gateway_stops() {
        let (_dir, files, running) = started().await;
        let server = running.server;
        let listening = running.listening.iter().map(ToString::to_string).collect();
        let tunnel = Child(Command::new("sleep").arg("30").spawn().unwrap());
        let pid = tunnel.0.id();
        drop(running);

        assert_eq!(
            tokio::time::timeout(
                Duration::from_secs(5),
                monitor_tailcat(
                    &files,
                    tunnel,
                    None,
                    server,
                    listening,
                    std::future::pending()
                ),
            )
            .await
            .unwrap()
            .unwrap(),
            None
        );
        // SAFETY: signal zero only checks whether the reaped process exists.
        assert_eq!(unsafe { libc::kill(pid as libc::pid_t, 0) }, -1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn tailcat_handles_interrupt_and_termination_signals() {
        const CHILD: &str = "TSUMUGI_TEST_TAILCAT_SIGNAL";
        if let Ok(expected) = std::env::var(CHILD) {
            let shutdown = tailcat_shutdown().unwrap();
            println!("SIGNAL_READY");
            assert_eq!(shutdown.await, expected.parse::<i32>().unwrap());
            return;
        }
        for (signal, code) in [(libc::SIGINT, "130"), (libc::SIGTERM, "143")] {
            let mut child = tokio::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "gateway::tests::tailcat_handles_interrupt_and_termination_signals",
                    "--nocapture",
                ])
                .env(CHILD, code)
                .stdout(std::process::Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            let mut lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
            tokio::time::timeout(Duration::from_secs(5), async {
                while let Some(line) = lines.next_line().await.unwrap() {
                    if line.contains("SIGNAL_READY") {
                        return;
                    }
                }
                panic!("child exited before installing its signal handler");
            })
            .await
            .unwrap();
            // SAFETY: this sends a signal only to the child just started above.
            assert_eq!(
                unsafe { libc::kill(child.id().unwrap() as libc::pid_t, signal) },
                0
            );
            assert!(
                tokio::time::timeout(Duration::from_secs(5), child.wait())
                    .await
                    .unwrap()
                    .unwrap()
                    .success()
            );
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn interrupted_tunnel_closes_pairing_and_reaps_both_children() {
        let (_dir, files, running) = started().await;
        ask_gateway(&files.admin, &Admin::Open { seconds: 60 })
            .await
            .unwrap();
        let tunnel = Child(
            std::process::Command::new("sleep")
                .arg("30")
                .spawn()
                .unwrap(),
        );
        let pairing = Child(
            std::process::Command::new("sleep")
                .arg("30")
                .spawn()
                .unwrap(),
        );
        let pids = [tunnel.0.id(), pairing.0.id()];
        let listening = running.listening.iter().map(ToString::to_string).collect();
        assert_eq!(
            monitor_tailcat(
                &files,
                tunnel,
                Some(pairing),
                running.server,
                listening,
                async { 130 }
            )
            .await
            .unwrap(),
            Some(130)
        );
        assert!(matches!(
            ask_gateway(&files.admin, &Admin::Status).await.unwrap(),
            AdminAnswer::Status { open: false, .. }
        ));
        for pid in pids {
            // SAFETY: signal zero only checks whether the reaped process exists.
            assert_eq!(unsafe { libc::kill(pid as libc::pid_t, 0) }, -1);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn failed_pairing_child_closes_pairing_while_the_tunnel_continues() {
        let (_dir, files, running) = started().await;
        ask_gateway(&files.admin, &Admin::Open { seconds: 60 })
            .await
            .unwrap();
        let tunnel = Child(
            std::process::Command::new("sleep")
                .arg("30")
                .spawn()
                .unwrap(),
        );
        let pairing = Child(std::process::Command::new("false").spawn().unwrap());
        let listening = running.listening.iter().map(ToString::to_string).collect();
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let task = tokio::spawn({
            let files = files.clone();
            async move {
                monitor_tailcat(
                    &files,
                    tunnel,
                    Some(pairing),
                    running.server,
                    listening,
                    async { stopped.await.unwrap() },
                )
                .await
            }
        });
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if matches!(
                    ask_gateway(&files.admin, &Admin::Status).await.unwrap(),
                    AdminAnswer::Status { open: false, .. }
                ) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert!(!task.is_finished());
        stop.send(143).unwrap();
        assert_eq!(task.await.unwrap().unwrap(), Some(143));
    }

    #[tokio::test]
    async fn a_failed_gateway_start_drops_earlier_listeners() {
        let dir = tempfile::tempdir_in(tsumugi_sys::local::temp_dir()).unwrap();
        let files = GatewayFiles::in_dir(dir.path());
        let occupied = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addresses = [
            "127.0.0.1:0".parse().unwrap(),
            occupied.local_addr().unwrap(),
        ];
        let hosts = Arc::new(NoHosts);

        let error = start(&files, &addresses, hosts.clone())
            .await
            .err()
            .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
        assert_eq!(Arc::strong_count(&hosts), 1);
    }

    #[tokio::test]
    async fn starting_another_gateway_does_not_replace_the_running_admin_socket() {
        let (_dir, files, running) = started().await;
        assert!(
            start(&files, &["127.0.0.1:0".parse().unwrap()], Arc::new(NoHosts))
                .await
                .is_err()
        );
        assert!(
            matches!(ask_gateway(&files.admin, &Admin::Status).await.unwrap(),
            AdminAnswer::Status { server, .. } if server == running.server)
        );
    }

    #[tokio::test]
    async fn the_operator_is_told_whether_the_gateway_announces_itself() {
        let (_dir, files, running) = started().await;
        let announcing = || async {
            match ask_gateway(&files.admin, &Admin::Status).await.unwrap() {
                AdminAnswer::Status { announcing, .. } => announcing,
                answer => panic!("{answer:?}"),
            }
        };
        assert!(!announcing().await);
        running.announcing(true);
        assert!(announcing().await);
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "serves as a work machine, which runs Unix")]
    async fn the_gateway_keeps_its_key_across_starts() {
        let (_dir, files, running) = started().await;
        let first = running.server;
        drop(running);
        // A process another test is just starting holds a copy of the lock
        // until it runs its program.
        let again = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let listen = ["127.0.0.1:0".parse().unwrap()];
                match start(&files, &listen, Arc::new(NoHosts)).await {
                    Ok(running) => return running,
                    Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(again.server, first);
    }

    #[tokio::test]
    async fn the_operator_pairs_a_client_through_the_admin_socket() {
        let (_dir, files, running) = started().await;
        assert!(matches!(
            ask_gateway(&files.admin, &Admin::Status).await.unwrap(),
            AdminAnswer::Status { open: false, .. }
        ));
        assert_eq!(
            ask_gateway(&files.admin, &Admin::Open { seconds: 60 })
                .await
                .unwrap(),
            AdminAnswer::Done
        );
        let client = Identity::generate().unwrap();
        let code = tsumugi_net::PairingCode::generate();
        let address = running.listening[0];
        let asking = {
            let (client, code) = (client.clone(), code.clone());
            tokio::spawn(async move {
                let stream = tokio::net::TcpStream::connect(address).await.unwrap();
                tsumugi_net::pair(&client, stream, "laptop", &code, || {}).await
            })
        };
        let waiting = loop {
            if let AdminAnswer::Requests(mut waiting) =
                ask_gateway(&files.admin, &Admin::Requests).await.unwrap()
                && let Some(waiting) = waiting.pop()
            {
                break waiting;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        assert_eq!(waiting.name, "laptop");
        assert_eq!(waiting.client, client.fingerprint());
        assert!(!waiting.paired, "a client asking first is not paired");
        let approved = ask_gateway(
            &files.admin,
            &Admin::Approve {
                id: waiting.id,
                code: code.to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(approved, AdminAnswer::Paired(client.fingerprint()));
        assert_eq!(asking.await.unwrap().unwrap(), running.server);
        let peers = PeerFile::open(&files.peers).unwrap().list();
        assert_eq!(peers.len(), 1);
        assert_eq!(peers[0].fingerprint, client.fingerprint());
    }

    #[tokio::test]
    async fn the_operator_sees_a_paired_client_asking_again_as_paired() {
        let (_dir, files, running) = started().await;
        let client = Identity::generate().unwrap();
        PeerFile::open(&files.peers)
            .unwrap()
            .enroll(client.fingerprint(), "laptop")
            .unwrap();
        ask_gateway(&files.admin, &Admin::Open { seconds: 60 })
            .await
            .unwrap();
        let address = running.listening[0];
        let asking = tokio::spawn(async move {
            let stream = tokio::net::TcpStream::connect(address).await.unwrap();
            let code = tsumugi_net::PairingCode::generate();
            tsumugi_net::pair(&client, stream, "laptop", &code, || {}).await
        });
        let waiting = loop {
            if let AdminAnswer::Requests(mut waiting) =
                ask_gateway(&files.admin, &Admin::Requests).await.unwrap()
                && let Some(waiting) = waiting.pop()
            {
                break waiting;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        assert!(waiting.paired);
        asking.abort();
    }

    #[tokio::test]
    async fn revoking_through_the_admin_socket_forgets_the_client() {
        let (_dir, files, running) = started().await;
        let client = Identity::generate().unwrap();
        PeerFile::open(&files.peers)
            .unwrap()
            .enroll(client.fingerprint(), "laptop")
            .unwrap();
        let remote = tsumugi_net::Remote::new(
            client.clone(),
            running.server,
            running.listening[0].to_string(),
        );
        assert!(remote.info().await.is_ok());
        assert_eq!(
            ask_gateway(
                &files.admin,
                &Admin::Revoke {
                    fingerprint: client.fingerprint()
                }
            )
            .await
            .unwrap(),
            AdminAnswer::Done
        );
        assert!(PeerFile::open(&files.peers).unwrap().list().is_empty());
        assert!(remote.info().await.is_err());
    }

    #[tokio::test]
    async fn a_malformed_admin_request_is_answered_with_a_failure() {
        let (_dir, files, _running) = started().await;
        let mut stream = tsumugi_sys::local::connect(&files.admin).await.unwrap();
        stream.write_all(b"{\"op\":\"nonsense\"}\n").await.unwrap();
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer).await.unwrap();
        assert!(matches!(
            serde_json::from_str::<AdminAnswer>(&answer).unwrap(),
            AdminAnswer::Failed(_)
        ));
    }
}
