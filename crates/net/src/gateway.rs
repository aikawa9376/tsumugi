//! The gateway on the work machine and the forwarded sockets on the client
//! that reach it: a paired client sees the hosts' sockets as if they were
//! local.

use crate::android_update;
use crate::pair::{PAIR_ALPN, Pairing, pairing_server_config};
use crate::tls::{ALPN, client_config, peer_speaking, server_config};
use crate::{Error, Fingerprint, Identity, Peers};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

/// How long a caller has to finish its handshake and name its channel.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long a client waits for a work machine to accept its connection.
const REACH: Duration = Duration::from_secs(5);
/// Connections the gateway serves at once, paired or not.
const MAX_CONNECTIONS: usize = 64;
/// The longest line the work protocol sends; the work host's own limit.
const MAX_LINE: usize = 16 * 1024 * 1024;
const MAX_INFO: u64 = 64 * 1024;

/// What a connection asks for once its handshake is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Channel {
    /// The hosts' identities, as `tsumugi remote info` prints them.
    Info = b'i',
    Work = b'w',
    Terminal = b't',
    /// A TCP connection to a port on the work machine's own loopback,
    /// named by the two bytes that follow the channel.
    Port = b'p',
    AndroidUpdateInfo = b'a',
    AndroidUpdateApk = b'A',
}

impl Channel {
    fn from_byte(byte: u8) -> Option<Self> {
        [
            Self::Info,
            Self::Work,
            Self::Terminal,
            Self::Port,
            Self::AndroidUpdateInfo,
            Self::AndroidUpdateApk,
        ]
        .into_iter()
        .find(|channel| *channel as u8 == byte)
    }

    fn is_android_update(self) -> bool {
        matches!(self, Self::AndroidUpdateInfo | Self::AndroidUpdateApk)
    }
}

/// The hosts on this machine the gateway relays to.
pub trait Hosts: Send + Sync {
    /// The hosts' identities and sockets, read afresh for every connection
    /// so a replaced host is reached at its new socket.
    fn current(&self) -> Result<HostsNow, String>;
}

pub struct HostsNow {
    pub info: Vec<u8>,
    pub work: PathBuf,
    pub terminal: PathBuf,
}

pub struct Gateway {
    work: Arc<rustls::ServerConfig>,
    pairing_config: Arc<rustls::ServerConfig>,
    pairing: Arc<Pairing>,
    peers: Arc<dyn Peers>,
    hosts: Arc<dyn Hosts>,
    android_apk: Option<PathBuf>,
    live: Mutex<HashMap<Fingerprint, watch::Sender<()>>>,
}

struct PeerWatch<'a> {
    // Drop the receiver before checking whether the sender is still needed.
    revoked: watch::Receiver<()>,
    _cleanup: WatchCleanup<'a>,
}

struct WatchCleanup<'a> {
    gateway: &'a Gateway,
    peer: Fingerprint,
}

impl Drop for WatchCleanup<'_> {
    fn drop(&mut self) {
        let mut live = self.gateway.live.lock().unwrap();
        if live
            .get(&self.peer)
            .is_some_and(|sender| sender.receiver_count() == 0)
        {
            live.remove(&self.peer);
        }
    }
}

impl Gateway {
    pub fn new(
        identity: &Identity,
        peers: Arc<dyn Peers>,
        pairing: Arc<Pairing>,
        hosts: Arc<dyn Hosts>,
        android_apk: Option<PathBuf>,
    ) -> Result<Arc<Self>, Error> {
        Ok(Arc::new(Self {
            work: server_config(identity, peers.clone())?,
            pairing_config: pairing_server_config(identity)?,
            pairing,
            peers,
            hosts,
            android_apk,
            live: Mutex::default(),
        }))
    }

    /// Serves every connection `listener` accepts until it fails.
    pub async fn listen(self: &Arc<Self>, listener: TcpListener) -> std::io::Result<()> {
        let slots = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
        loop {
            let (stream, _) = listener.accept().await?;
            // Over the limit, a caller is closed at once rather than queued.
            let Ok(slot) = slots.clone().try_acquire_owned() else {
                continue;
            };
            let _ = stream.set_nodelay(true);
            let gateway = self.clone();
            tokio::spawn(async move {
                let _ = gateway.serve(stream).await;
                drop(slot);
            });
        }
    }

