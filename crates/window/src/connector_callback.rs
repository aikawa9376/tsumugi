//! The page a connector's service redirects the browser to once the user
//! agrees: a listener on the loopback addresses that hands the address it was
//! reached at to the sign-in, so the user need not copy it.
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

/// The port of the redirect address the services are given.
pub(crate) const PORT: u16 = 47293;

/// How long the listener waits for the redirect.
pub(crate) const WAIT: Duration = Duration::from_secs(600);

/// How long a client may take to send its request.
const READ: Duration = Duration::from_secs(5);

/// The longest request head read: a redirect carries a code and a state.
const HEAD: usize = 16 * 1024;

/// No loopback address could be listened on at the port: another program has
/// it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Busy;

/// Why a listener gave no redirect.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    TimedOut,
    Stopped,
}

/// A listener for the redirect of one login. Dropping it stops listening and
/// releases the port.
pub(crate) struct Listener {
    // Read where a test picks the port: the sign-in always listens on [`PORT`].
    #[cfg_attr(not(test), expect(dead_code))]
    port: u16,
    found: mpsc::Receiver<String>,
    // Aborted with the listener: its tasks hold the sockets.
    _tasks: JoinSet<()>,
}

/// Bind before launching the browser so a fast redirect cannot outrun us.
pub(crate) async fn open(url: &str) -> Option<Listener> {
    let listener = match state_of(url) {
        Some(state) => listen(PORT, state).await.ok(),
        None => None,
    };
    crate::bridge::open_args([url]);
    listener
}

/// Listen for the redirect of the login whose state is `state`, on `port` of
/// 127.0.0.1 and of ::1. Either is enough; none is [`Busy`]. A `port` of 0
/// takes one the system picks, for tests.
pub(crate) async fn listen(port: u16, state: String) -> Result<Listener, Busy> {
    let v4 = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        .await
        .ok();
    let port = match &v4 {
        Some(socket) => socket.local_addr().map_or(port, |a| a.port()),
        None => port,
    };
    let v6 = TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, port)))
        .await
        .ok();
    if v4.is_none() && v6.is_none() {
        return Err(Busy);
    }
    let port = match (&v4, &v6) {
        (None, Some(socket)) => socket.local_addr().map_or(port, |a| a.port()),
        _ => port,
    };
    let (found, receive) = mpsc::channel(1);
    let mut tasks = JoinSet::new();
    for socket in [v4, v6].into_iter().flatten() {
        tasks.spawn(accept(socket, port, state.clone(), found.clone()));
    }
    Ok(Listener {
        port,
        found: receive,
        _tasks: tasks,
    })
}

impl Listener {
    /// The port listened on.
    #[cfg(test)]
    pub(crate) fn port(&self) -> u16 {
        self.port
    }

    /// The address the service redirected to, once, or why none came within
    /// `wait`. The port is released when this returns.
    pub(crate) async fn redirected(mut self, wait: Duration) -> Result<String, Ended> {
        match tokio::time::timeout(wait, self.found.recv()).await {
            Ok(Some(address)) => Ok(address),
            Ok(None) => Err(Ended::Stopped),
            Err(_) => Err(Ended::TimedOut),
        }
    }
}

async fn accept(socket: TcpListener, port: u16, state: String, found: mpsc::Sender<String>) {
    while let Ok((stream, _)) = socket.accept().await {
        tokio::spawn(serve(stream, port, state.clone(), found.clone()));
    }
}

async fn serve(mut stream: TcpStream, port: u16, state: String, found: mpsc::Sender<String>) {
    let Ok(Some(target)) = tokio::time::timeout(READ, request_target(&mut stream)).await else {
        return;
    };
    let reply = match judge(&target, &state) {
        Verdict::Redirect { page } => {
            // A second redirect finds the first not taken yet: it is dropped.
            let _ = found.try_send(format!("http://localhost:{port}{target}"));
            response("200 OK", &page)
        }
        Verdict::Another => response(
            "400 Bad Request",
            &page(
                "Not this sign-in",
                "This address does not belong to the sign-in under way.",
            ),
        ),
        Verdict::NotFound => response("404 Not Found", &page("Not found", "Nothing is here.")),
    };
    let _ = stream.write_all(reply.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// The target of the GET request on `stream`, or none when it is not one.
async fn request_target(stream: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < HEAD {
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => head.extend_from_slice(&chunk[..n]),
        }
    }
    let head = String::from_utf8_lossy(&head);
    let mut line = head.lines().next()?.split(' ');
    (line.next()? == "GET").then(|| line.next().map(str::to_owned))?
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    /// The redirect of this login, with the page the browser is shown.
    Redirect {
        page: String,
    },
    /// A redirect of another login, or one that says nothing.
    Another,
    NotFound,
}

/// What a request for `target` is, as the login of `state` sees it.
fn judge(target: &str, state: &str) -> Verdict {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/callback" {
        return Verdict::NotFound;
    }
    let query = query.split('#').next().unwrap_or("");
    let param = |name: &str| {
        query.split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (key == name).then(|| decode(value))
        })
    };
    if param("state").as_deref() != Some(state) {
        return Verdict::Another;
    }
    if let Some(error) = param("error") {
        let why = param("error_description").unwrap_or(error);
        return Verdict::Redirect {
            page: page("Sign-in failed", &format!("The service refused it: {why}")),
        };
    }
    if param("code").is_none() {
        return Verdict::Another;
    }
    Verdict::Redirect {
        page: page("Signed in", "Sign-in complete. You can close this tab."),
    }
}

/// The state of the login that the address `authorize_url` begins.
pub(crate) fn state_of(authorize_url: &str) -> Option<String> {
    let (_, query) = authorize_url.split_once('?')?;
    query
        .split('#')
        .next()?
        .split('&')
        .find_map(|pair| pair.strip_prefix("state="))
        .map(decode)
}

