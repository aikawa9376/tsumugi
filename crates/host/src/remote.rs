//! Independently supervised hosts, discovered by instance and incarnation.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tsumugi_sys::fs::{MetadataExt, OpenOptionsExt};

use crate::cli::{DaemonCommand, HostCommand, RemoteCommand};
use tsumugi_protocol::{RemoteEndpoint, RemoteInfo, is_generation};

const LIMIT: u64 = 65536;
/// How often a host that could not publish itself tries again.
pub(crate) const CLAIM_AGAIN: Duration = Duration::from_secs(2);
static OURS: OnceLock<RemoteEndpoint> = OnceLock::new();

/// Whether what is being done was asked by a paired client.
pub fn active() -> bool {
    crate::environment::remote()
}

/// This work host as paired clients reach it, once it published itself.
pub fn ours() -> Option<&'static RemoteEndpoint> {
    OURS.get()
}

/// The terminal host of this instance as paired clients reach it, while it
/// runs; read afresh, since it can be replaced while the work host runs.
pub fn terminal() -> Option<RemoteEndpoint> {
    let terminal = read_endpoint(&root(), "terminal").ok()?;
    live(&terminal).ok()?;
    Some(terminal)
}
/// Where the instance keeps what paired clients find its hosts by; one for
/// every environment it serves.
pub(crate) fn root() -> PathBuf {
    tsumugi_model::paths::remote_dir(&tsumugi_model::paths::instance_state())
}

fn invalid(error: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(error.to_string())
}

fn read_private(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(tsumugi_sys::fs::O_NOFOLLOW)
        .open(path)?;
    let m = file.metadata()?;
    // SAFETY: geteuid has no preconditions.
    if !m.is_file() || m.uid() != tsumugi_sys::euid() || m.mode() & 0o077 != 0 || m.len() > LIMIT {
        return Err(invalid(format!(
            "{} is not a private bounded discovery file",
            path.display()
        )));
    }
    let mut bytes = Vec::new();
    (&mut file).take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid("discovery is too large"));
    }
    Ok(bytes)
}

pub(crate) fn random() -> std::io::Result<String> {
    let mut bytes = [0u8; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn instance(dir: &Path) -> std::io::Result<String> {
    instance_with(dir, |file, id| {
        file.write_all(id.as_bytes())?;
        file.sync_all()
    })
}

fn instance_with(
    dir: &Path,
    write: impl FnOnce(&mut File, &str) -> std::io::Result<()>,
) -> std::io::Result<String> {
    let path = dir.join("instance-id");
    let id = random()?;
    let mut aside = tempfile::Builder::new()
        .prefix("instance-")
        .tempfile_in(dir)?;
    write(aside.as_file_mut(), &id)?;
    let published = std::fs::hard_link(aside.path(), &path);
    drop(aside);
    match published {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let value = String::from_utf8(read_private(&path)?).map_err(invalid)?;
    if !is_generation(&value) {
        return Err(invalid("invalid remote instance identity"));
    }
    Ok(value)
}

fn read_endpoint(dir: &Path, role: &str) -> std::io::Result<RemoteEndpoint> {
    let endpoint: RemoteEndpoint =
        serde_json::from_slice(&read_private(&dir.join(format!("{role}.json")))?)
            .map_err(invalid)?;
    endpoint.validate().map_err(invalid)?;
    Ok(endpoint)
}

fn live(endpoint: &RemoteEndpoint) -> std::io::Result<()> {
    if tsumugi_term::listening(&endpoint.socket) != Some(endpoint.pid) {
        return Err(invalid(
            "remote host discovery is stale or the host is not running",
        ));
    }
    Ok(())
}

pub fn info() -> std::io::Result<RemoteInfo> {
    let dir = root();
    tsumugi_sys::fs::check_private_dir(&dir)?;
    let identity = String::from_utf8(read_private(&dir.join("instance-id"))?).map_err(invalid)?;
    let info = RemoteInfo {
        instance: identity,
        work: read_endpoint(&dir, "work")?,
        terminal: read_endpoint(&dir, "terminal")?,
    };
    info.validate().map_err(invalid)?;
    live(&info.work)?;
    live(&info.terminal)?;
    Ok(info)
}

pub(crate) fn socket_base() -> PathBuf {
    // Executable tests pass their own short, protocol-compatible directory
    // only to the children they start.
    if let Some(base) = std::env::var_os("TSUMUGI_TEST_REMOTE_DIR").map(PathBuf::from)
        && base.parent() == Some(Path::new("/tmp"))
        && base
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("tsumugi-r-test-"))
    {
        return base;
    }
    PathBuf::from(format!("/tmp/tsumugi-r-{}", tsumugi_sys::euid()))
}

fn with_socket_dir<T>(
    dir: &Path,
    mut publish: impl FnMut() -> std::io::Result<T>,
) -> std::io::Result<T> {
    // The last other publication may disappear between mkdir and bind/link.
    for attempt in 0..4 {
        match tsumugi_sys::fs::private_dir(dir).and_then(|()| publish()) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && attempt < 3 => continue,
            result => return result,
        }
    }
    unreachable!()
}

#[cfg(unix)]
fn stale(path: &Path) -> bool {
    use futures_util::FutureExt;
    use std::io::ErrorKind;
    use std::os::unix::fs::FileTypeExt;

    match path.metadata() {
        Err(e) => return e.kind() == ErrorKind::NotFound && path.is_symlink(),
        Ok(m) if !m.file_type().is_socket() => return false,
        Ok(_) => {}
    }
    // A busy listener must neither stall startup nor be mistaken for a dead one.
    matches!(tokio::net::UnixStream::connect(path).now_or_never(),
        Some(Err(e)) if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound))
}