    /// Serves one connection: pairing or a paired client's channel.
    pub async fn serve<S>(self: &Arc<Self>, stream: S) -> Result<(), Error>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let start = tokio::time::timeout(
            HANDSHAKE,
            tokio_rustls::LazyConfigAcceptor::new(rustls::server::Acceptor::default(), stream),
        )
        .await
        .map_err(|_| Error::Protocol)??;
        let offered = |alpn: &[u8]| {
            start
                .client_hello()
                .alpn()
                .is_some_and(|mut offered| offered.any(|name| name == alpn))
        };
        if offered(PAIR_ALPN) {
            let stream =
                tokio::time::timeout(HANDSHAKE, start.into_stream(self.pairing_config.clone()))
                    .await
                    .map_err(|_| Error::Protocol)??;
            return self
                .pairing
                .serve(stream)
                .await
                .map(drop)
                .map_err(|_| Error::Protocol);
        }
        if !offered(ALPN) {
            return Err(Error::Protocol);
        }
        let (stream, peer, channel) = tokio::time::timeout(HANDSHAKE, async {
            let mut stream = start.into_stream(self.work.clone()).await?;
            let peer = peer_speaking(stream.get_ref().1, ALPN)?;
            let channel = Channel::from_byte(stream.read_u8().await?).ok_or(Error::Protocol)?;
            Ok::<_, Error>((stream, peer, channel))
        })
        .await
        .map_err(|_| Error::Protocol)??;
        let mut connection = self.watch(peer);
        // A peer can be revoked after its TLS handshake, before it names
        // its channel and starts watching for the revocation.
        if !self.peers.admits(&peer) {
            return Err(Error::NotPaired);
        }
        tokio::select! {
            biased;
            _ = connection.revoked.changed() => Ok(()),
            served = self.relay(stream, channel) => served,
        }
    }

    /// Ends every connection `peer` has open.
    pub fn disconnect(&self, peer: &Fingerprint) {
        if let Some(live) = self.live.lock().unwrap().remove(peer) {
            let _ = live.send(());
        }
    }

    fn watch(&self, peer: Fingerprint) -> PeerWatch<'_> {
        let revoked = self
            .live
            .lock()
            .unwrap()
            .entry(peer)
            .or_insert_with(|| watch::channel(()).0)
            .subscribe();
        PeerWatch {
            revoked,
            _cleanup: WatchCleanup {
                gateway: self,
                peer,
            },
        }
    }

    async fn relay<S>(&self, mut stream: S, channel: Channel) -> Result<(), Error>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        if channel == Channel::Port {
            // Only the work machine's own loopback is reached, so no port
            // opens beyond the gateway's; the hosts are not asked.
            let port = tokio::time::timeout(HANDSHAKE, stream.read_u16())
                .await
                .map_err(|_| Error::Protocol)??;
            let mut host = connect_loopback(port).await?;
            let _ = tokio::io::copy_bidirectional(&mut stream, &mut host).await;
            return Ok(());
        }
        if channel.is_android_update() {
            return Ok(android_update::serve(
                stream,
                self.android_apk.as_deref(),
                channel == Channel::AndroidUpdateApk,
            )
            .await?);
        }
        let hosts = self.hosts.current().map_err(|_| Error::Protocol)?;
        match channel {
            Channel::Info => {
                stream.write_all(&hosts.info).await?;
                stream.shutdown().await?;
            }
            Channel::Port | Channel::AndroidUpdateInfo | Channel::AndroidUpdateApk => {
                unreachable!("served before the hosts are read")
            }
            Channel::Terminal => {
                let mut host = tsumugi_sys::local::connect(&hosts.terminal).await?;
                let _ = tokio::io::copy_bidirectional(&mut stream, &mut host).await;
            }
            Channel::Work => {
                let host = tsumugi_sys::local::connect(&hosts.work).await?;
                let (host_read, host_write) = tokio::io::split(host);
                let (client_read, mut client_write) = tokio::io::split(stream);
                tokio::select! {
                    _ = without_stop(client_read, host_write) => {}
                    _ = async {
                        let mut host_read = host_read;
                        tokio::io::copy(&mut host_read, &mut client_write).await
                    } => {}
                }
            }
        }
        Ok(())
    }
}

/// A connection to `port` on this machine's loopback, as a server bound to
/// either of its addresses accepts it.
async fn connect_loopback(port: u16) -> std::io::Result<TcpStream> {
    match TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).await {
        Ok(stream) => Ok(stream),
        Err(_) => TcpStream::connect((std::net::Ipv6Addr::LOCALHOST, port)).await,
    }
}

