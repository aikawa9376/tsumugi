//! Which listening ports serve web pages, asked of each once.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout, timeout_at};
use tsumugi_model::Port;

/// How long a read of the ports waits for those it asks for the first time.
/// One that answers later is listed by a later read.
const WAIT: Duration = Duration::from_millis(500);
/// How long a port has to answer. A development server may build its first
/// page before it does.
const ANSWER: Duration = Duration::from_secs(10);

enum Verdict {
    Asked(JoinHandle<bool>),
    Web(bool),
}

/// What each port answered, by the session it was read for and the port's
/// key, which names the process that listens.
#[derive(Default)]
pub(crate) struct Verdicts(HashMap<(String, String), Verdict>);

impl Verdicts {
    /// The web servers among the ports read of each session. A port is asked
    /// when it is first read and not again while it stays listed.
    pub async fn web(&mut self, read: Vec<(String, Vec<Port>)>) -> Vec<(String, Vec<Port>)> {
        self.0.retain(|(of, key), _| {
            read.iter()
                .filter(|(session, _)| session == of)
                .all(|(_, ports)| ports.iter().any(|p| p.key == *key))
        });
        let mut until = Instant::now();
        for (session, ports) in &read {
            for port in ports {
                self.0
                    .entry((session.clone(), port.key.clone()))
                    .or_insert_with(|| {
                        until = Instant::now() + WAIT;
                        Verdict::Asked(tokio::spawn(serves_web(port.host.clone(), port.port)))
                    });
            }
        }
        let mut listed = Vec::with_capacity(read.len());
        for (session, ports) in read {
            let mut web = Vec::new();
            for port in ports {
                let key = (session.clone(), port.key.clone());
                if let Some(verdict) = self.0.get_mut(&key)
                    && verdict.is_web(until).await
                {
                    web.push(port);
                }
            }
            listed.push((session, web));
        }
        listed
    }
}

impl Verdict {
    /// Whether the port answered as a web server, which one that has not
    /// answered by `until` did not yet.
    async fn is_web(&mut self, until: Instant) -> bool {
        if let Self::Asked(answer) = self
            && let Ok(answer) = timeout_at(until, answer).await
        {
            *self = Self::Web(answer.unwrap_or(false));
        }
        matches!(self, Self::Web(true))
    }
}

/// Whether what listens on `port` of `host` answers a request with an HTTP
/// status, whichever it is.
async fn serves_web(host: String, port: u16) -> bool {
    timeout(ANSWER, async {
        let mut stream = connect(&host, port).await?;
        let request =
            format!("HEAD / HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.ok()?;
        let mut start = Vec::new();
        stream
            .take(STATUS as u64)
            .read_to_end(&mut start)
            .await
            .ok()?;
        Some(status_line(&start))
    })
    .await
    .ok()
    .flatten()
    .unwrap_or(false)
}

/// A connection to `host`, an address of this machine or `localhost`, which
/// is either loopback.
async fn connect(host: &str, port: u16) -> Option<TcpStream> {
    let addresses = match host.parse::<IpAddr>() {
        Ok(address) => vec![address],
        Err(_) => vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()],
    };
    for address in addresses {
        if let Ok(stream) = TcpStream::connect(SocketAddr::new(address, port)).await {
            return Some(stream);
        }
    }
    None
}

/// The length of `HTTP/1.1 200`.
const STATUS: usize = 12;

