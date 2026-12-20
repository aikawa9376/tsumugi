use std::cell::RefCell;
use std::collections::VecDeque;

use super::*;
use crate::connectors::proxy::fake;
use crate::mcp_servers::fixture::*;
use tsumugi_model::mcp::{McpEntry, McpServer, McpTransport, McpValue};
use tsumugi_protocol::Answer;

const SECRET: &str = "SENTINEL-s3cr3t-VALUE";

fn no_environment(_: &str) -> Option<String> {
    None
}

/// What a fake server says, in the order it is asked.
struct Script {
    replies: VecDeque<Result<Value, Trouble>>,
    asked: Vec<String>,
}

impl Conversation for Script {
    fn request(&mut self, message: &Value, _: u64, _: Instant) -> Result<Value, Trouble> {
        self.asked
            .push(message["method"].as_str().unwrap_or_default().to_owned());
        self.replies.pop_front().expect("one reply per request")
    }

    fn notify(&mut self, message: &Value, _: Instant) -> Result<(), Trouble> {
        self.asked
            .push(message["method"].as_str().unwrap_or_default().to_owned());
        Ok(())
    }
}

fn ok(result: Value) -> Result<Value, Trouble> {
    Ok(json!({"jsonrpc": "2.0", "id": 0, "result": result}))
}

fn hello() -> Result<Value, Trouble> {
    ok(json!({
        "protocolVersion": "2025-06-18",
        "capabilities": {},
        "serverInfo": {"name": "files", "version": "1.2.3"},
    }))
}

fn tools(count: usize, next: Option<&str>) -> Result<Value, Trouble> {
    let tools: Vec<Value> = (0..count)
        .map(|i| json!({"name": format!("tool{i}"), "inputSchema": {"secret": SECRET}}))
        .collect();
    let mut result = json!({ "tools": tools });
    if let Some(next) = next {
        result["nextCursor"] = json!(next);
    }
    ok(result)
}