/// What a host published of itself for paired clients to find it by, taken
/// back when the host ends.
pub struct Publication {
    endpoint: RemoteEndpoint,
    record: PathBuf,
    _claim: File,
}

impl Publication {
    /// Where paired clients reach the host.
    pub fn socket(&self) -> &Path {
        &self.endpoint.socket
    }

    pub fn endpoint(&self) -> &RemoteEndpoint {
        &self.endpoint
    }

    /// Publish as `create` does, trying again every `again` for as long as
    /// it fails: a host started while an older one of its role still holds
    /// the record publishes once that one ends, rather than never.
    pub async fn claim(role: &str, socket: Option<&Path>, again: Duration) -> Self {
        Self::claim_in(&root(), &socket_base(), role, socket, again).await
    }

    pub(crate) async fn claim_in(
        dir: &Path,
        base: &Path,
        role: &str,
        socket: Option<&Path>,
        again: Duration,
    ) -> Self {
        let mut told = false;
        loop {
            match Self::create_in(dir, base, role, socket) {
                Ok(published) => {
                    #[cfg(unix)]
                    published.clear_stale();
                    if told {
                        tracing::info!(role, "paired clients can find this host now");
                    }
                    return published;
                }
                Err(error) if !told => {
                    tracing::warn!(role, %error, "paired clients cannot find this host yet");
                    told = true;
                }
                Err(_) => {}
            }
            tokio::time::sleep(again).await;
        }
    }

    /// Publish this process as the instance's host of `role`, reached at
    /// `socket`, or else at a socket of its own a new generation names.
    pub fn create(role: &str, socket: Option<&Path>) -> std::io::Result<Self> {
        Self::create_in(&root(), &socket_base(), role, socket)
    }

