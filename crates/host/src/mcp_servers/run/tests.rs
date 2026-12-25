use std::io::Cursor;
use std::time::Instant;

use super::*;
use crate::connectors::approval::Nobody;
use crate::connectors::proxy::fake;
use crate::delegation::launch::{ROOT_ENV, TOKEN_ENV};
use crate::mcp_servers::fixture::*;
use serde_json::Value;

const SECRET: &str = "SENTINEL-s3cr3t-VALUE";

fn os(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).into(), (*value).into()))
        .collect()
}

fn path() -> (OsString, OsString) {
    ("PATH".into(), std::env::var_os("PATH").unwrap_or_default())
}

/// `sh -c script`, run as a server's command is, with its output in a file.
fn shell(
    script: &str,
    env: &[(String, String)],
    inherited: Vec<(OsString, OsString)>,
    out: &Path,
) -> Command {
    let mut command = command_for(
        "sh",
        &["-c".to_owned(), script.to_owned()],
        env,
        std::iter::once(path()).chain(inherited),
    );
    command
        .stdout(std::fs::File::create(out).unwrap())
        .stderr(Stdio::null());
    command
}

fn gone(pid: i32) -> bool {
    // A process that was killed may stay a zombie until its parent reaps it.
    (0..40).any(|_| {
        // SAFETY: signal 0 only checks that the process exists.
        let alive = unsafe { libc::kill(pid, 0) } == 0
            && std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .is_ok_and(|stat| !stat.contains(") Z "));
        if alive {
            std::thread::sleep(Duration::from_millis(50));
        }
        !alive
    })
}

#[test]
fn a_command_gets_its_entries_over_what_it_inherits_but_not_the_credential_of_the_session() {
    let temporary = tempfile::tempdir().unwrap();
    let out = temporary.path().join("out");
    let command = shell(
        &format!(
            "printf '%s|%s|%s|%s|%s' \"$API_KEY\" \"$KEPT\" \"${TOKEN_ENV}\" \"${ROOT_ENV}\" \"$OVERRIDDEN\""
        ),
        &[
            ("API_KEY".into(), SECRET.into()),
            ("OVERRIDDEN".into(), "entry".into()),
        ],
        os(&[
            ("KEPT", "inherited"),
            ("OVERRIDDEN", "inherited"),
            (TOKEN_ENV, "session-token"),
            (ROOT_ENV, "session-root"),
        ]),
        &out,
    );
    assert_eq!(run_command(command, Cursor::new(""), GRACE).unwrap(), 0);
    assert_eq!(
        std::fs::read_to_string(out).unwrap(),
        format!("{SECRET}|inherited|||entry")
    );
}

#[test]
fn a_command_ends_with_the_status_it_gave() {
    let temporary = tempfile::tempdir().unwrap();
    let command = shell("exit 7", &[], vec![], &temporary.path().join("out"));
    assert_eq!(run_command(command, Cursor::new(""), GRACE).unwrap(), 7);
    let command = shell("kill -9 $$", &[], vec![], &temporary.path().join("out"));
    assert_eq!(run_command(command, Cursor::new(""), GRACE).unwrap(), 137);
}

#[test]
fn what_the_agent_sends_reaches_the_command_and_its_end_ends_it() {
    let temporary = tempfile::tempdir().unwrap();
    let out = temporary.path().join("out");
    let command = shell("cat", &[], vec![], &out);
    let code = run_command(command, Cursor::new("one\ntwo\n"), GRACE).unwrap();
    assert_eq!(code, 0);
    assert_eq!(std::fs::read_to_string(out).unwrap(), "one\ntwo\n");
}