fn script(replies: Vec<Result<Value, Trouble>>) -> Script {
    Script {
        replies: replies.into(),
        asked: Vec::new(),
    }
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

#[test]
fn a_server_is_initialized_told_so_and_asked_for_its_tools_and_they_are_counted_over_pages() {
    let mut talk = script(vec![hello(), tools(2, Some("p2")), tools(3, None)]);
    let found = converse(&mut talk, soon()).unwrap();
    assert_eq!(
        found,
        Found {
            name: Some("files".into()),
            version: Some("1.2.3".into()),
            tools: 5
        }
    );
    assert_eq!(
        talk.asked,
        [
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/list"
        ]
    );
}

#[test]
fn a_server_that_never_ends_its_pages_is_read_a_few_times_only() {
    let mut talk = script((0..20).map(|_| tools(1, Some("more"))).collect());
    talk.replies.push_front(hello());
    let found = converse(&mut talk, soon()).unwrap();
    assert_eq!(found.tools as usize, MOST_PAGES);
}

#[test]
fn what_a_server_calls_itself_is_cut_and_has_no_control_characters() {
    let long = "x".repeat(500);
    let mut talk = script(vec![
        ok(json!({"serverInfo": {"name": format!("a\nb\u{1b}[31m{long}"), "version": 3}})),
        tools(0, None),
    ]);
    let found = converse(&mut talk, soon()).unwrap();
    let name = found.name.unwrap();
    assert!(name.chars().count() <= 100 && !name.contains(['\n', '\u{1b}']));
    assert_eq!(found.version, None);
}

#[test]
fn an_answer_that_is_not_an_mcp_servers_is_a_protocol_error() {
    for replies in [
        vec![Ok(
            json!({"jsonrpc": "2.0", "id": 1, "error": {"code": -32601, "message": SECRET}}),
        )],
        vec![Ok(json!({"jsonrpc": "2.0", "id": 1}))],
        vec![hello(), ok(json!({"tools": "none"}))],
    ] {
        let Err(Trouble::Protocol(text)) = converse(&mut script(replies), soon()) else {
            panic!("a protocol error was expected");
        };
        assert!(
            !text.contains(SECRET),
            "the server's own words are not repeated"
        );
    }
}

/// A probe of the one server saved, begun by `start`.
fn probed_with(
    server: McpServer,
    secret: Option<&str>,
    start: Begin,
    budget: Budget,
) -> McpProbeStatus {
    let dir = new_dir();
    save_confirmed(dir.path(), vec![edit(server, secret)]);
    probe_in(dir.path(), Key::Id("a"), &no_environment, start, budget)
}

fn fake_start(
    script: Script,
) -> impl Fn(&ResolvedServer, Budget) -> Result<Box<dyn Conversation>, Trouble> {
    let script = RefCell::new(Some(script));
    // The closure is called once.
    move |_, _| Ok(Box::new(script.borrow_mut().take().unwrap()) as Box<dyn Conversation>)
}

#[test]
fn a_server_that_answers_is_reachable_with_its_name_version_and_tool_count_only() {
    let status = probed_with(
        stdio("a", "files", true),
        Some(SECRET),
        &fake_start(script(vec![hello(), tools(2, None)])),
        Budget::default(),
    );
    assert_eq!(
        status,
        McpProbeStatus::Reachable {
            server_name: Some("files".into()),
            server_version: Some("1.2.3".into()),
            tools: 2
        }
    );
    let wire = tsumugi_protocol::encode(&Answer::McpProbed {
        id: "a".into(),
        status,
    });
    assert!(!wire.contains(SECRET) && !wire.contains("tool0"), "{wire}");
}

#[test]
fn each_trouble_is_the_status_the_user_is_told() {
    let probe = |trouble: Trouble, server: McpServer| {
        let replies = vec![Err(trouble)];
        probed_with(
            server,
            Some(SECRET),
            &fake_start(script(replies)),
            Budget::default(),
        )
    };
    let failure = |status: McpProbeStatus| match status {
        McpProbeStatus::Failed { reason, detail } => (reason, detail),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        probe(Trouble::TimedOut, stdio("a", "files", true)),
        failed(McpProbeFailure::Timeout, "No answer in 10 seconds")
    );
    assert_eq!(
        failure(probe(Trouble::TooLarge, stdio("a", "files", true))).0,
        McpProbeFailure::TooLarge
    );
    assert_eq!(
        failure(probe(
            Trouble::Protocol("x".into()),
            stdio("a", "files", true)
        ))
        .0,
        McpProbeFailure::ProtocolError
    );
    assert_eq!(
        failure(probe(Trouble::Start("x".into()), stdio("a", "files", true))).0,
        McpProbeFailure::StartFailed
    );
    assert_eq!(
        failure(probe(
            Trouble::Unreachable("x".into()),
            remote("a", "api", true)
        ))
        .0,
        McpProbeFailure::Unreachable
    );
}

#[test]
fn a_refusal_needs_a_sign_in_and_says_whether_a_header_for_it_is_set() {
    let with_header = probed_with(
        remote("a", "api", true),
        Some(SECRET),
        &|_: &ResolvedServer, _| Err(Trouble::Refused(401)),
        Budget::default(),
    );
    assert_eq!(
        with_header,
        McpProbeStatus::NeedsAuth {
            status: 401,
            auth_header_set: true
        }
    );
    let mut bare = remote("a", "api", true);
    bare.transport = McpTransport::Remote {
        url: "https://example.com/mcp".into(),
        headers: vec![McpEntry {
            name: "X-Region".into(),
            value: McpValue::Plain { value: "eu".into() },
        }],
    };
    assert_eq!(
        probed_with(
            bare,
            None,
            &|_: &ResolvedServer, _| Err(Trouble::Refused(403)),
            Budget::default()
        ),
        McpProbeStatus::NeedsAuth {
            status: 403,
            auth_header_set: false
        }
    );
}

#[test]
fn what_a_failure_says_never_holds_a_value_of_the_entry() {
    let status = probed_with(
        remote("a", "api", true),
        Some(SECRET),
        &|_: &ResolvedServer, _| {
            Err(Trouble::Unreachable(format!(
                "curl failed: bad {SECRET} here"
            )))
        },
        Budget::default(),
    );
    let McpProbeStatus::Failed { detail, .. } = &status else {
        panic!("{status:?}")
    };
    assert!(detail.contains("bad <hidden> here"), "{detail}");
    let name_leak = probed_with(
        stdio("a", "files", true),
        Some(SECRET),
        &fake_start(script(vec![
            ok(json!({"serverInfo": {"name": format!("srv-{SECRET}"), "version": "1"}})),
            tools(0, None),
        ])),
        Budget::default(),
    );
    assert!(!format!("{name_leak:?}").contains(SECRET));
}

#[test]
fn only_a_server_that_is_enabled_confirmed_and_valid_is_started() {
    let started = RefCell::new(0);
    let start = |_: &ResolvedServer, _| {
        *started.borrow_mut() += 1;
        Err(Trouble::TimedOut)
    };
    let dir = new_dir();
    save_confirmed(
        dir.path(),
        vec![
            edit(stdio("a", "files", true), Some(SECRET)),
            edit(stdio("b", "off", false), Some(SECRET)),
        ],
    );
    let reason = |status: McpProbeStatus| match status {
        McpProbeStatus::Failed { reason, .. } => reason,
        other => panic!("{other:?}"),
    };
    let ask = |id: &str| {
        probe_in(
            dir.path(),
            Key::Id(id),
            &no_environment,
            &start,
            Budget::default(),
        )
    };
    assert_eq!(reason(ask("b")), McpProbeFailure::NotEnabled);
    assert_eq!(reason(ask("zzz")), McpProbeFailure::NotFound);
    let mut held = super::super::load(dir.path()).unwrap();
    if let McpTransport::Stdio { command, .. } = &mut held.servers[0].transport {
        *command = "evil".into();
    }
    super::super::write(dir.path(), &held).unwrap();
    assert_eq!(reason(ask("a")), McpProbeFailure::NotReviewed);
    held.servers[0].reviewed = Some(super::super::fingerprint(&held.servers[0]));
    held.secrets.remove("a");
    super::super::write(dir.path(), &held).unwrap();
    assert_eq!(reason(ask("a")), McpProbeFailure::MissingSecret);
    assert_eq!(*started.borrow(), 0, "nothing was started");
}

/// A command that is a server of this one script, which answers the requests
/// of a probe in the order it makes them.
const SERVER: &str = r#"
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*) printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"fake","version":"9.9"}}}';;
    *'"method":"tools/list"'*) printf '%s\n' '{"jsonrpc":"2.0","method":"notifications/message","params":{}}' '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"a"},{"name":"b"},{"name":"c"}]}}';;
  esac