/// `text` with its percent escapes and plus signs undone.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'+' => out.push(b' '),
            b'%' if at + 2 < bytes.len()
                && let (Some(high), Some(low)) = (hex(bytes[at + 1]), hex(bytes[at + 2])) =>
            {
                out.push(high * 16 + low);
                at += 2;
            }
            byte => out.push(byte),
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).map(|d| d as u8)
}

fn page(title: &str, text: &str) -> String {
    let (title, text) = (escaped(title), escaped(text));
    format!(
        "<!doctype html><meta charset=\"utf-8\"><title>{title}</title>\
         <body style=\"font-family:sans-serif;margin:4em auto;max-width:32em\">\
         <h1>{title}</h1><p>{text}</p></body>"
    )
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn response(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the browser sees of `GET target` on `port`: its status line and
    /// its page.
    async fn get(port: u16, target: &str) -> (String, String) {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        stream
            .write_all(format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).await.unwrap();
        let (head, body) = reply.split_once("\r\n\r\n").unwrap();
        (head.lines().next().unwrap().to_owned(), body.to_owned())
    }

    async fn waiting(state: &str) -> Listener {
        listen(0, state.to_owned()).await.expect("a free port")
    }

    #[tokio::test]
    async fn the_redirect_on_the_loopback_port_is_read_for_its_code_and_state() {
        let listener = waiting("s1").await;
        let port = listener.port();
        let wait = tokio::spawn(listener.redirected(Duration::from_secs(5)));
        let (status, page) = get(port, "/callback?code=a%2Fb&state=s1").await;
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert!(page.contains("You can close this tab"));
        assert_eq!(
            wait.await.unwrap().unwrap(),
            format!("http://localhost:{port}/callback?code=a%2Fb&state=s1"),
        );
    }

    #[tokio::test]
    async fn a_redirect_with_another_state_is_ignored_and_the_listener_goes_on_waiting() {
        let listener = waiting("mine").await;
        let port = listener.port();
        let wait = tokio::spawn(listener.redirected(Duration::from_secs(5)));
        for target in [
            "/callback?code=c&state=other",
            "/callback?code=c",
            "/callback?state=mine",
            "/callback?error=access_denied&state=other",
        ] {
            assert_eq!(
                get(port, target).await.0,
                "HTTP/1.1 400 Bad Request",
                "{target}"
            );
        }
        assert_eq!(get(port, "/favicon.ico").await.0, "HTTP/1.1 404 Not Found");
        assert!(!wait.is_finished(), "nothing ended the wait");
        get(port, "/callback?code=c&state=mine").await;
        assert!(wait.await.unwrap().unwrap().ends_with("code=c&state=mine"));
    }

    #[tokio::test]
    async fn a_redirect_that_carries_an_error_ends_the_login_with_it() {
        let listener = waiting("s1").await;
        let port = listener.port();
        let wait = tokio::spawn(listener.redirected(Duration::from_secs(5)));
        let (status, page) = get(
            port,
            "/callback?error=access_denied&error_description=No+%3Cthanks%3E&state=s1",
        )
        .await;
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert!(
            page.contains("No &lt;thanks&gt;"),
            "the reason, escaped: {page}"
        );
        assert!(wait.await.unwrap().unwrap().contains("error=access_denied"));
    }

    /// Whether `port` can be bound again, as it is released a moment after
    /// its listener is dropped.
    async fn released(port: u16) -> bool {
        for _ in 0..100 {
            if TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.is_ok() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }

    #[tokio::test]
    async fn cancelling_the_login_releases_the_port() {
        let listener = waiting("s1").await;
        let port = listener.port();
        assert!(
            TcpListener::bind((Ipv4Addr::LOCALHOST, port))
                .await
                .is_err()
        );
        let wait = tokio::spawn(listener.redirected(Duration::from_secs(60)));
        tokio::task::yield_now().await;
        wait.abort();
        assert!(released(port).await);
    }

    #[tokio::test]
    async fn the_port_is_released_after_a_redirect_and_after_the_wait_runs_out() {
        let listener = waiting("s1").await;
        let port = listener.port();
        assert_eq!(
            listener.redirected(Duration::from_millis(20)).await,
            Err(Ended::TimedOut)
        );
        assert!(released(port).await);
        let listener = waiting("s1").await;
        let port = listener.port();
        let wait = tokio::spawn(listener.redirected(Duration::from_secs(5)));
        get(port, "/callback?code=c&state=s1").await;
        wait.await.unwrap().unwrap();
        assert!(released(port).await);
    }

    #[tokio::test]
    async fn a_busy_port_leaves_the_paste_field_to_finish_the_login() {
        let taken = listen(0, "s1".into()).await.unwrap();
        // Both loopback addresses are taken once the one listener holds the
        // port on each; where ::1 is missing, 127.0.0.1 alone is.
        let busy = listen(taken.port(), "s1".into()).await;
        assert!(matches!(busy, Err(Busy)));
    }

    #[test]
    fn the_state_of_a_login_is_read_from_the_address_that_begins_it() {
        assert_eq!(
            state_of("https://x.example/auth?client_id=1&state=a%2Bb&scope=s").as_deref(),
            Some("a+b")
        );
        assert_eq!(state_of("https://x.example/auth?client_id=1"), None);
        assert_eq!(state_of("not an address"), None);
    }

    #[test]
    fn percent_escapes_are_undone_and_stray_percents_kept() {
        assert_eq!(decode("a%2Fb+c%E3%81%82"), "a/b cあ");
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%zz%4"), "%zz%4");
    }
}