#[test]
fn a_command_that_ignores_the_end_of_its_input_is_killed_with_what_it_started() {
    let temporary = tempfile::tempdir().unwrap();
    let pid_file = temporary.path().join("pid");
    let command = shell(
        &format!("sleep 60 & echo $! > {}; wait", pid_file.display()),
        &[],
        vec![],
        &temporary.path().join("out"),
    );
    let started = Instant::now();
    let code = run_command(command, Cursor::new(""), Duration::from_millis(300)).unwrap();
    assert_eq!(code, 137);
    assert!(started.elapsed() < Duration::from_secs(20));
    let pid: i32 = std::fs::read_to_string(pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(gone(pid), "{pid} was left running");
}

#[test]
fn what_a_command_left_running_goes_with_it_when_it_ends() {
    struct Silence;
    impl Read for Silence {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            std::thread::sleep(Duration::from_secs(30));
            Ok(0)
        }
    }
    let temporary = tempfile::tempdir().unwrap();
    let pid_file = temporary.path().join("pid");
    let command = shell(
        &format!("sleep 60 & echo $! > {}; exit 0", pid_file.display()),
        &[],
        vec![],
        &temporary.path().join("out"),
    );
    assert_eq!(run_command(command, Silence, GRACE).unwrap(), 0);
    let pid: i32 = std::fs::read_to_string(pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(gone(pid), "{pid} was left running");
}

#[test]
fn a_command_that_cannot_start_is_an_error() {
    let command = command_for("/nonexistent/tsumugi-test-command", &[], &[], vec![]);
    assert!(run_command(command, Cursor::new(""), GRACE).is_err());
}

#[test]
fn the_launch_names_the_server_and_the_folder_and_nothing_else() {
    let dir = Path::new("/data/mcp");
    assert_eq!(
        args("files", dir, None),
        ["mcp-server", "run", "files", "--root", "/data/mcp"]
    );
    assert_eq!(
        args("files", dir, Some(840)),
        [
            "mcp-server",
            "run",
            "files",
            "--root",
            "/data/mcp",
            "--patience",
            "840"
        ]
    );
    let strings = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let asked = strings(&["run", "files", "--root", "/d", "--patience", "9"]);
    let parsed = parse(&asked).unwrap();
    assert_eq!(parsed.name, "files");
    assert_eq!(parsed.root, Some(PathBuf::from("/d")));
    assert_eq!(parsed.patience, Some(Duration::from_secs(9)));
    for bad in [
        strings(&[]),
        strings(&["run"]),
        strings(&["start", "files"]),
        strings(&["run", "files", "--root"]),
        strings(&["run", "files", "--other", "x"]),
        strings(&["run", "files", "--patience", "soon"]),
    ] {
        assert!(parse(&bad).is_none(), "{bad:?}");
    }
}

#[test]
fn a_server_that_is_not_enabled_confirmed_and_valid_is_refused_with_a_nonzero_status() {
    let dir = new_dir();
    let root = dir.path().to_string_lossy().into_owned();
    let run = |name: &str| cli(&["run".into(), name.into(), "--root".into(), root.clone()]);
    assert_eq!(run("files"), 1, "nothing is kept");
    save_confirmed(
        dir.path(),
        vec![edit(stdio("a", "off", false), Some(SECRET))],
    );
    assert_eq!(run("off"), 1, "disabled");
    assert_eq!(run("nothing"), 1);
    assert_eq!(cli(&["walk".into()]), 2);
}

fn reply(id: u64, result: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#)
}

#[test]
fn a_remote_server_is_reached_with_its_headers_on_every_request_and_its_replies_come_back() {
    let initialized = reply(1, r#"{"protocolVersion":"2025-06-18"}"#);
    let listed = reply(2, r#"{"tools":[]}"#);
    let (url, seen) = fake::server(vec![
        fake::http(
            "200 OK",
            "Content-Type: application/json\r\nMcp-Session-Id: s-1\r\n",
            &initialized,
        ),
        fake::http(
            "200 OK",
            "Content-Type: text/event-stream\r\n",
            &format!("event: message\r\ndata: {listed}\r\n\r\n"),
        ),
    ]);
    let mut out = Vec::new();
    let input = format!(
        "{}\n{}\n",
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#
    );
    serve_remote(
        &url,
        Box::new(|| {
            Ok(vec![
                ("X-Api-Key".into(), SECRET.into()),
                ("Authorization".into(), "Bearer abc".into()),
            ])
        }),
        "files",
        &Nobody,
        Duration::from_secs(5),
        input.as_bytes(),
        &mut out,
    );
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert!(
        lines
            .iter()
            .any(|m| m["id"] == 1 && m["result"].is_object())
    );
    assert!(
        lines
            .iter()
            .any(|m| m["id"] == 2 && m["result"]["tools"].is_array())
    );
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    for request in seen.iter() {
        assert!(request.head.contains(&format!("X-Api-Key: {SECRET}")));
        assert!(request.head.contains("Authorization: Bearer abc"));
    }
}

#[test]
fn a_remote_server_that_refuses_the_headers_is_answered_with_an_error_that_names_none() {
    let (url, _) = fake::server(vec![fake::http("401 Unauthorized", "", "")]);
    let mut out = Vec::new();
    serve_remote(
        &url,
        Box::new(|| Ok(vec![("X-Api-Key".into(), SECRET.into())])),
        "files",
        &Nobody,
        Duration::from_secs(5),
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/list"}
"#
        .as_bytes(),
        &mut out,
    );
    let text = String::from_utf8(out).unwrap();
    let error: Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(error["id"], 7);
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("check them in Tsumugi")
    );
    assert!(!text.contains(SECRET));
}

#[test]
fn a_bound_run_is_refused_before_resolving_either_transport_even_without_the_marker() {
    use crate::delegation::{Code, Error};
    let dir = new_dir();
    save_confirmed(
        dir.path(),
        vec![
            edit(stdio("a", "files", true), Some(SECRET)),
            edit(remote("b", "api", true), Some(SECRET)),
        ],
    );
    for name in ["files", "api"] {
        let refused = Error::new(Code::Refused, "has no connectors");
        assert_eq!(
            guarded(Some(Err(refused)), false, || {
                let _ = crate::mcp_servers::resolved_in(dir.path(), Key::Name(name), &|_| None);
                panic!("resolved {name} in a trigger run")
            }),
            1
        );
    }
}

#[test]
fn a_server_for_selected_bots_starts_only_when_the_host_grants_it() {
    let dir = new_dir();
    let mut server = stdio("s1", "files", true);
    server.scope = Some(tsumugi_model::mcp::McpScope::Bots);
    save_confirmed(dir.path(), vec![edit(server, Some(SENTINEL))]);
    let asked = || Asked {
        name: "files",
        root: Some(dir.path().to_path_buf()),
        patience: None,
    };
    for granted in [Vec::new(), vec!["other".to_owned()]] {
        assert_eq!(run(asked(), None, || granted), 1);
    }
}

#[test]
fn ordinary_sessions_and_manual_launches_survive_a_missing_or_older_host() {
    use crate::delegation::{Code, Error, protocol::Scope};
    assert_eq!(guarded(Some(Ok(Scope::default())), false, || 7), 7);
    for confined in [false, true] {
        for scope in [
            None,
            Some(Err(Error::new(Code::Storage, "unreachable"))),
            Some(Err(Error::new(Code::Unsupported, "older host"))),
        ] {
            assert_eq!(guarded(scope, confined, || 7), if confined { 1 } else { 7 });
        }
    }
}
