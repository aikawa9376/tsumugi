//! The local hosts a command reaches and starts: which instance's, their
//! stopping and restarting, the terminals and sessions that outlive them,
//! and the environments they keep apart.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::isolated::{Hosts, Service, answering_terminal, isolated, listening};

#[test]
fn unwinding_a_test_stops_both_detached_hosts() {
    let hosts = Hosts::new();
    hosts.run(&["terminal", "list", "--json"]);
    let pids = ["work.sock", "term.sock"]
        .map(|socket| tsumugi_term::listening(&hosts.0.path().join(socket)).unwrap());
    let base = hosts.0.path().to_owned();
    let failed = std::panic::catch_unwind(move || {
        let _hosts = hosts;
        panic!("test interrupted");
    });
    assert!(failed.is_err());
    assert!(!base.exists());
    for pid in pids {
        assert!(!tsumugi_sys::process::alive(pid), "host {pid} survived");
    }
}

#[tokio::test]
async fn codex_turns_follow_osc7501_without_a_recognizable_screen() {
    use tsumugi_host::sessions;
    use tsumugi_model::{Agent, AgentPermissions, State, Wait};

    let hosts = Hosts::new();
    let _terminal = Service::terminal(&hosts);
    let daemon = answering_terminal(&hosts).await;
    let root = hosts.0.path();
    let steps = [
        ("working", State::Working),
        ("blocked:kind=question", State::Waiting(Wait::Input)),
        ("working", State::Working),
        ("blocked:kind=permission", State::Waiting(Wait::Permission)),
        ("working", State::Working),
        ("done", State::Done),
        ("working", State::Working),
        ("idle", State::Idle),
        ("working", State::Working),
        ("error", State::Failed),
    ];
    let script = r#"printf 'xyz\n'
for report do
    printf '\033]7501;state=%s\033\\' "$report"
    read -r next || exit
done"#;
    let mut args = vec!["-c".into(), script.into(), "sh".into()];
    args.extend(steps.iter().map(|(report, _)| report.to_string()));
    let id = daemon
        .spawn(tsumugi_term::Spawn {
            program: "/bin/sh".into(),
            args,
            cwd: root.into(),
            tags: sessions::agent_tags(
                Agent::Codex,
                "probe",
                root,
                "",
                &AgentPermissions::Default,
                0,
            ),
            cols: 80,
            rows: 24,
            ..Default::default()
        })
        .await
        .unwrap();

    for (report, expected) in steps {
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let listed = daemon.sessions().await.unwrap();
                if sessions::agents(&listed).any(|s| s.state == expected) {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("Codex did not reach {expected:?} after {report}"));
        let shown = hosts.run(&["session", "explain", "probe", "--json"]);
        assert_eq!(shown["state"], expected.word(), "{report}: {shown}");
        assert_eq!(shown["source"], "osc7501", "{report}: {shown}");
        // A key that ends the program can lose its answer to the hangup.
        if report != "error" {
            daemon.press(id, b"\r").await.unwrap();
        }
    }
    daemon.end(id).await.unwrap();
}