done
"#;

fn sh(script: &str) -> McpServer {
    let mut server = stdio("a", "files", true);
    server.transport = McpTransport::Stdio {
        command: "sh".into(),
        args: vec!["-c".into(), script.into()],
        env: vec![McpEntry {
            name: "API_KEY".into(),
            value: McpValue::Secret,
        }],
    };
    server
}

#[test]
fn a_command_is_started_asked_and_ended() {
    let temporary = tempfile::tempdir().unwrap();
    let pid_file = temporary.path().join("pid");
    let script = format!("echo $$ > {}\n{SERVER}", pid_file.display());
    let status = probed_with(sh(&script), Some(SECRET), &begin, Budget::default());
    assert_eq!(
        status,
        McpProbeStatus::Reachable {
            server_name: Some("fake".into()),
            server_version: Some("9.9".into()),
            tools: 3
        }
    );
    let pid: i32 = std::fs::read_to_string(pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let gone = (0..40).any(|_| {
        // SAFETY: signal 0 only checks that the process exists.
        let alive = unsafe { libc::kill(pid, 0) } == 0
            && std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .is_ok_and(|stat| !stat.contains(") Z "));
        if alive {
            std::thread::sleep(Duration::from_millis(50));
        }
        !alive
    });
    assert!(gone, "the command was left running");
}

#[test]
fn a_command_that_ends_early_or_cannot_start_or_stays_silent_is_told_apart() {
    let reason = |status: McpProbeStatus| match status {
        McpProbeStatus::Failed { reason, detail } => (reason, detail),
        other => panic!("{other:?}"),
    };
    let (kind, detail) = reason(probed_with(
        sh("echo \"cannot use $API_KEY\" >&2; exit 3"),
        Some(SECRET),
        &begin,
        Budget::default(),
    ));
    assert_eq!(kind, McpProbeFailure::StartFailed);
    assert!(detail.contains("cannot use <hidden>"), "{detail}");
    assert!(!detail.contains(SECRET));

    let mut missing = sh("");
    missing.transport = McpTransport::Stdio {
        command: "/nonexistent/tsumugi-probe-test".into(),
        args: vec![],
        env: vec![],
    };
    assert_eq!(
        reason(probed_with(missing, None, &begin, Budget::default())).0,
        McpProbeFailure::StartFailed
    );

    let started = Instant::now();
    let silent = Budget {
        within: Duration::from_millis(400),
        ..Budget::default()
    };
    assert_eq!(
        reason(probed_with(sh("sleep 30"), Some(SECRET), &begin, silent)).0,
        McpProbeFailure::Timeout
    );
    assert!(started.elapsed() < Duration::from_secs(10));

    let big = Budget {
        reply_limit: 64,
        ..Budget::default()
    };
    assert_eq!(
        reason(probed_with(sh(SERVER), Some(SECRET), &begin, big)).0,
        McpProbeFailure::TooLarge
    );
}

fn local(url: &str) -> McpServer {
    let mut server = remote("a", "api", true);
    server.transport = McpTransport::Remote {
        url: url.into(),
        headers: vec![McpEntry {
            name: "Authorization".into(),
            value: McpValue::Secret,
        }],
    };
    server
}

fn json_reply(body: &str) -> String {
    fake::http(
        "200 OK",
        "Content-Type: application/json\r\nMcp-Session-Id: s-1\r\n",
        body,
    )
}

#[test]
fn a_remote_server_is_reached_with_its_headers_initialized_and_asked_for_its_tools() {
    let (url, seen) = fake::server(vec![
        json_reply(
            r#"{"jsonrpc":"2.0","id":"__ID__","result":{"protocolVersion":"2025-06-18","serverInfo":{"name":"remote","version":"2"}}}"#,
        ),
        fake::http("202 Accepted", "", ""),
        fake::http(
            "200 OK",
            "Content-Type: text/event-stream\r\n",
            "event: message\r\ndata: {\"jsonrpc\":\"2.0\",\"id\":\"__ID__\",\"result\":{\"tools\":[{\"name\":\"t\"}]}}\r\n\r\n",
        ),
    ]);
    let status = probed_with(local(&url), Some(SECRET), &begin, Budget::default());
    assert_eq!(
        status,
        McpProbeStatus::Reachable {
            server_name: Some("remote".into()),
            server_version: Some("2".into()),
            tools: 1
        }
    );
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    for request in seen.iter() {
        assert!(request.head.contains(&format!("Authorization: {SECRET}")));
    }
    assert!(seen[0].body.contains("\"initialize\""));
    assert!(seen[1].body.contains("notifications/initialized"));
    assert!(seen[2].body.contains("tools/list"));
    assert!(seen[2].head.to_lowercase().contains("mcp-session-id: s-1"));
}

#[test]
fn a_remote_server_that_refuses_or_fails_is_told_apart() {
    let (url, _) = fake::server(vec![fake::http("401 Unauthorized", "", "")]);
    assert_eq!(
        probed_with(local(&url), Some(SECRET), &begin, Budget::default()),
        McpProbeStatus::NeedsAuth {
            status: 401,
            auth_header_set: true
        }
    );
    let (url, _) = fake::server(vec![fake::http("500 Internal Server Error", "", "Offline")]);
    let status = probed_with(local(&url), Some(SECRET), &begin, Budget::default());
    assert!(matches!(
        status,
        McpProbeStatus::Failed {
            reason: McpProbeFailure::ProtocolError,
            detail
        } if detail == "The server answered HTTP 500: Offline"
    ));
    let (url, _) = fake::server(vec![json_reply("not json at all")]);
    let status = probed_with(local(&url), Some(SECRET), &begin, Budget::default());
    assert!(matches!(
        status,
        McpProbeStatus::Failed {
            reason: McpProbeFailure::ProtocolError,
            ..
        }
    ));
    // Nothing listens there.
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}/mcp", listener.local_addr().unwrap())
    };
    let status = probed_with(local(&closed), Some(SECRET), &begin, Budget::default());
    let McpProbeStatus::Failed { reason, detail } = status else {
        panic!("not a failure")
    };
    assert_eq!(reason, McpProbeFailure::Unreachable);
    assert!(!detail.contains(SECRET));
}

