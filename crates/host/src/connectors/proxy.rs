//! A local MCP server that stands between an agent and a connector's remote
//! one, for the agents whose MCP clients can name a remote server only with
//! headers fixed for the run: it speaks MCP over its standard input and
//! output, and sends each message on to the remote server with the access
//! token as it is at that moment, renewed when it is about to end.
//!
//! It carries what a client of one request and one reply needs of Streamable
//! HTTP: the session the server opens, the protocol version it agrees to, and
//! replies sent as one JSON message or as a stream of them. It listens for
//! nothing the server says unasked.
use std::io::{BufRead, Write};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use serde_json::{Value, json};

/// How long a request may take, a tool's work included, in seconds.
const MAX_SECONDS: u32 = 300;

/// What the server has set up with this client so far.
#[derive(Default)]
struct Link {
    session: Option<String>,
    version: Option<String>,
}

/// What the server answered to one message.
struct Reply {
    status: u16,
    session: Option<String>,
    streamed: bool,
    body: String,
}

/// Carry the messages read from `input`, one JSON message to a line, to the
/// server at `url`, and write what it answers to `output`, a line to a
/// message. `token` gives the access token to send now. Returns when `input`
/// ends and every message has been answered.
pub(crate) fn pump(
    url: &str,
    token: &(dyn Fn() -> Result<String, String> + Sync),
    input: impl BufRead,
    output: impl Write + Send,
) {
    let output = Mutex::new(output);
    let link = Mutex::new(Link::default());
    let (output, link) = (&output, &link);
    std::thread::scope(|scope| {
        for line in input.lines().map_while(Result::ok) {
            if line.trim().is_empty() {
                continue;
            }
            // Messages go on together, so a tool that takes long does not
            // hold back the cancellation of another.
            scope.spawn(move || {
                let lines = relay(url, token, link, &line);
                let mut out = output.lock().unwrap_or_else(|e| e.into_inner());
                for line in lines {
                    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                        break;
                    }
                }
            });
        }
    });
}

/// The lines to write for one message of the client. A message that wants
/// an answer gets one even when the server cannot give it, an error saying
/// why; one that does not is let go.
fn relay(
    url: &str,
    token: &(dyn Fn() -> Result<String, String> + Sync),
    link: &Mutex<Link>,
    line: &str,
) -> Vec<String> {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    let id = message.get("id").filter(|id| !id.is_null()).cloned();
    let fail = |why: String| id.iter().map(|id| error_reply(id, &why)).collect();
    let token = match token() {
        Ok(token) => token,
        Err(why) => return fail(why),
    };
    let (session, version) = {
        let link = link.lock().unwrap_or_else(|e| e.into_inner());
        (link.session.clone(), link.version.clone())
    };
    let reply = match post(url, &token, session.as_deref(), version.as_deref(), line) {
        Ok(reply) => reply,
        Err(why) => return fail(why),
    };
    if let Some(session) = reply.session.clone() {
        link.lock().unwrap_or_else(|e| e.into_inner()).session = Some(session);
    }
    if !(200..300).contains(&reply.status) {
        return fail(match reply.status {
            401 | 403 => {
                "The service refused the sign-in: sign in again with `tsumugi bot connector login`"
                    .into()
            }
            404 if session.is_some() => "The service ended this session: restart the agent".into(),
            status => format!("The service answered HTTP {status}"),
        });
    }
    let messages = messages_of(&reply);
    if message["method"] == "initialize"
        && let Some(version) = messages
            .iter()
            .find_map(|m| m["result"]["protocolVersion"].as_str().map(str::to_owned))
    {
        link.lock().unwrap_or_else(|e| e.into_inner()).version = Some(version);
    }
    messages.iter().map(Value::to_string).collect()
}

fn error_reply(id: &Value, why: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": why}}).to_string()
}

/// The JSON messages a reply carries.
fn messages_of(reply: &Reply) -> Vec<Value> {
    if !reply.streamed {
        return serde_json::from_str(&reply.body).into_iter().collect();
    }
    let (mut messages, mut data) = (Vec::new(), Vec::<&str>::new());
    let mut flush = |data: &mut Vec<&str>| {
        if let Ok(message) = serde_json::from_str(&data.join("\n")) {
            messages.push(message);
        }
        data.clear();
    };
    for line in reply.body.lines() {
        if let Some(value) = line.strip_prefix("data:") {
            data.push(value.strip_prefix(' ').unwrap_or(value));
        } else if line.is_empty() && !data.is_empty() {
            flush(&mut data);
        }
    }
    if !data.is_empty() {
        flush(&mut data);
    }
    messages
}