/// Copies the work protocol's lines from a client to the work host until the
/// client asks the host to stop, which only a local caller may.
async fn without_stop<R, W>(read: R, mut write: W) -> Result<(), Error>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut read = BufReader::new(read);
    let mut line = Vec::new();
    loop {
        line.clear();
        let read_bytes = (&mut read)
            .take(MAX_LINE as u64 + 1)
            .read_until(b'\n', &mut line)
            .await?;
        if read_bytes == 0 || line.len() > MAX_LINE {
            return Ok(());
        }
        if asks_to_stop(&line) {
            return Ok(());
        }
        write.write_all(&line).await?;
    }
}

/// Whether `line` asks the work host to stop.
fn asks_to_stop(line: &[u8]) -> bool {
    use serde::Deserializer;
    use serde::de::{IgnoredAny, MapAccess, Visitor};

    #[derive(serde::Deserialize)]
    #[serde(field_identifier, rename_all = "lowercase")]
    enum Field {
        Op,
        #[serde(other)]
        Other,
    }

    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Operation<'a> {
        Name(#[serde(borrow)] std::borrow::Cow<'a, str>),
        Other(IgnoredAny),
    }

    struct Request;

    impl<'de> Visitor<'de> for Request {
        type Value = bool;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a work request")
        }

        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<bool, M::Error> {
            // A derived struct rejects duplicate keys, which would let a stop through.
            let mut stop = false;
            while let Some(field) = map.next_key::<Field>()? {
                match field {
                    Field::Op => {
                        if let Operation::Name(name) = map.next_value::<Operation<'_>>()? {
                            stop |= name == "stop";
                        }
                    }
                    Field::Other => {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(stop)
        }
    }

    let mut json = serde_json::Deserializer::from_slice(line);
    matches!(json.deserialize_map(Request), Ok(true)) && json.end().is_ok()
}

/// A paired work machine, reached at `address`.
#[derive(Clone, Debug)]
pub struct Remote {
    identity: Identity,
    server: Fingerprint,
    address: String,
}

impl Remote {
    pub fn new(identity: Identity, server: Fingerprint, address: impl Into<String>) -> Self {
        Self {
            identity,
            server,
            address: address.into(),
        }
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub async fn info(&self) -> Result<Vec<u8>, Error> {
        let stream = self.open(Channel::Info).await?;
        let mut info = Vec::new();
        tokio::time::timeout(HANDSHAKE, stream.take(MAX_INFO + 1).read_to_end(&mut info))
            .await
            .map_err(|_| Error::Unreachable(self.address.clone()))??;
        if info.len() as u64 > MAX_INFO {
            return Err(Error::Protocol);
        }
        Ok(info)
    }

    /// Listens at `work` and `terminal` and carries every connection made
    /// there to the work machine's host of the same kind.
    pub fn forward(&self, work: &Path, terminal: &Path) -> Result<Forwarding, Error> {
        let mut forwarding = Forwarding {
            tasks: Vec::new(),
            sockets: Vec::new(),
        };
        for (path, channel) in [(work, Channel::Work), (terminal, Channel::Terminal)] {
            #[cfg(unix)]
            match std::fs::remove_file(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            }
            let listener = tsumugi_sys::local::Listener::bind(path)?;
            forwarding.sockets.push(path.to_path_buf());
            let remote = self.clone();
            forwarding.tasks.push(tokio::spawn(async move {
                let mut streams = tokio::task::JoinSet::new();
                while let Ok(mut local) = listener.accept().await {
                    let remote = remote.clone();
                    while streams.try_join_next().is_some() {}
                    streams.spawn(async move {
                        if let Ok(mut far) = remote.open(channel).await {
                            let _ = tokio::io::copy_bidirectional(&mut local, &mut far).await;
                        }
                    });
                }
            }));
        }
        Ok(forwarding)
    }

    /// Listens on a port of this computer's loopback, and carries every
    /// connection made there to `port` on the work machine's loopback.
    /// The listener closes with the forward, whatever connections are open.
    pub fn forward_port(&self, port: u16) -> Result<PortForward, Error> {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let local = listener.local_addr()?.port();
        let listener = TcpListener::from_std(listener)?;
        let remote = self.clone();
        let task = tokio::spawn(async move {
            let mut streams = tokio::task::JoinSet::new();
            while let Ok((mut near, _)) = listener.accept().await {
                let remote = remote.clone();
                while streams.try_join_next().is_some() {}
                streams.spawn(async move {
                    if let Ok(mut far) = remote.open_port(port).await {
                        let _ = tokio::io::copy_bidirectional(&mut near, &mut far).await;
                    }
                });
            }
        });
        Ok(PortForward {
            local,
            remote: port,
            task,
        })
    }

    async fn open_port(
        &self,
        port: u16,
    ) -> Result<tokio_rustls::client::TlsStream<TcpStream>, Error> {
        let mut stream = self.open(Channel::Port).await?;
        stream.write_u16(port).await?;
        stream.flush().await?;
        Ok(stream)
    }

    /// A connection to the work machine's `channel`, its handshake done.
    pub async fn open(
        &self,
        channel: Channel,
    ) -> Result<tokio_rustls::client::TlsStream<TcpStream>, Error> {
        let config = client_config(&self.identity, self.server)?;
        let unreachable = || Error::Unreachable(self.address.clone());
        let tcp = tokio::time::timeout(REACH, TcpStream::connect(&self.address))
            .await
            .map_err(|_| unreachable())?
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::ConnectionRefused
                | std::io::ErrorKind::HostUnreachable
                | std::io::ErrorKind::NetworkUnreachable
                | std::io::ErrorKind::TimedOut => unreachable(),
                _ => Error::Io(error),
            })?;
        let _ = tcp.set_nodelay(true);
        tokio::time::timeout(HANDSHAKE, async {
            let mut stream = crate::connect(config, tcp).await?;
            stream.write_all(&[channel as u8]).await?;
            stream.flush().await?;
            Ok(stream)
        })
        .await
        .map_err(|_| Error::Protocol)?
    }
}