#[test]
fn a_remote_server_that_does_not_answer_in_time_or_answers_too_much_is_told_so() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let held = std::thread::spawn(move || {
        // Accepts, and says nothing.
        let connection = listener.accept();
        std::thread::sleep(Duration::from_secs(3));
        drop(connection);
    });
    let quick = Budget {
        within: Duration::from_secs(1),
        ..Budget::default()
    };
    let status = probed_with(local(&url), Some(SECRET), &begin, quick);
    assert!(
        matches!(
            status,
            McpProbeStatus::Failed {
                reason: McpProbeFailure::Timeout,
                ..
            }
        ),
        "{status:?}"
    );
    held.join().unwrap();
    let (url, _) = fake::server(vec![json_reply(&"x".repeat(5000))]);
    let small = Budget {
        reply_limit: 1000,
        ..Budget::default()
    };
    assert!(matches!(
        probed_with(local(&url), Some(SECRET), &begin, small),
        McpProbeStatus::Failed {
            reason: McpProbeFailure::TooLarge,
            ..
        }
    ));
}

#[test]
fn the_ask_is_answered_with_the_id_and_a_status_and_is_no_mutation() {
    assert!(
        !tsumugi_protocol::Ask::ProbeMcpServer { id: "a".into() }.mutates(),
        "a probe is never journaled"
    );
}