/// A value of curl's configuration file, which it reads from standard input
/// so that the token is in no command line.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Send `body` to `url` with `curl`, and answer with what came back.
fn post(
    url: &str,
    token: &str,
    session: Option<&str>,
    version: Option<&str>,
    body: &str,
) -> Result<Reply, String> {
    if !(url.starts_with("https://") || url.starts_with("http://127.0.0.1")) {
        return Err("A connector is reached only over https".into());
    }
    if body.contains(['\n', '\r']) {
        return Err("A message is one line".into());
    }
    let mut config = format!(
        "silent\nshow-error\ninclude\nmax-time = {MAX_SECONDS}\nrequest = \"POST\"\nurl = {}\n\
         header = \"Content-Type: application/json\"\nheader = \"Accept: application/json, text/event-stream\"\n\
         header = {}\n",
        quoted(url),
        quoted(&format!("Authorization: Bearer {token}")),
    );
    if let Some(session) = session {
        config.push_str(&format!(
            "header = {}\n",
            quoted(&format!("Mcp-Session-Id: {session}"))
        ));
    }
    if let Some(version) = version {
        config.push_str(&format!(
            "header = {}\n",
            quoted(&format!("MCP-Protocol-Version: {version}"))
        ));
    }
    config.push_str(&format!("data-binary = {}\n", quoted(body)));
    let mut child = Command::new("curl")
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Cannot run curl, which a connector needs: {e}"))?;
    child
        .stdin
        .take()
        .ok_or("curl has no input")?
        .write_all(config.as_bytes())
        .map_err(|e| e.to_string())?;
    let done = child.wait_with_output().map_err(|e| e.to_string())?;
    if !done.status.success() {
        return Err(format!(
            "curl failed: {}",
            String::from_utf8_lossy(&done.stderr).trim()
        ));
    }
    parsed(&String::from_utf8_lossy(&done.stdout))
}