/// A port of the work machine reached at a port of this computer, closed
/// when dropped.
pub struct PortForward {
    local: u16,
    remote: u16,
    task: tokio::task::JoinHandle<()>,
}

impl PortForward {
    /// The port of this computer's loopback that reaches it.
    pub fn local(&self) -> u16 {
        self.local
    }

    /// The port of the work machine it reaches.
    pub fn remote(&self) -> u16 {
        self.remote
    }
}

impl Drop for PortForward {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Forwarded sockets, closed and removed when dropped.
pub struct Forwarding {
    tasks: Vec<tokio::task::JoinHandle<()>>,
    sockets: Vec<PathBuf>,
}

impl Drop for Forwarding {
    fn drop(&mut self) {
        self.tasks.iter().for_each(|task| task.abort());
        for socket in &self.sockets {
            let _ = std::fs::remove_file(socket);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Enroll, PairingCode, PeerFile, pair};
    use tokio::io::AsyncBufReadExt;

    /// Two fake hosts: the work host records each line and answers it, the
    /// terminal host echoes bytes.
    struct FakeHosts {
        dir: tempfile::TempDir,
        lines: Arc<Mutex<Vec<String>>>,
        accepted: Arc<std::sync::atomic::AtomicUsize>,
        reads: std::sync::atomic::AtomicUsize,
    }

    impl FakeHosts {
        fn start() -> Arc<Self> {
            let dir = tempfile::Builder::new()
                .prefix("an-")
                .tempdir_in(tsumugi_sys::local::temp_dir())
                .unwrap();
            let lines = Arc::new(Mutex::new(Vec::new()));
            let accepted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let work = tsumugi_sys::local::Listener::bind(dir.path().join("w")).unwrap();
            let terminal = tsumugi_sys::local::Listener::bind(dir.path().join("t")).unwrap();
            {
                let (lines, accepted) = (lines.clone(), accepted.clone());
                tokio::spawn(async move {
                    while let Ok(stream) = work.accept().await {
                        accepted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let lines = lines.clone();
                        tokio::spawn(async move {
                            let (read, mut write) = tokio::io::split(stream);
                            let mut read = BufReader::new(read).lines();
                            write.write_all(b"{\"hello\":1}\n").await.unwrap();
                            while let Ok(Some(line)) = read.next_line().await {
                                lines.lock().unwrap().push(line.clone());
                                let answer = format!("{{\"echo\":{line}}}\n");
                                if write.write_all(answer.as_bytes()).await.is_err() {
                                    break;
                                }
                            }
                        });
                    }
                });
            }
            {
                let accepted = accepted.clone();
                tokio::spawn(async move {
                    while let Ok(stream) = terminal.accept().await {
                        accepted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        tokio::spawn(async move {
                            let (mut read, mut write) = tokio::io::split(stream);
                            let _ = tokio::io::copy(&mut read, &mut write).await;
                        });
                    }
                });
            }
            Arc::new(Self {
                dir,
                lines,
                accepted,
                reads: Default::default(),
            })
        }
    }

    impl Hosts for FakeHosts {
        fn current(&self) -> Result<HostsNow, String> {
            self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(HostsNow {
                info: b"{\"instance\":\"default\"}".to_vec(),
                work: self.dir.path().join("w"),
                terminal: self.dir.path().join("t"),
            })
        }
    }

    struct Setup {
        server: Identity,
        peers: Arc<PeerFile>,
        pairing: Arc<Pairing>,
        gateway: Arc<Gateway>,
        hosts: Arc<FakeHosts>,
        address: String,
        _state: tempfile::TempDir,
    }

    async fn setup() -> Setup {
        let state = tempfile::tempdir().unwrap();
        let server = Identity::generate().unwrap();
        let peers = Arc::new(PeerFile::open(state.path().join("peers.json")).unwrap());
        let pairing = Arc::new(Pairing::new(server.fingerprint(), peers.clone()));
        let hosts = FakeHosts::start();
        let gateway = Gateway::new(
            &server,
            peers.clone(),
            pairing.clone(),
            hosts.clone(),
            Some(state.path().join("android-apk")),
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        {
            let gateway = gateway.clone();
            tokio::spawn(async move { gateway.listen(listener).await });
        }
        Setup {
            server,
            peers,
            pairing,
            gateway,
            hosts,
            address,
            _state: state,
        }
    }

    fn paired(setup: &Setup) -> (Identity, Remote) {
        let client = Identity::generate().unwrap();
        setup.peers.enroll(client.fingerprint(), "laptop").unwrap();
        let remote = Remote::new(client.clone(), setup.server.fingerprint(), &setup.address);
        (client, remote)
    }

    fn sockets() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::Builder::new()
            .prefix("an-")
            .tempdir_in(tsumugi_sys::local::temp_dir())
            .unwrap();
        let (work, terminal) = (dir.path().join("w"), dir.path().join("t"));
        (dir, work, terminal)
    }

    async fn next_line<R: AsyncBufReadExt + Unpin>(read: &mut R) -> Option<String> {
        let mut line = String::new();
        match tokio::time::timeout(Duration::from_secs(5), read.read_line(&mut line)).await {
            Ok(Ok(0)) | Ok(Err(_)) => None,
            Ok(Ok(_)) => Some(line),
            Err(_) => panic!("no answer"),
        }
    }

    #[tokio::test]
    async fn a_gateway_that_never_finishes_its_info_reply_times_out() {
        let setup = setup().await;
        let (client, _) = paired(&setup);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let remote = Remote::new(client, setup.server.fingerprint(), address);
        let config = server_config(&setup.server, setup.peers.clone()).unwrap();
        let stalled = async {
            let (stream, _) = listener.accept().await.unwrap();
            let (mut stream, _) = crate::accept(config, stream).await.unwrap();
            assert_eq!(stream.read_u8().await.unwrap(), Channel::Info as u8);
            stream.write_all(b"{").await.unwrap();
            stream.flush().await.unwrap();
            tokio::time::pause();
            tokio::time::sleep(HANDSHAKE * 2).await;
            panic!("still waiting for discovery");
        };
        tokio::select! {
            _ = stalled => unreachable!(),
            reply = remote.info() => assert!(matches!(reply, Err(Error::Unreachable(_)))),
        }
    }

    #[tokio::test]
    async fn a_paired_client_sees_the_hosts_identities() {
        let setup = setup().await;
        let (_, remote) = paired(&setup);
        assert_eq!(remote.info().await.unwrap(), b"{\"instance\":\"default\"}");
    }

    #[test]
    fn any_top_level_stop_in_a_valid_request_is_blocked() {
        for line in [
            r#"{"op":"stop"}"#,
            r#"{"op":"\u0073top"}"#,
            r#"{"op":"stop","op":"list"}"#,
            r#"{"op":"list","\u006fp":"stop"}"#,
            r#"{"op":42,"op":"stop","op":null}"#,
        ] {
            assert!(asks_to_stop(line.as_bytes()), "{line}");
        }
        for line in [
            r#"{"op":"list","payload":{"op":"stop"}}"#,
            r#"{"op":["stop"]}"#,
            r#"{"op":false}"#,
            r#"{"op":"stop","bad":}"#,
            r#"{"op":"stop"} trailing"#,
        ] {
            assert!(!asks_to_stop(line.as_bytes()), "{line}");
        }
        let payload = "x".repeat(MAX_LINE - 64);
        for op in ["list", "stop"] {
            let line = format!(r#"{{"payload":"{payload}","op":"{op}"}}"#);
            assert_eq!(asks_to_stop(line.as_bytes()), op == "stop");
        }
    }

    #[tokio::test]
    async fn a_forwarded_work_socket_reaches_the_work_host_but_never_stops_it() {
        // Every operation but stopping is relayed, such as listing the
        // environments the host serves.
        let setup = setup().await;
        let (_, remote) = paired(&setup);
        let (_dir, work, terminal) = sockets();
        let _forwarding = remote.forward(&work, &terminal).unwrap();
        let stream = tsumugi_sys::local::connect(&work).await.unwrap();
        let (read, mut write) = tokio::io::split(stream);
        let mut read = BufReader::new(read);
        assert_eq!(next_line(&mut read).await.unwrap(), "{\"hello\":1}\n");
        write
            .write_all(
                b"{\"op\":\"environments\"}\n{\"op\":\"environment\",\"id\":\"p\"}\n{\"ask\":1}\n",
            )
            .await
            .unwrap();
        assert!(next_line(&mut read).await.unwrap().contains("environments"));
        assert!(next_line(&mut read).await.unwrap().contains("environment"));
        assert!(next_line(&mut read).await.unwrap().contains("ask"));
        write
            .write_all(b"{\"op\":\"stop\"}\n{\"ask\":2}\n")
            .await
            .unwrap();
        assert_eq!(next_line(&mut read).await, None, "the relay ends");
        assert_eq!(
            *setup.hosts.lines.lock().unwrap(),
            vec![
                "{\"op\":\"environments\"}".to_string(),
                "{\"op\":\"environment\",\"id\":\"p\"}".to_string(),
                "{\"ask\":1}".to_string()
            ]
        );
    }

    /// A server on the loopback that echoes what it is sent, and its port.
    async fn echo_server() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let (mut read, mut write) = tokio::io::split(stream);
                    let _ = tokio::io::copy(&mut read, &mut write).await;
                });
            }
        });
        port
    }

    #[tokio::test]
    async fn a_forwarded_port_carries_bytes_to_the_work_machine_s_loopback_and_back() {
        let setup = setup().await;
        let (_, remote) = paired(&setup);
        let served = echo_server().await;
        let forward = remote.forward_port(served).unwrap();
        assert_eq!(forward.remote(), served);
        let mut near = TcpStream::connect(("127.0.0.1", forward.local()))
            .await
            .unwrap();
        let bytes: Vec<u8> = (0..=255).cycle().take(100_000).collect();
        let (mut read, mut write) = near.split();
        let (_, echoed) = tokio::join!(async { write.write_all(&bytes).await.unwrap() }, async {
            let mut back = vec![0; bytes.len()];
            tokio::time::timeout(Duration::from_secs(5), read.read_exact(&mut back))
                .await
                .expect("the echo comes back")
                .unwrap();
            back
        });
        assert_eq!(echoed, bytes);
        drop(forward);
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(3), near.read(&mut [0]))
                .await
                .unwrap()
                .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn a_dropped_port_forward_stops_listening() {
        let setup = setup().await;
        let (_, remote) = paired(&setup);
        let forward = remote.forward_port(echo_server().await).unwrap();
        let local = forward.local();
        assert!(TcpStream::connect(("127.0.0.1", local)).await.is_ok());
        drop(forward);
        let mut closed = false;
        for _ in 0..50 {
            if TcpStream::connect(("127.0.0.1", local)).await.is_err() {
                closed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(closed, "the local port still accepts connections");
    }

    #[tokio::test]
    async fn a_forward_to_a_port_nothing_listens_on_ends_the_connection_and_keeps_listening() {
        let setup = setup().await;
        let (_, remote) = paired(&setup);
        let unused = {
            let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            probe.local_addr().unwrap().port()
        };
        let forward = remote.forward_port(unused).unwrap();
        let mut near = TcpStream::connect(("127.0.0.1", forward.local()))
            .await
            .unwrap();
        let mut buffer = [0u8; 1];
        let read = tokio::time::timeout(Duration::from_secs(5), near.read(&mut buffer))
            .await
            .expect("the connection ends");
        assert!(matches!(read, Ok(0) | Err(_)));
        assert!(
            TcpStream::connect(("127.0.0.1", forward.local()))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn dropping_the_forwarding_closes_open_work_and_terminal_streams() {
        let setup = setup().await;
        let (_, remote) = paired(&setup);
        let (_dir, work, terminal) = sockets();
        let forwarding = remote.forward(&work, &terminal).unwrap();
        let mut work = BufReader::new(tsumugi_sys::local::connect(&work).await.unwrap());
        let mut terminal = tsumugi_sys::local::connect(&terminal).await.unwrap();
        assert!(next_line(&mut work).await.is_some());
        terminal.write_all(b"x").await.unwrap();
        assert_eq!(terminal.read_u8().await.unwrap(), b'x');

        drop(forwarding);
        assert_eq!(next_line(&mut work).await, None);
        assert_eq!(next_line(&mut BufReader::new(terminal)).await, None);
    }

    #[tokio::test]
    async fn a_forwarded_terminal_socket_carries_bytes_both_ways() {
        let setup = setup().await;
        let (_, remote) = paired(&setup);
        let (_dir, work, terminal) = sockets();
        let _forwarding = remote.forward(&work, &terminal).unwrap();
        let stream = tsumugi_sys::local::connect(&terminal).await.unwrap();
        let bytes: Vec<u8> = (0..=255).cycle().take(200_000).collect();
        let (mut read, mut write) = tokio::io::split(stream);
        let (sent, echoed) = tokio::join!(
            async {
                write.write_all(&bytes).await.unwrap();
            },
            async {
                let mut echoed = vec![0; bytes.len()];
                read.read_exact(&mut echoed).await.unwrap();
                echoed
            }
        );
        let () = sent;
        assert_eq!(echoed, bytes);
    }

    #[tokio::test]
    async fn an_unpaired_client_never_reaches_a_host() {
        let setup = setup().await;
        let stranger = Identity::generate().unwrap();
        let remote = Remote::new(stranger, setup.server.fingerprint(), &setup.address);
        assert!(remote.info().await.is_err());
        let (_dir, work, terminal) = sockets();
        let _forwarding = remote.forward(&work, &terminal).unwrap();
        let stream = tsumugi_sys::local::connect(&work).await.unwrap();
        let mut read = BufReader::new(stream);
        assert_eq!(next_line(&mut read).await, None);
        assert_eq!(
            setup
                .hosts
                .accepted
                .load(std::sync::atomic::Ordering::SeqCst),
            0
        );
    }

    #[tokio::test]
    async fn updates_are_served_only_to_paired_clients_without_consulting_the_work_host() {
        let setup = setup().await;
        let (_, remote) = paired(&setup);
        assert_eq!(remote.android_update().await.unwrap(), None);
        let apk = setup._state.path().join("android-apk");
        let body = vec![b'a'; 2 * 64 * 1024 + 17];
        let offer = crate::publish_apk(&apk, 2, body.as_slice()).unwrap();
        let stranger = Remote::new(
            Identity::generate().unwrap(),
            setup.server.fingerprint(),
            &setup.address,
        );
        assert!(stranger.android_update().await.is_err());
        let output = setup._state.path().join("download.apk");
        assert!(
            stranger
                .download_android_update(offer, &output)
                .await
                .is_err()
        );
        assert_eq!(remote.android_update().await.unwrap(), Some(offer));
        remote
            .download_android_update(offer, &output)
            .await
            .unwrap();
        assert_eq!(std::fs::read(output).unwrap(), body);
        assert_eq!(
            setup.hosts.reads.load(std::sync::atomic::Ordering::SeqCst),
            0
        );
    }

    #[tokio::test]
    async fn every_channel_opened_after_revocation_is_refused() {
        for channel in (0..=u8::MAX).filter_map(Channel::from_byte) {
            check_revocation(channel).await;
        }
    }

    async fn check_revocation(channel: Channel) {
        #[derive(Debug)]
        struct Admission {
            paired: std::sync::atomic::AtomicBool,
            verified: tokio::sync::Notify,
        }
        impl Peers for Admission {
            fn admits(&self, _: &Fingerprint) -> bool {
                let paired = self.paired.load(std::sync::atomic::Ordering::SeqCst);
                self.verified.notify_one();
                paired
            }
        }
        let setup = setup().await;
        let (client, _) = paired(&setup);
        let admission = Arc::new(Admission {
            paired: true.into(),
            verified: tokio::sync::Notify::new(),
        });
        let apk = setup._state.path().join("android-apk");
        crate::publish_apk(&apk, 2, &b"apk"[..]).unwrap();
        let gateway = Gateway::new(
            &setup.server,
            admission.clone(),
            setup.pairing.clone(),
            setup.hosts.clone(),
            Some(apk),
        )
        .unwrap();
        let (near, far) = tokio::io::duplex(16 * 1024);
        let serving = tokio::spawn({
            let gateway = gateway.clone();
            async move { gateway.serve(far).await }
        });
        let config = client_config(&client, setup.server.fingerprint()).unwrap();
        let mut stream = crate::connect(config, near).await.unwrap();
        admission.verified.notified().await;
        admission
            .paired
            .store(false, std::sync::atomic::Ordering::SeqCst);
        gateway.disconnect(&client.fingerprint());
        stream.write_u8(channel as u8).await.unwrap();
        stream.flush().await.unwrap();
        drop(stream);
        assert!(
            matches!(serving.await.unwrap(), Err(Error::NotPaired)),
            "{channel:?}"
        );
        assert_eq!(
            setup.hosts.reads.load(std::sync::atomic::Ordering::SeqCst),
            0
        );
        assert!(gateway.live.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn only_the_last_connection_releases_the_peer_watch() {
        let setup = setup().await;
        let peer = setup.server.fingerprint();
        let other = setup.gateway.watch(peer);
        let first = setup.gateway.watch(peer);
        drop(first);
        assert!(setup.gateway.live.lock().unwrap().contains_key(&peer));
        drop(other);
        assert!(setup.gateway.live.lock().unwrap().is_empty());
        setup.gateway.disconnect(&peer);
    }

    #[tokio::test]
    async fn a_download_cannot_switch_to_an_update_published_after_its_offer() {
        let setup = setup().await;
        let (_, remote) = paired(&setup);
        let apk = setup._state.path().join("android-apk");
        crate::publish_apk(&apk, 2, &b"first"[..]).unwrap();
        let offer = remote.android_update().await.unwrap().unwrap();
        crate::publish_apk(&apk, 3, &b"second"[..]).unwrap();
        let output = setup._state.path().join("download.apk");
        assert!(
            remote
                .download_android_update(offer, &output)
                .await
                .is_err()
        );
        assert!(!output.exists());
    }

    #[tokio::test]
    async fn a_client_refuses_a_gateway_with_another_key() {
        let setup = setup().await;
        let (client, _) = paired(&setup);
        let elsewhere = Identity::generate().unwrap().fingerprint();
        let remote = Remote::new(client, elsewhere, &setup.address);
        assert!(remote.info().await.is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn an_address_no_one_answers_is_reported_as_unreachable() {
        let client = Identity::generate().unwrap();
        let server = Identity::generate().unwrap().fingerprint();
        // TEST-NET-1 is never routed, so the connection neither succeeds nor
        // is refused.
        let remote = Remote::new(client, server, "192.0.2.1:47130");
        let error = remote.info().await.unwrap_err();
        assert!(
            matches!(&error, Error::Unreachable(address) if address == "192.0.2.1:47130"),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn revoking_a_client_ends_its_connections_and_refuses_new_ones() {
        let setup = setup().await;
        let (client, remote) = paired(&setup);
        let (_dir, work, terminal) = sockets();
        let _forwarding = remote.forward(&work, &terminal).unwrap();
        let stream = tsumugi_sys::local::connect(&work).await.unwrap();
        let mut read = BufReader::new(stream);
        assert!(next_line(&mut read).await.is_some());
        assert!(setup.peers.revoke(&client.fingerprint()).unwrap());
        setup.gateway.disconnect(&client.fingerprint());
        assert_eq!(next_line(&mut read).await, None);
        assert!(remote.info().await.is_err());
    }

    #[tokio::test]
    async fn a_client_paired_through_the_gateway_reaches_the_hosts() {
        let setup = setup().await;
        setup.pairing.open(Duration::from_secs(60));
        let client = Identity::generate().unwrap();
        let code = PairingCode::generate();
        let asking = {
            let (client, code, address) = (client.clone(), code.clone(), setup.address.clone());
            tokio::spawn(async move {
                let stream = TcpStream::connect(address).await.unwrap();
                pair(&client, stream, "laptop", &code, || {}).await
            })
        };
        let request = loop {
            if let Some(request) = setup.pairing.requests().pop() {
                break request;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        setup.pairing.approve(request.id, code).await.unwrap();
        let server = asking.await.unwrap().unwrap();
        assert_eq!(server, setup.server.fingerprint());
        let remote = Remote::new(client, server, &setup.address);
        assert_eq!(remote.info().await.unwrap(), b"{\"instance\":\"default\"}");
    }
}