    fn create_in(
        dir: &Path,
        base: &Path,
        role: &str,
        socket: Option<&Path>,
    ) -> std::io::Result<Self> {
        let dir = dir.to_path_buf();
        tsumugi_sys::fs::private_dir(&dir)?;
        let claim = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(tsumugi_sys::fs::O_NOFOLLOW)
            .open(dir.join(format!("{role}.lock")))?;
        claim
            .try_lock()
            .map_err(|e| invalid(format!("remote {role} host is already owned: {e}")))?;
        let identity = instance(&dir)?;
        let generation = random()?;
        tsumugi_sys::fs::private_dir(base)?;
        let sockets = base.join(&identity);
        let generation_socket = sockets.join(format!("{generation}.sock"));
        if generation_socket.as_os_str().len() > 100 {
            return Err(invalid("remote generation socket path is too long"));
        }
        let protocols = if role == "work" {
            tsumugi_protocol::SPOKEN.iter().map(|v| v.0).collect()
        } else {
            tsumugi_term::SPEAKS.to_vec()
        };
        let endpoint = RemoteEndpoint {
            instance: identity,
            generation,
            socket: generation_socket,
            pid: std::process::id(),
            build: crate::standing::build(),
            protocols,
        };
        let record = dir.join(format!("{role}.json"));
        let bytes = serde_json::to_vec(&endpoint).map_err(invalid)?;
        // Paired clients know a host by a socket its generation names, so a
        // host listening where its windows reach it is linked there.
        with_socket_dir(&sockets, || {
            let Some(socket) = socket else { return Ok(()) };
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(socket, &endpoint.socket)
            }
            #[cfg(not(unix))]
            return Err(invalid(format!(
                "paired clients cannot reach {} here",
                socket.display()
            )));
        })
        .inspect_err(|_| {
            let _ = std::fs::remove_dir(&sockets);
        })?;
        tsumugi_sys::fs::replace(&record, bytes, 0o600).inspect_err(|_| {
            if socket.is_some() {
                let _ = std::fs::remove_file(&endpoint.socket);
            }
            let _ = std::fs::remove_dir(&sockets);
        })?;
        Ok(Self {
            endpoint,
            record,
            _claim: claim,
        })
    }

    // A Unix socket can refuse connections between bind and listen. Keep
    // that interval out of the other host's stale socket scan.
    #[cfg(unix)]
    fn publication_lock(&self) -> std::io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(tsumugi_sys::fs::O_NOFOLLOW)
            .open(self.record.with_file_name("instance-id"))?;
        file.try_lock().map_err(std::io::Error::other)?;
        Ok(file)
    }

    pub(crate) fn bind(&self) -> std::io::Result<tsumugi_sys::local::Listener> {
        #[cfg(unix)]
        let _guard = self.publication_lock()?;
        with_socket_dir(self.socket().parent().unwrap(), || {
            crate::work_host::bind_private(self.socket())
        })
    }

    #[cfg(unix)]
    fn clear_stale(&self) {
        let Ok(_guard) = self.publication_lock() else {
            return;
        };
        let Ok(entries) = self.socket().parent().unwrap().read_dir() else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path != self.socket()
                && entry
                    .file_name()
                    .to_str()
                    .and_then(|s| s.strip_suffix(".sock"))
                    .is_some_and(is_generation)
                && stale(&path)
            {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// This work host, published, as the one paired clients reach.
    pub fn ours(&self) {
        let _ = OURS.set(self.endpoint.clone());
    }
}

impl Drop for Publication {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.endpoint.socket);
        let _ = std::fs::remove_dir(self.socket().parent().unwrap());
        let _ = std::fs::remove_file(&self.record);
    }
}