/// A reply as `curl --include` prints it: the head of each response it went
/// through, such as a `100 Continue`, and the last one's body.
fn parsed(text: &str) -> Result<Reply, String> {
    let mut rest = text;
    loop {
        let (head, after) = rest
            .split_once("\r\n\r\n")
            .ok_or("The service's answer was not understood")?;
        let status = head
            .lines()
            .next()
            .and_then(|status| status.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .ok_or("The service's answer was not understood")?;
        if status / 100 == 1 {
            rest = after;
            continue;
        }
        let header = |name: &str| {
            head.lines().skip(1).find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.trim()
                    .eq_ignore_ascii_case(name)
                    .then(|| value.trim().to_owned())
            })
        };
        return Ok(Reply {
            status,
            session: header("mcp-session-id"),
            streamed: header("content-type").is_some_and(|kind| kind.contains("text/event-stream")),
            body: after.to_owned(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Read};
    use std::net::TcpListener;
    use std::sync::{Arc, atomic::AtomicUsize, atomic::Ordering};

    /// What a request of the proxy looked like to the server.
    struct Seen {
        head: String,
        body: String,
    }

    fn http(status: &str, headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    /// A server that answers each request with the next of `replies`, one
    /// connection each.
    fn server(replies: Vec<String>) -> (String, Arc<Mutex<Vec<Seen>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = seen.clone();
        std::thread::spawn(move || {
            for reply in replies {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    head.push_str(&line);
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                kept.lock().unwrap().push(Seen {
                    head,
                    body: String::from_utf8(body).unwrap(),
                });
                let mut stream = stream;
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        (url, seen)
    }

    /// The lines `pump` writes for `lines`, which it is given one at a time
    /// so that each is answered before the next is sent.
    fn pumped(
        url: &str,
        token: &(dyn Fn() -> Result<String, String> + Sync),
        lines: &[&str],
    ) -> Vec<String> {
        let mut written = Vec::new();
        for line in lines {
            let mut out = Vec::new();
            pump(url, token, format!("{line}\n").as_bytes(), &mut out);
            written.extend(String::from_utf8(out).unwrap().lines().map(str::to_owned));
        }
        written
    }

    #[test]
    fn a_message_goes_to_the_server_with_the_token_of_that_moment_and_its_reply_comes_back() {
        let reply = r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18"}}"#;
        let (url, seen) = server(vec![
            http(
                "200 OK",
                "Content-Type: application/json\r\nMcp-Session-Id: s-1\r\n",
                reply,
            ),
            http("200 OK", "Content-Type: application/json\r\n", reply),
        ]);
        let counted = AtomicUsize::new(0);
        let token = || Ok(format!("t{}", counted.fetch_add(1, Ordering::SeqCst)));
        let input = r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#;
        let out = pumped(&url, &token, &[input, input]);
        let said = |line: &String| serde_json::from_str::<Value>(line).unwrap();
        let expected = said(&reply.into());
        assert_eq!(
            out.iter().map(said).collect::<Vec<_>>(),
            [expected.clone(), expected]
        );
        let seen = seen.lock().unwrap();
        // Each message is sent with the token as it is when it is sent.
        assert!(
            seen[0].head.contains("Authorization: Bearer t0"),
            "{}",
            seen[0].head
        );
        assert!(
            seen[1].head.contains("Authorization: Bearer t1"),
            "{}",
            seen[1].head
        );
        assert!(seen[0].head.contains("application/json, text/event-stream"));
        assert!(!seen[0].head.to_lowercase().contains("mcp-session-id"));
        assert_eq!(seen[0].body, input);
    }

    #[test]
    fn the_session_and_protocol_version_the_server_chose_go_with_the_messages_after() {
        let first = r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18"}}"#;
        let (url, seen) = server(vec![
            http(
                "200 OK",
                "Content-Type: application/json\r\nMcp-Session-Id: s-1\r\n",
                first,
            ),
            http("202 Accepted", "", ""),
            http(
                "200 OK",
                "Content-Type: application/json\r\n",
                r#"{"jsonrpc":"2.0","id":2,"result":{}}"#,
            ),
        ]);
        let token = || Ok("t".to_owned());
        let link = Mutex::new(Link::default());
        for line in [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        ] {
            relay(&url, &token, &link, line);
        }
        let seen = seen.lock().unwrap();
        for later in &seen[1..] {
            assert!(later.head.contains("Mcp-Session-Id: s-1"), "{}", later.head);
            assert!(
                later.head.contains("MCP-Protocol-Version: 2025-06-18"),
                "{}",
                later.head
            );
        }
    }

    #[test]
    fn a_notification_is_let_go_without_an_answer() {
        let (url, _) = server(vec![http("202 Accepted", "", "")]);
        let out = pumped(
            &url,
            &|| Ok("t".into()),
            &[r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#],
        );
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn a_reply_streamed_as_events_is_written_one_message_to_a_line() {
        let stream = "event: message\r\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\r\n\r\ndata: {\"jsonrpc\":\"2.0\",\r\ndata: \"id\":7,\"result\":{}}\r\n\r\n";
        let (url, _) = server(vec![http(
            "200 OK",
            "Content-Type: text/event-stream\r\n",
            stream,
        )]);
        let out = pumped(
            &url,
            &|| Ok("t".into()),
            &[r#"{"jsonrpc":"2.0","id":7,"method":"tools/call"}"#],
        );
        let messages: Vec<Value> = out
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            messages,
            [
                serde_json::json!({"jsonrpc": "2.0", "method": "notifications/progress"}),
                serde_json::json!({"jsonrpc": "2.0", "id": 7, "result": {}}),
            ]
        );
    }

    #[test]
    fn a_request_the_server_refuses_or_cannot_be_asked_is_answered_with_an_error_and_never_the_token()
     {
        let (url, _) = server(vec![http("401 Unauthorized", "", "no")]);
        let out = pumped(
            &url,
            &|| Ok("secret-token".into()),
            &[r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#],
        );
        let error: Value = serde_json::from_str(&out[0]).unwrap();
        assert_eq!(error["id"], 3);
        assert!(
            error["error"]["message"]
                .as_str()
                .unwrap()
                .contains("connector login")
        );
        assert!(!out[0].contains("secret-token"));
        let out = pumped(
            &url,
            &|| Err("Slack is not signed in".into()),
            &[
                r#"{"jsonrpc":"2.0","id":"a","method":"tools/list"}"#,
                r#"{"jsonrpc":"2.0","method":"notifications/cancelled"}"#,
            ],
        );
        assert_eq!(out.len(), 1, "only the request is answered: {out:?}");
        let error: Value = serde_json::from_str(&out[0]).unwrap();
        assert_eq!(error["id"], "a");
        assert_eq!(error["error"]["message"], "Slack is not signed in");
    }

    #[test]
    fn a_connector_is_reached_only_over_https_and_a_token_is_never_put_in_a_command_line() {
        assert!(post("http://example.com/mcp", "t", None, None, "{}").is_err());
        assert_eq!(quoted(r#"a"b\c"#), r#""a\"b\\c""#);
        assert!(post("https://x.test/mcp", "t", None, None, "a\nb").is_err());
    }

    #[test]
    fn a_reply_after_an_interim_one_is_read_from_its_own_head() {
        let reply = parsed("HTTP/1.1 100 Continue\r\n\r\nHTTP/2 200\r\nMCP-Session-ID: s\r\ncontent-type: application/json\r\n\r\n{}").unwrap();
        assert_eq!(
            (reply.status, reply.session.as_deref(), reply.body.as_str()),
            (200, Some("s"), "{}")
        );
        assert!(parsed("not http").is_err());
    }
}