#[test]
fn an_instance_named_inside_a_session_of_another_reaches_its_own_hosts_not_the_session_s() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    let mut terminal = Service::terminal(&hosts);
    let socket = root.join("term.sock");
    listening(&socket);
    for command in ["daemon", "host"] {
        // The routing `isolated` names stands for that of a session of the
        // instance `headless-owner`, which the command was typed in.
        let output = isolated(root)
            .env("TSUMUGI_WORK_INSTANCE", "headless-owner")
            .env("TSUMUGI_INSTANCE", "headless-probe")
            .env("FELIS_SOCKET", &socket)
            .args([command, "stop"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout).starts_with("no "),
            "{command}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
    assert!(terminal.0.try_wait().unwrap().is_none());
}

#[test]
fn antigravity_servers_without_a_session_exit_before_publishing_an_empty_catalog() {
    use std::io::Write;
    use std::process::Stdio;
    use tsumugi_agents::antigravity::plugin;

    let home = tempfile::tempdir().unwrap();
    let program = Path::new(env!("CARGO_BIN_EXE_tsumugi"));
    let config = plugin::dir(home.path()).join("mcp_config.json");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(&config, r#"{"mcpServers":{"tsumugi":{"args":["mcp"]}}}"#).unwrap();
    plugin::install(home.path(), program, &[]).unwrap();
    let plugin: serde_json::Value =
        serde_json::from_slice(&std::fs::read(config).unwrap()).unwrap();
    for (name, server) in plugin["mcpServers"].as_object().unwrap() {
        let args = server["args"].as_array().unwrap();
        let mut child = isolated(home.path())
            .args(args.iter().map(|v| v.as_str().unwrap()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let request = br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
"#;
        if let Err(error) = child.stdin.take().unwrap().write_all(request) {
            assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
        }
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{name}");
        assert!(output.stdout.is_empty(), "{name} replied to Antigravity");
    }
}

#[test]
fn an_antigravity_hook_outside_a_session_tsumugi_started_answers_nothing_at_once() {
    use std::io::Write;
    let hosts = Hosts::new();
    let mut hook = isolated(hosts.0.path())
        .args(["mcp", "antigravity"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let event =
        r#"{"hookEventName":"Stop","conversationId":"c1","terminationReason":"NO_TOOL_CALL"}"#;
    hook.stdin
        .take()
        .unwrap()
        .write_all(event.as_bytes())
        .unwrap();
    let output = hook.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "{}");
}

#[test]
fn stopping_or_restarting_the_hosts_a_command_s_own_session_runs_in_is_refused_unless_forced() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    // Started apart from the test, as a window starts them, so that a stop
    // can wait until they are gone.
    hosts.run(&["terminal", "list", "--json"]);
    let socket = root.join("term.sock");
    listening(&socket);
    let inside = || {
        let mut command = isolated(root);
        command.env("FELIS_SOCKET", &socket);
        command
    };
    for args in [
        ["daemon", "stop"],
        ["daemon", "restart"],
        ["host", "stop"],
        ["host", "restart"],
    ] {
        let output = inside().args(args).output().unwrap();
        assert!(!output.status.success(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("--force"),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert!(std::os::unix::net::UnixStream::connect(&socket).is_ok());
    assert!(std::os::unix::net::UnixStream::connect(root.join("work.sock")).is_ok());
    let forced = inside().args(["host", "stop", "--force"]).output().unwrap();
    assert!(
        forced.status.success(),
        "{}",
        String::from_utf8_lossy(&forced.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&forced.stdout).trim(),
        "stopped the work host"
    );
    let forced = inside()
        .args(["daemon", "stop", "--force"])
        .output()
        .unwrap();
    assert!(
        forced.status.success(),
        "{}",
        String::from_utf8_lossy(&forced.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&forced.stdout).trim(),
        "stopped the daemon"
    );
}

#[test]
fn a_work_host_a_command_starts_for_the_hosts_of_another_instance_serves_that_instance() {
    struct Stopped<'a>(&'a Hosts);
    impl Drop for Stopped<'_> {
        fn drop(&mut self) {
            let hosts = self.0;
            let state = hosts.0.path().join("state/tsumugi/instances/headless-work");
            hosts.stop(
                &state.join("host/host.sock"),
                &state.join("felis/daemon.sock"),
            );
        }
    }
    let hosts = Hosts::new();
    let root = hosts.0.path();
    let state = root.join("state/tsumugi/instances/headless-test");
    std::fs::create_dir_all(&state).unwrap();
    tsumugi_connect::environments::Binding {
        environment: "own".into(),
        name: "Own".into(),
        target: tsumugi_connect::Target::Local,
        scope: None,
        client: "headless-test".into(),
        work_instance: Some("headless-work".into()),
    }
    .save(&state)
    .unwrap();
    let _stopped = Stopped(&hosts);
    let output = isolated(root)
        .env_remove("TSUMUGI_HOST")
        .env_remove("TSUMUGI_DAEMON")
        .args(["terminal", "list", "--json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        root.join("state/tsumugi/instances/headless-work/host/host.sock")
            .exists()
    );
    assert!(
        !root
            .join("state/tsumugi/instances/headless-test/host/host.sock")
            .exists()
    );
}

#[test]
fn a_scoped_remote_binding_never_routes_terminal_commands_to_local_hosts() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    let state = root.join("state/tsumugi/instances/headless-test");
    std::fs::create_dir_all(&state).unwrap();
    tsumugi_connect::environments::Binding {
        environment: "remote".into(),
        name: "Remote".into(),
        target: tsumugi_connect::Target::Native {
            address: "work.local:47130".into(),
            server: "ab".repeat(32),
        },
        scope: Some("work".into()),
        client: "headless-test".into(),
        work_instance: None,
    }
    .save(&state)
    .unwrap();
    let output = isolated(root)
        .args(["terminal", "list", "--json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Remote execution"));
    assert!(!root.join("work.sock").exists());
    assert!(!root.join("term.sock").exists());
}

#[test]
fn a_paired_target_or_invalid_execution_file_never_runs_native_client_commands_locally() {
    let paired = format!(
        "backend = 'native'\naddress = 'work-machine.local:47130'\nserver = '{}'\n",
        "ab".repeat(32)
    );
    for config in [
        paired.as_str(),
        "backend = 'native'\naddress = 'work-machine.local:47130'\n",
        "backend = 'unknown'\n",
    ] {
        let hosts = Hosts::new();
        let state = hosts.0.path().join("state/tsumugi/instances/headless-test");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join("execution.toml"), config).unwrap();
        for args in [
            vec!["terminal", "list", "--json"],
            vec!["worktree", "merge", "--check"],
            vec!["session", "list"],
            vec!["daemon", "stop"],
            vec!["host", "stop"],
            vec!["editor", "/tmp/prompt.md"],
        ] {
            let output = isolated(hosts.0.path()).args(&args).output().unwrap();
            assert!(
                !output.status.success(),
                "{args:?} unexpectedly used the local machine"
            );
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("execution"),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        assert!(!hosts.0.path().join("work.sock").exists());
        assert!(!hosts.0.path().join("term.sock").exists());
        assert!(
            isolated(hosts.0.path())
                .arg("--version")
                .output()
                .unwrap()
                .status
                .success()
        );
    }
}
#[test]
fn a_terminal_owned_startup_lease_expires_without_a_work_host_and_a_late_release_does_not_type_enter()
 {
    let hosts = Hosts::new();
    let _terminal = Service::terminal(&hosts);
    let marker = hosts.0.path().join("started");
    let reply = hosts.0.path().join("reply");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let daemon = answering_terminal(&hosts).await;
        let spawn = tsumugi_term::Spawn {
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "printf once >> \"$1\"; IFS= read -r line; printf '%s' \"$line\" > \"$2\"; sleep 5"
                    .into(),
                "sh".into(),
                marker.to_string_lossy().into_owned(),
                reply.to_string_lossy().into_owned(),
            ],
            cwd: hosts.0.path().into(),
            cols: 80,
            rows: 24,
            ..Default::default()
        };
        let id = daemon
            .spawn_held_for(
                spawn,
                Path::new(env!("CARGO_BIN_EXE_tsumugi")),
                Duration::from_millis(150),
            )
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while std::fs::read(&marker).ok().as_deref() != Some(b"once") {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(std::fs::read(&marker).unwrap(), b"once");
        daemon.release(id).await.unwrap();
        assert!(
            !reply.exists(),
            "late release reached the application as input"
        );
        daemon.press(id, b"actual-input\r").await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while std::fs::read(&reply).ok().as_deref() != Some(b"actual-input") {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(std::fs::read(&reply).unwrap(), b"actual-input");
        assert!(!hosts.0.path().join("work.sock").exists());
        daemon.end(id).await.unwrap();
    });
}

#[test]
fn an_explicit_startup_release_runs_the_program_once_before_the_lease_expires() {
    let hosts = Hosts::new();
    let _terminal = Service::terminal(&hosts);
    let marker = hosts.0.path().join("started");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let daemon = answering_terminal(&hosts).await;
        let spawn = tsumugi_term::Spawn {
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "printf once >> \"$1\"; sleep 5".into(),
                "sh".into(),
                marker.to_string_lossy().into_owned(),
            ],
            cwd: hosts.0.path().into(),
            cols: 80,
            rows: 24,
            ..Default::default()
        };
        let id = daemon
            .spawn_held_for(
                spawn,
                Path::new(env!("CARGO_BIN_EXE_tsumugi")),
                Duration::from_secs(10),
            )
            .await
            .unwrap();
        assert!(!marker.exists());
        tokio::time::timeout(Duration::from_secs(2), daemon.release(id))
            .await
            .unwrap()
            .unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            while std::fs::read(&marker).ok().as_deref() != Some(b"once") {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        daemon.release(id).await.unwrap();
        assert_eq!(std::fs::read(&marker).unwrap(), b"once");
        daemon.end(id).await.unwrap();
    });
}

#[test]
fn the_headless_cli_keeps_a_terminal_through_replacing_its_work_host() {
    kept_through_restart(false);
}

#[test]
fn existing_terminals_remain_usable_when_a_replacement_work_host_cannot_prepare_terminfo() {
    kept_through_restart(true);
}

fn kept_through_restart(break_terminfo: bool) {
    let hosts = Hosts::new();
    let terminal = hosts.run(&[
        "terminal",
        "start",
        "--name",
        "kept",
        "--dir",
        hosts.0.path().to_str().unwrap(),
        "--program",
        "command",
        "--json",
        "--",
        "/bin/sh",
        "-c",
        "printf 'before-restart\\n'; while IFS= read -r line; do printf 'reply:%s\\n' \"$line\"; done",
    ]);
    let id = terminal["resource_id"].as_str().unwrap();
    let stopped = isolated(hosts.0.path())
        .args(["host", "stop"])
        .output()
        .unwrap();
    assert!(stopped.status.success());
    if break_terminfo {
        let terminfo = hosts.0.path().join("state/tsumugi/terminfo");
        std::fs::rename(&terminfo, terminfo.with_extension("kept")).unwrap();
        std::fs::write(&terminfo, "not a directory").unwrap();
    }
    let input = hosts.run(&[
        "terminal",
        "input",
        "--terminal",
        id,
        "--text",
        "after-restart",
        "--keys",
        "Enter",
        "--json",
    ]);
    assert_eq!(input["sent"], true);
    let mut screen = String::new();
    for _ in 0..100 {
        screen = hosts
            .run(&["terminal", "screen", "--terminal", id, "--json"])
            .to_string();
        if screen.contains("before-restart") && screen.contains("reply:after-restart") {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(screen.contains("before-restart"), "{screen}");
    assert!(screen.contains("reply:after-restart"), "{screen}");
    let listed = hosts.run(&["terminal", "list", "--json"]);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    if break_terminfo {
        let marker = hosts.0.path().join("must-not-start");
        let output = isolated(hosts.0.path())
            .args([
                "terminal",
                "start",
                "--program",
                "command",
                "--json",
                "--",
                "/usr/bin/touch",
                marker.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("cannot install the terminal's description")
        );
        assert!(!marker.exists());
    }
    hosts.run(&["terminal", "stop", "--terminal", id, "--json"]);
}

#[test]
fn environments_share_services_but_keep_terminals_settings_and_recovery_apart() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    let run = |scope: Option<&str>, args: &[&str]| {
        let mut command = isolated(root);
        if let Some(scope) = scope {
            command.env("TSUMUGI_ENVIRONMENT", scope);
        }
        let output = command.args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let dir = root.to_str().unwrap();
    let a = run(
        Some("personal"),
        &[
            "terminal",
            "start",
            "--program",
            "command",
            "--name",
            "personal-work",
            "--dir",
            dir,
            "--json",
            "--",
            "/bin/sh",
            "-c",
            "printf personal; read answer",
        ],
    );
    let b = run(
        Some("work"),
        &[
            "terminal",
            "start",
            "--program",
            "command",
            "--name",
            "work-work",
            "--dir",
            dir,
            "--json",
            "--",
            "/bin/sh",
            "-c",
            "printf work; read answer",
        ],
    );
    assert_ne!(a["resource_id"], b["resource_id"]);
    let execution = root.join("state/tsumugi/instances/headless-test/execution.toml");
    tsumugi_connect::Target::Native {
        address: "work.local:47130".into(),
        server: "ab".repeat(32),
    }
    .save(&execution)
    .unwrap();
    assert_eq!(
        run(Some("personal"), &["terminal", "list", "--json"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        run(Some("work"), &["terminal", "list", "--json"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(
        !isolated(root)
            .args(["terminal", "list", "--json"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let foreign = isolated(root)
        .env("TSUMUGI_ENVIRONMENT", "work")
        .args([
            "terminal",
            "stop",
            "--terminal",
            a["resource_id"].as_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(!foreign.status.success());
    assert!(
        isolated(root)
            .env("TSUMUGI_WORK_INSTANCE", "headless-test")
            .args(["terminal", "list", "--json"])
            .output()
            .unwrap()
            .status
            .success()
    );
    std::fs::remove_file(execution).unwrap();
    let restarted = isolated(root).args(["host", "restart"]).output().unwrap();
    assert!(restarted.status.success());
    let personal = run(Some("personal"), &["terminal", "list", "--json"]);
    assert_eq!(personal[0]["resource_id"], a["resource_id"]);
    assert_eq!(
        run(Some("work"), &["terminal", "list", "--json"])[0]["resource_id"],
        b["resource_id"]
    );
}
/// A link to the work host at `root`, in the environment `id`, once it sent
/// its snapshot, whose scratch folder is `expected_scratch` where given.
fn environment_link(
    root: &Path,
    id: &str,
    expected_scratch: Option<&str>,
) -> std::io::BufReader<std::os::unix::net::UnixStream> {
    use std::io::{BufRead, Write};
    use std::os::unix::net::UnixStream;
    use tsumugi_protocol::{Event, Request, SPOKEN, decode, encode};
    let mut stream = UnixStream::connect(root.join("work.sock")).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut hello = String::new();
    let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
    reader.read_line(&mut hello).unwrap();
    writeln!(
        stream,
        "{}",
        serde_json::json!({"op":"environment", "id":id})
    )
    .unwrap();
    let mut selected = String::new();
    reader.read_line(&mut selected).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&selected).unwrap()["environment"],
        id
    );
    stream
        .write_all(
            encode(&Request::Hello {
                versions: SPOKEN.to_vec(),
            })
            .as_bytes(),
        )
        .unwrap();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if let Event::Snapshot(snapshot) = decode::<Event>(&line).unwrap() {
            if let Some(expected) = expected_scratch {
                assert_eq!(
                    snapshot.config.configured.unwrap().scratch,
                    Path::new(expected)
                );
            }
            return reader;
        }
    }
}

#[test]
fn a_window_in_an_environment_of_this_machine_restarts_the_sessions_daemon() {
    use std::io::{BufRead, Write};
    use tsumugi_protocol::{Answer, Ask, Event, Request, decode, encode};
    let hosts = Hosts::new();
    let root = hosts.0.path();
    let started = isolated(root)
        .env("TSUMUGI_ENVIRONMENT", "personal")
        .args([
            "terminal",
            "start",
            "--program",
            "command",
            "--name",
            "held",
            "--dir",
            root.to_str().unwrap(),
            "--json",
            "--",
            "/bin/sh",
            "-c",
            "read answer",
        ])
        .output()
        .unwrap();
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    let daemon_pid = || tsumugi_term::Daemon::new(root.join("term.sock")).pid();
    let held = daemon_pid();
    assert!(held.is_some());
    let mut link = environment_link(root, "personal", None);
    link.get_mut()
        .write_all(
            encode(&Request::Ask {
                asked: 7,
                ask: Box::new(Ask::RestartTerminalHost),
            })
            .as_bytes(),
        )
        .unwrap();
    link.get_mut()
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let answer = loop {
        let mut line = String::new();
        link.read_line(&mut line).unwrap();
        assert!(!line.is_empty());
        if let Event::Answer { asked: 7, answer } = decode::<Event>(&line).unwrap() {
            break answer;
        }
    };
    assert!(matches!(answer, Answer::TerminalHost { .. }), "{answer:?}");
    assert_ne!(daemon_pid(), held);
    let listed = isolated(root)
        .env("TSUMUGI_ENVIRONMENT", "personal")
        .args(["terminal", "list", "--json"])
        .output()
        .unwrap();
    let listed: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 0, "{listed}");
}

#[test]
fn profile_agents_and_work_settings_are_scoped_and_stale_saves_are_refused() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use tsumugi_protocol::{Answer, Ask, Event, FileText, Request, decode, encode};

    fn save(reader: &mut BufReader<UnixStream>, text: String, expected: FileText) -> Answer {
        reader
            .get_mut()
            .write_all(
                encode(&Request::Ask {
                    asked: 55,
                    ask: Box::new(Ask::SaveSettingsChecked { text, expected }),
                })
                .as_bytes(),
            )
            .unwrap();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert!(!line.is_empty());
            if let Event::Answer { asked: 55, answer } = decode::<Event>(&line).unwrap() {
                return answer;
            }
        }
    }
    let hosts = Hosts::new();
    hosts.run(&["terminal", "list", "--json"]);
    let mut personal = environment_link(hosts.0.path(), "personal", None);
    let mut work = environment_link(hosts.0.path(), "work", None);
    let text = "scratch_dir = '/personal-work'\n[[profiles]]\nid = 'personal-agent'\nagent = 'codex'\n[profiles.launch]\ncommand = ['/personal-cli']\n".to_string();
    assert!(matches!(
        save(&mut personal, text.clone(), FileText::Missing),
        Answer::Done
    ));
    assert!(matches!(
        save(&mut personal, text.clone(), FileText::Missing),
        Answer::Failed { .. }
    ));
    let other = text
        .replace("/personal-cli", "/work-cli")
        .replace("/personal-work", "/work-folder");
    assert!(matches!(
        save(&mut work, other, FileText::Missing),
        Answer::Done
    ));
    let base = hosts
        .0
        .path()
        .join("state/tsumugi/instances/headless-test/environments");
    let personal_file =
        std::fs::read_to_string(base.join("personal/config/settings.toml")).unwrap();
    let work_file = std::fs::read_to_string(base.join("work/config/settings.toml")).unwrap();
    assert!(personal_file.contains("/personal-cli"));
    assert!(!personal_file.contains("/work-cli"));
    assert!(work_file.contains("/work-cli"));
    assert!(!work_file.contains("/personal-cli"));
    assert!(!hosts.0.path().join("config/tsumugi/settings.toml").exists());
    drop(personal);
    drop(work);
    assert!(
        isolated(hosts.0.path())
            .args(["host", "restart"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let _personal = environment_link(hosts.0.path(), "personal", Some("/personal-work"));
    let _work = environment_link(hosts.0.path(), "work", Some("/work-folder"));
}

/// A program standing in for Claude Code that adds the arguments of each
/// run, as one line, to `runs`, and then waits as an agent does.
fn recording_agent(dir: &Path, runs: &Path) -> PathBuf {
    let path = dir.join("agent.sh");
    std::fs::write(
        &path,
        format!(
            "case \" $* \" in *' --plugin-dir '*) ;; *) exit 0;; esac\nprintf '%s ' \"$@\" | tr '\\n' ' ' >> '{}'\necho >> '{}'\nexec sleep 600\n",
            runs.display(),
            runs.display()
        ),
    )
    .unwrap();
    path
}

fn runs_of(runs: &Path, at_least: usize) -> Vec<String> {
    for _ in 0..300 {
        let text = std::fs::read_to_string(runs).unwrap_or_default();
        // A line the agent is still writing is not yet a run.
        let written = text.rfind('\n').map_or("", |end| &text[..end]);
        let lines: Vec<String> = written
            .lines()
            // Tsumugi also runs the agent to ask what it offers; a session
            // is started with Tsumugi's plugin.
            .filter(|line| line.contains("--plugin-dir"))
            .map(String::from)
            .collect();
        if lines.len() >= at_least {
            return lines;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the agent ran fewer than {at_least} times");
}

#[test]
fn an_existing_mcp_bridge_reaches_the_work_host_after_restart() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;

    let hosts = Hosts::new();
    let root = hosts.0.path();
    let credential = root.join("credential");
    let agent = root.join("agent.sh");
    std::fs::write(&agent, format!(
        "if [ -n \"$TSUMUGI_DELEGATION_TOKEN\" ]; then printf '%s\\n' \"$@\" > '{}.args'; printf '%s\\n%s\\n' \"$TSUMUGI_DELEGATION_ROOT\" \"$TSUMUGI_DELEGATION_TOKEN\" > '{}.tmp'; mv '{}.tmp' '{}'; exec sleep 600; fi\n",
        credential.display(), credential.display(), credential.display(), credential.display()
    )).unwrap();
    let config = root.join("config/tsumugi");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("settings.toml"), format!(
        "profile = \"fake\"\n[[profiles]]\nid = \"fake\"\nagent = \"claude\"\n[profiles.launch]\ncommand = [\"/bin/sh\", \"{}\"]\nvia_shell = false\n[profiles.launch.env]\nCLAUDE_CONFIG_DIR = \"{}\"\n", agent.display(), root.join("config/claude").display()
    )).unwrap();
    let started = isolated(root)
        .args([
            "session",
            "start",
            "--dir",
            root.to_str().unwrap(),
            "--",
            "go",
        ])
        .output()
        .unwrap();
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    for _ in 0..200 {
        if credential.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let credentials = std::fs::read_to_string(&credential).unwrap();
    let (delegation_root, token) = credentials.trim_end().split_once('\n').unwrap();
    let mut mcp = Service(
        isolated(root)
            .arg("mcp")
            .env("TSUMUGI_DELEGATION_ROOT", delegation_root)
            .env("TSUMUGI_DELEGATION_TOKEN", token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut input = mcp.0.stdin.take().unwrap();
    let (lines, received) = std::sync::mpsc::channel();
    let output = mcp.0.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    {
        let mut ask = |value: serde_json::Value| {
            writeln!(input, "{value}").unwrap();
            let line = received
                .recv_timeout(Duration::from_secs(20))
                .expect("MCP did not answer")
                .unwrap();
            serde_json::from_str::<serde_json::Value>(&line).unwrap()
        };
        ask(serde_json::json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":{}}));
        let sessions = |id| serde_json::json!({"jsonrpc":"2.0", "id":id, "method":"tools/call", "params":{"name":"sessions", "arguments":{}}});
        assert_eq!(ask(sessions(2))["result"]["isError"], false);
        let stopped = isolated(root).args(["host", "stop"]).output().unwrap();
        assert!(stopped.status.success());
        // A missing stream socket is retried throughout the replacement
        // window. A datagram socket makes the same connect fail at once.
        let socket = tsumugi_host::delegation::protocol::socket(Path::new(delegation_root));
        assert!(std::os::unix::net::UnixStream::connect(&socket).is_err());
        if socket.exists() {
            std::fs::remove_file(&socket).unwrap();
        }
        let unavailable = std::os::unix::net::UnixDatagram::bind(&socket).unwrap();
        assert_eq!(ask(sessions(20))["result"]["isError"], true);
        drop(unavailable);
        std::fs::remove_file(socket).unwrap();
        let restarted = isolated(root).args(["host", "restart"]).output().unwrap();
        assert!(
            restarted.status.success(),
            "{}",
            String::from_utf8_lossy(&restarted.stderr)
        );
        assert_eq!(ask(sessions(3))["result"]["isError"], false);
        let call = |id, name, args| serde_json::json!({"jsonrpc":"2.0", "id":id, "method":"tools/call", "params":{"name":name, "arguments":args}});
        let started = ask(call(
            4,
            "start_session",
            serde_json::json!({"prompt":"first", "supervised":true}),
        ));
        assert_eq!(started["result"]["isError"], false, "{started}");
        let child: serde_json::Value =
            serde_json::from_str(started["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        let code = child["code"].as_str().unwrap();
        let next_token = |previous: &str| {
            for _ in 0..200 {
                if let Ok(text) = std::fs::read_to_string(&credential)
                    && let Some((_, found)) = text.trim_end().split_once('\n')
                    && !found.is_empty()
                    && found != previous
                {
                    return found.to_owned();
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            panic!("the agent did not start");
        };
        let child_token = next_token(token);
        let args = std::fs::read_to_string(credential.with_extension("args")).unwrap();
        let words: Vec<_> = args.lines().collect();
        let conversation = words[words.iter().position(|w| *w == "--session-id").unwrap() + 1];
        let transcript = root
            .join("config/claude/projects")
            .join(tsumugi_agents::claude::places::transcripts_name(root))
            .join(format!("{conversation}.jsonl"));
        std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        std::fs::write(transcript, "{}\n").unwrap();
        let closed = ask(call(
            5,
            "close_session",
            serde_json::json!({"target":code, "force":true}),
        ));
        assert_eq!(closed["result"]["isError"], false, "{closed}");
        let resumed = ask(call(
            6,
            "start_session",
            serde_json::json!({"resume":code, "prompt":"resume work", "supervised":true}),
        ));
        assert_eq!(resumed["result"]["isError"], false, "{resumed}");
        let resumed_token = next_token(&child_token);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let delivery = runtime
            .block_on(tsumugi_host::delegation::protocol::ask(
                Path::new(delegation_root),
                &resumed_token,
                tsumugi_host::delegation::protocol::Command::Next,
                None,
            ))
            .unwrap();
        assert!(delivery.is_null(), "{delivery}");
        let args = std::fs::read_to_string(credential.with_extension("args")).unwrap();
        let words: Vec<_> = args.lines().collect();
        assert!(
            words.windows(2).any(|w| w == ["--resume", conversation]),
            "{words:?}"
        );
        assert!(
            words.windows(2).any(|w| w == ["--", "resume work"]),
            "{words:?}"
        );
    }
    drop(input);
    assert!(mcp.0.wait().unwrap().success());
    reader.join().unwrap();
}

#[test]
#[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
fn a_session_the_terminal_host_took_with_it_comes_back_resuming_its_conversation() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    let runs = root.join("runs");
    let agent = recording_agent(root, &runs);
    let config = root.join("config/tsumugi");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("settings.toml"),
        format!(
            "restore_sessions = \"always\"\nprofile = \"fake\"\n\n[[profiles]]\nid = \"fake\"\nagent = \"claude\"\n\n[profiles.launch]\ncommand = [\"/bin/sh\", \"{}\"]\nvia_shell = false\n\n[profiles.launch.env]\nCLAUDE_CONFIG_DIR = \"{}\"\n",
            agent.display(), root.join("claude").display()
        ),
    )
    .unwrap();
    let started = isolated(root)
        .args([
            "session",
            "start",
            "--dir",
            root.to_str().unwrap(),
            "--name",
            "fix",
            "--model",
            "opus",
            "--",
            "go",
        ])
        .output()
        .unwrap();
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    let first = runs_of(&runs, 1);
    let conversation = first[0]
        .split_whitespace()
        .skip_while(|word| *word != "--session-id")
        .nth(1)
        .unwrap_or_else(|| panic!("no conversation in {first:?}"))
        .to_string();

    let transcript = root
        .join("claude/projects")
        .join(tsumugi_agents::claude::places::transcripts_name(root))
        .join(format!("{conversation}.jsonl"));
    std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    std::fs::write(transcript, "{}\n").unwrap();

    let restarted = isolated(root).args(["daemon", "restart"]).output().unwrap();
    assert!(
        restarted.status.success(),
        "{}",
        String::from_utf8_lossy(&restarted.stderr)
    );

    let again = runs_of(&runs, 2);
    assert!(
        again[1].contains(&format!("--resume {conversation}")),
        "{again:?}"
    );
    assert!(again[1].contains("--model opus"), "{again:?}");
    // Brought back once: the session standing for it now is not taken for
    // another one interrupted.
    std::thread::sleep(Duration::from_secs(2));
    let after = runs_of(&runs, 2);
    assert_eq!(after.len(), 2, "{after:?}");
}

#[test]
fn terminal_cli_updates_shell_tags_and_the_recovery_record_together() {
    use tsumugi_host::delegation::{app::database, store::Store};
    let hosts = Hosts::new();
    let dir = hosts.0.path();
    let shell = hosts.run(&[
        "terminal",
        "start",
        "--floating",
        "--dir",
        dir.to_str().unwrap(),
        "--json",
    ]);
    let id = shell["resource_id"].as_str().unwrap();
    assert_eq!(shell["floating"], true);
    assert!(shell.get("show").is_none());
    let journal = dir.join("state/tsumugi/instances/headless-test/delegation");
    for (verb, name, given, floating) in [
        ("dock", &["--name", "build"][..], true, false),
        ("float", &["--clear"][..], false, true),
    ] {
        hosts.run(&["terminal", verb, "--terminal", id, "--json"]);
        hosts.run(
            &[
                &["terminal", "rename", "--terminal", id, "--json"][..],
                name,
            ]
            .concat(),
        );
        let listed = hosts.run(&[
            "terminal",
            "list",
            "--match",
            "program:shell",
            "--match",
            "state:running",
            "--json",
        ]);
        assert_eq!(listed[0]["resource_id"], id);
        assert_eq!(listed[0]["floating"] == true, floating);
        assert_eq!(listed[0]["name_given"] == true, given);
        let kept = Store::open(&database(&journal))
            .unwrap()
            .terminals()
            .unwrap();
        let saved = &kept[0].terminal;
        assert_eq!((saved.floating, saved.name_given), (floating, given));
        if given {
            assert_eq!(saved.name, "build");
            assert_eq!(listed[0]["name"], "build");
        }
    }
}

#[test]
fn terminal_cli_reads_coloured_history_and_requires_marks_for_last_output() {
    let hosts = Hosts::new();
    for marked in [false, true] {
        let script = if marked {
            r"printf '\033]133;A\007\033]133;B\007cmd\n\033]133;C\007result\n\033]133;D;0\007ready'; sleep 30"
        } else {
            r"printf '\033[31mearly\033[0m\n'; i=0; while [ $i -lt 50 ]; do echo line; i=$((i+1)); done; echo ready; sleep 30"
        };
        let t = hosts.run(&[
            "terminal",
            "start",
            "--program",
            "command",
            "--json",
            "--",
            "/bin/sh",
            "-c",
            script,
        ]);
        let id = t["resource_id"].as_str().unwrap();
        hosts.run(&[
            "terminal",
            "wait",
            "--terminal",
            id,
            "--text",
            "ready",
            "--json",
        ]);
        let last = [
            "terminal",
            "screen",
            "--terminal",
            id,
            "--last-output",
            "--json",
        ];
        if marked {
            assert_eq!(hosts.run(&last)["lines"], serde_json::json!(["result"]));
        } else {
            let moved = isolated(hosts.0.path())
                .args(["terminal", "float", "--terminal", id])
                .output()
                .unwrap();
            assert_eq!(moved.status.code(), Some(1));
            assert!(String::from_utf8_lossy(&moved.stderr).contains("not a shell"));
            let output = isolated(hosts.0.path()).args(last).output().unwrap();
            assert_eq!(output.status.code(), Some(1));
            assert!(String::from_utf8_lossy(&output.stderr).contains("OSC 133"));
            let history = hosts.run(&[
                "terminal",
                "screen",
                "--terminal",
                id,
                "--scrollback",
                "--ansi",
                "--json",
            ]);
            let first = history["lines"][0].as_str().unwrap();
            assert!(first.contains("early") && first.contains('\x1b'));
        }
    }
}

#[tokio::test]
async fn terminal_cli_refuses_agent_ids_even_when_they_parse_as_resource_ids() {
    use tsumugi_host::sessions;
    use tsumugi_model::{Agent, AgentPermissions};

    let hosts = Hosts::new();
    let _terminal = Service::terminal(&hosts);
    let daemon = answering_terminal(&hosts).await;
    let root = hosts.0.path();
    let id = daemon
        .spawn(tsumugi_term::Spawn {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "read line".into()],
            cwd: root.into(),
            tags: sessions::agent_tags(
                Agent::Codex,
                "probe",
                root,
                "",
                &AgentPermissions::Default,
                0,
            ),
            cols: 80,
            rows: 24,
            ..Default::default()
        })
        .await
        .unwrap();
    let agent = sessions::hex(id);
    for args in [
        &["rename", "--terminal", &agent, "--name", "changed"][..],
        &["float", "--terminal", &agent],
        &["dock", "--terminal", &agent],
        &["screen", "--terminal", &agent, "--scrollback"],
    ] {
        let output = isolated(root).arg("terminal").args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stderr).contains("no terminal resource"));
    }
}