pub fn cli(operation: RemoteCommand) -> i32 {
    if matches!(
        operation,
        RemoteCommand::Gateway { .. }
            | RemoteCommand::Tailcat { .. }
            | RemoteCommand::Pair
            | RemoteCommand::Devices
            | RemoteCommand::Revoke(_)
            | RemoteCommand::PublishApk { .. }
    ) {
        return crate::gateway::cli(operation);
    }
    if matches!(
        operation,
        RemoteCommand::Enable { .. } | RemoteCommand::Disable | RemoteCommand::TailcatService(_)
    ) {
        return crate::service::cli(operation);
    }
    let done = (|| -> std::io::Result<i32> {
        if operation == RemoteCommand::Info {
            println!("{}", serde_json::to_string(&info()?).map_err(invalid)?);
            return Ok(0);
        }
        // The instance's own hosts are the ones paired clients reach; each
        // publishes itself as it serves.
        Ok(if operation == RemoteCommand::Host {
            crate::host_cli(HostCommand::Serve)
        } else {
            crate::daemon_cli(DaemonCommand::Serve)
        })
    })();
    match done {
        Ok(code) => code,
        Err(e) => {
            eprintln!("tsumugi: cannot use remote hosts: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn discovery_refuses_symlinks_shared_files_and_oversized_input() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("record");
        std::fs::write(&file, "private").unwrap();
        tsumugi_sys::fs::set_mode(&file, 0o600).unwrap();
        assert_eq!(read_private(&file).unwrap(), b"private");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(read_private(&link).is_err());
        tsumugi_sys::fs::set_mode(&file, 0o644).unwrap();
        assert!(read_private(&file).is_err());
        tsumugi_sys::fs::set_mode(&file, 0o600).unwrap();
        std::fs::write(&file, vec![b'x'; LIMIT as usize + 1]).unwrap();
        assert!(read_private(&file).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn a_failed_instance_write_leaves_no_partial_identity() {
        let dir = tempfile::tempdir().unwrap();
        let result = instance_with(dir.path(), |file, _| {
            file.write_all(b"partial")?;
            Err(std::io::Error::other("write failed"))
        });
        assert_eq!(result.unwrap_err().to_string(), "write failed");
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }

    #[test]
    #[cfg_attr(windows, ignore = "serves as a work machine, which runs Unix")]
    fn simultaneous_services_publish_one_complete_persistent_instance_identity() {
        let dir = tempfile::tempdir().unwrap();
        let values = std::thread::scope(|scope| {
            (0..16)
                .map(|_| scope.spawn(|| instance(dir.path()).unwrap()))
                .collect::<Vec<_>>()
                .into_iter()
                .map(|t| t.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert!(values.iter().all(|v| v == &values[0] && is_generation(v)));
        assert_eq!(instance(dir.path()).unwrap(), values[0]);
    }

    fn socket_base() -> tempfile::TempDir {
        let base = tempfile::Builder::new()
            .prefix("tsumugi-r-test-")
            .tempdir_in(tsumugi_sys::local::temp_dir())
            .unwrap();
        tsumugi_sys::fs::set_mode(base.path(), 0o700).unwrap();
        base
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn startup_removes_only_dead_generations_of_its_instance() {
        use std::os::unix::{
            fs::symlink,
            net::{UnixListener, UnixStream},
        };
        let base = socket_base();
        let dir = base.path().join("remote");
        let target = base.path().join("term");
        let listener = UnixListener::bind(&target).unwrap();
        let terminal =
            Publication::create_in(&dir, base.path(), "terminal", Some(&target)).unwrap();
        let folder = terminal.socket().parent().unwrap().to_owned();
        let other = base.path().join(random().unwrap());
        std::fs::create_dir(&other).unwrap();
        let link = |parent: &Path, to: &Path| {
            let name = parent.join(format!("{}.sock", random().unwrap()));
            symlink(to, &name).unwrap();
            name
        };
        let missing = base.path().join("missing");
        let foreign = link(&other, &missing);
        let broken = link(&folder, &missing);
        let refused = folder.join(format!("{}.sock", random().unwrap()));
        drop(UnixListener::bind(&refused).unwrap());
        let stale = link(&folder, &refused);
        let file = folder.join(format!("{}.sock", random().unwrap()));
        std::fs::write(&file, "keep").unwrap();
        let uncertain = link(&folder, &file);
        let work = Publication::claim_in(&dir, base.path(), "work", None, CLAIM_AGAIN).await;
        assert!(foreign.is_symlink());
        assert!(!broken.is_symlink());
        assert!(!stale.is_symlink());
        assert!(!refused.exists());
        assert!(file.exists() && uncertain.is_symlink());
        drop(work);
        let _connection = UnixStream::connect(terminal.socket()).unwrap();
        drop(listener);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn simultaneous_work_and_terminal_publications_survive_either_drop_order() {
        use std::os::unix::net::{UnixListener, UnixStream};
        for work_first in [false, true] {
            let base = socket_base();
            let dir = base.path().join("remote");
            let target = base.path().join("term");
            let _listener = UnixListener::bind(&target).unwrap();
            let start = std::sync::Barrier::new(2);
            let (work, terminal) = std::thread::scope(|scope| {
                let terminal = scope.spawn(|| {
                    start.wait();
                    Publication::create_in(&dir, base.path(), "terminal", Some(&target)).unwrap()
                });
                start.wait();
                let work = Publication::create_in(&dir, base.path(), "work", None).unwrap();
                (work, terminal.join().unwrap())
            });
            let _work_listener = work.bind().unwrap();
            assert_eq!(work.endpoint().instance, terminal.endpoint().instance);
            let folder = work.socket().parent().unwrap().to_owned();
            let (first, last) = if work_first {
                (work, terminal)
            } else {
                (terminal, work)
            };
            drop(first);
            let _connection = UnixStream::connect(last.socket()).unwrap();
            drop(last);
            assert!(!folder.exists());
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn publishers_recreate_a_folder_lost_before_link_or_bind() {
        use std::os::unix::net::{UnixListener, UnixStream};
        let base = socket_base();
        let dir = base.path().join("remote");
        let target = base.path().join("term");
        let _listener = UnixListener::bind(&target).unwrap();
        let work = Publication::create_in(&dir, base.path(), "work", None).unwrap();
        let folder = work.socket().parent().unwrap().to_owned();
        let mut attempts = 0;
        with_socket_dir(&folder, || {
            attempts += 1;
            if attempts == 1 {
                std::fs::remove_dir(&folder)?;
            }
            std::os::unix::fs::symlink(&target, folder.join("link"))
        })
        .unwrap();
        std::fs::remove_file(folder.join("link")).unwrap();
        let terminal =
            Publication::create_in(&dir, base.path(), "terminal", Some(&target)).unwrap();
        drop(terminal);
        assert!(!folder.exists());
        let _work_listener = work.bind().unwrap();
        // A process another test is just starting holds a copy of the lock
        // until it runs its program.
        let terminal = (0..250)
            .find_map(|_| {
                let made = Publication::create_in(&dir, base.path(), "terminal", Some(&target));
                if made.is_err() {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                made.ok()
            })
            .unwrap();
        drop(terminal);
        let _connection = UnixStream::connect(work.socket()).unwrap();
        drop(work);
        assert!(!folder.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_terminal_publication_removes_its_generation_link() {
        let state = socket_base();
        let dir = state.path().join("remote");
        let socket = state.path().join("terminal.sock");
        let first = Publication::create_in(&dir, state.path(), "terminal", Some(&socket)).unwrap();
        let sockets = first.socket().parent().unwrap().to_owned();
        drop(first);
        std::fs::create_dir(dir.join("terminal.json")).unwrap();

        assert!(Publication::create_in(&dir, state.path(), "terminal", Some(&socket)).is_err());
        assert!(!sockets.exists());
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "serves as a work machine, which runs Unix")]
    async fn a_host_publishes_itself_once_the_one_before_it_lets_go() {
        let state = socket_base();
        let dir = state.path().join("remote");
        let before = Publication::create_in(&dir, state.path(), "work", None).unwrap();
        let claiming = tokio::spawn({
            let dir = dir.clone();
            let base = state.path().to_owned();
            async move {
                Publication::claim_in(&dir, &base, "work", None, Duration::from_millis(10)).await
            }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!claiming.is_finished());
        let stale = before.endpoint().generation.clone();
        drop(before);
        let published = tokio::time::timeout(Duration::from_secs(5), claiming)
            .await
            .expect("published once the record was let go")
            .unwrap();
        let recorded = read_endpoint(&dir, "work").unwrap();
        assert_eq!(recorded.generation, published.endpoint().generation);
        assert_ne!(recorded.generation, stale);
    }
}