/// Whether an answer that starts with `start` starts with an HTTP status
/// line.
fn status_line(start: &[u8]) -> bool {
    matches!(
        start.get(..STATUS),
        Some([b'H', b'T', b'T', b'P', b'/', b'1', b'.', b'0'..=b'9', b' ', code @ ..])
            if code.iter().all(u8::is_ascii_digit)
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::net::TcpListener;
    use tokio::sync::Notify;

    use super::*;

    /// Whether the client on `port` is this process. A work host that runs on
    /// this machine asks each new port under a session you look at just the same.
    #[cfg(target_os = "linux")]
    fn own(port: u16) -> bool {
        let local = format!(":{port:04X}");
        let table = std::fs::read_to_string("/proc/self/net/tcp").unwrap();
        let socket = table.lines().skip(1).find_map(|line| {
            let mut fields = line.split_whitespace().skip(1);
            fields.next()?.ends_with(&local).then_some(())?;
            fields.nth(7).map(|inode| format!("socket:[{inode}]"))
        });
        let Some(socket) = socket else { return false };
        std::fs::read_dir("/proc/self/fd").unwrap().any(|fd| {
            fd.and_then(|fd| std::fs::read_link(fd.path()))
                .is_ok_and(|link| link.as_os_str() == socket.as_str())
        })
    }

    #[cfg(not(target_os = "linux"))]
    fn own(_: u16) -> bool {
        true
    }

    /// A server that says `answer` to each request of this process once
    /// `ready`, and how often this process connected to it.
    async fn server(answer: &'static str, ready: Arc<Notify>) -> (Port, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        tokio::spawn(async move {
            loop {
                let (mut stream, client) = listener.accept().await.unwrap();
                if !own(client.port()) {
                    continue;
                }
                count.fetch_add(1, Ordering::SeqCst);
                let ready = ready.clone();
                tokio::spawn(async move {
                    let mut request = [0; 1024];
                    let _ = stream.read(&mut request).await;
                    ready.notified().await;
                    let _ = stream.write_all(answer.as_bytes()).await;
                });
            }
        });
        (listed(port, 7), asked)
    }

    fn ready() -> Arc<Notify> {
        let ready = Arc::new(Notify::new());
        ready.notify_one();
        ready
    }

    fn listed(port: u16, pid: u32) -> Port {
        Port {
            key: format!("\0port:{port}:{pid}"),
            port,
            host: "localhost".into(),
            ..Port::default()
        }
    }

    async fn numbers(verdicts: &mut Verdicts, ports: &[&Port]) -> Vec<u16> {
        let read = vec![("a".to_string(), ports.iter().copied().cloned().collect())];
        let mut web = verdicts.web(read).await;
        assert_eq!(web.len(), 1, "a session stays listed without a port");
        web.remove(0).1.into_iter().map(|p| p.port).collect()
    }

    #[tokio::test]
    async fn only_ports_that_answer_with_an_http_status_are_web() {
        let (page, _) = server("HTTP/1.1 200 OK\r\n\r\n", ready()).await;
        let (error, _) = server("HTTP/1.0 404 Not Found\r\n\r\n", ready()).await;
        let (adb, _) = server("FAIL0010unknown", ready()).await;
        let (closes, _) = server("", ready()).await;
        let gone = listed(1, 7);
        let mut verdicts = Verdicts::default();
        assert_eq!(
            numbers(&mut verdicts, &[&page, &error, &adb, &closes, &gone]).await,
            [page.port, error.port]
        );
    }

    #[tokio::test]
    async fn a_port_is_asked_once_while_the_same_process_listens() {
        let (web, web_asked) = server("HTTP/1.1 200 OK\r\n\r\n", ready()).await;
        let (other, other_asked) = server("nothing", ready()).await;
        let mut verdicts = Verdicts::default();
        for _ in 0..3 {
            assert_eq!(numbers(&mut verdicts, &[&web, &other]).await, [web.port]);
        }
        // A busy machine lets a server hear its question only after the reads.
        let heard = async {
            while other_asked.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(5), heard).await;
        assert_eq!(web_asked.load(Ordering::SeqCst), 1);
        assert_eq!(other_asked.load(Ordering::SeqCst), 1);
    }

    /// Reads until `port` is listed: a busy machine answers a later read.
    async fn listed_in_time(verdicts: &mut Verdicts, port: &Port) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while numbers(verdicts, &[port]).await != [port.port] {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the answer is taken in by a later read");
    }

    #[tokio::test]
    async fn a_port_another_process_takes_or_that_listens_anew_is_asked_again() {
        let ready = Arc::new(Notify::new());
        let (first, asked) = server("HTTP/1.1 200 OK\r\n\r\n", ready.clone()).await;
        let mut verdicts = Verdicts::default();
        for (port, times) in [(listed(first.port, 8), 1), (first.clone(), 2)] {
            ready.notify_one();
            listed_in_time(&mut verdicts, &port).await;
            assert_eq!(asked.load(Ordering::SeqCst), times);
        }
        assert!(numbers(&mut verdicts, &[]).await.is_empty());
        ready.notify_one();
        listed_in_time(&mut verdicts, &first).await;
        assert_eq!(asked.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn a_slow_server_is_listed_once_it_answers_without_being_asked_again() {
        let ready = Arc::new(Notify::new());
        let (slow, asked) = server("HTTP/1.1 200 OK\r\n\r\n", ready.clone()).await;
        let mut verdicts = Verdicts::default();
        assert!(numbers(&mut verdicts, &[&slow]).await.is_empty());
        ready.notify_one();
        listed_in_time(&mut verdicts, &slow).await;
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_status_line_is_told_from_any_other_first_bytes() {
        for (bytes, web) in [
            ("HTTP/1.1 200 OK", true),
            ("HTTP/1.0 501", true),
            ("HTTP/1.1 2x0 OK", false),
            ("HTTP/1.1", false),
            ("SSH-2.0-OpenSSH", false),
            ("", false),
        ] {
            assert_eq!(status_line(bytes.as_bytes()), web, "{bytes:?}");
        }
    }
}
