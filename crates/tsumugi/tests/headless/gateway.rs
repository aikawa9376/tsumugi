//! The gateway in front of a work machine's hosts: pairing with it, and
//! reaching and finding the hosts through it.

use std::time::Duration;

use crate::isolated::{Hosts, Service, isolated, remote_info};

struct Gatewayed {
    _services: [Service; 3],
    info: serde_json::Value,
    address: String,
    server: String,
    /// What the gateway wrote to its standard error.
    log: std::path::PathBuf,
}

/// Both remote hosts and a gateway in front of them, on a free local port.
fn gatewayed(hosts: &Hosts, advertise: bool) -> Gatewayed {
    let _terminal = Service::start(hosts, "daemon");
    let record = hosts
        .0
        .path()
        .join("state/tsumugi/instances/headless-test/remote/terminal.json");
    for _ in 0..1000 {
        if record.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _work = Service::start(hosts, "host");
    let info = remote_info(hosts);
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let address = format!("127.0.0.1:{port}");
    // An announcement names the machine's addresses on the interfaces that
    // multicast, which loopback does not everywhere, so an announced
    // gateway listens on them all.
    let listen = if advertise {
        format!("0.0.0.0:{port}")
    } else {
        address.clone()
    };
    let log = hosts.0.path().join("gateway.log");
    let _gateway = Service(
        isolated(hosts.0.path())
            .args(["remote", "gateway", "--listen", &listen])
            .args((!advertise).then_some("--no-advertise"))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::fs::File::create(&log).unwrap())
            .spawn()
            .unwrap(),
    );
    let server = (0..250)
        .find_map(|_| {
            let text = std::fs::read_to_string(&log).unwrap_or_default();
            let found = text
                .lines()
                .find(|line| line.contains("gateway listening"))
                .and_then(|line| {
                    line.split_whitespace()
                        .find_map(|word| word.strip_prefix("server="))
                })
                .map(str::to_string);
            if found.is_none() {
                std::thread::sleep(Duration::from_millis(20));
            }
            found
        })
        .unwrap_or_else(|| {
            panic!(
                "the gateway did not start: {}",
                std::fs::read_to_string(&log).unwrap_or_default()
            )
        });
    Gatewayed {
        // The gateway starts missing hosts, and the work host starts the daemon.
        _services: [_gateway, _work, _terminal],
        info,
        address,
        server,
        log,
    }
}

#[test]
fn a_paired_client_reaches_the_hosts_through_the_gateway_and_leaving_keeps_their_sessions() {
    let hosts = Hosts::new();
    let Gatewayed {
        _services,
        info,
        address,
        server,
        ..
    } = gatewayed(&hosts, false);
    let paired_key = hosts.0.path().join("client/paired.key");
    let client = tsumugi_net::Identity::load_or_create(&paired_key).unwrap();
    tsumugi_net::Enroll::enroll(
        &tsumugi_net::PeerFile::open(
            hosts
                .0
                .path()
                .join("state/tsumugi/instances/headless-test/remote/peers.json"),
        )
        .unwrap(),
        client.fingerprint(),
        "test client",
    )
    .unwrap();
    let target = tsumugi_connect::Target::Native {
        address: address.clone(),
        server: server.clone(),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let remote = tsumugi_connect::Remote::with_key(&target, &paired_key).unwrap();
        let tunnel = remote.connect(None).await.unwrap();
        assert_eq!(tunnel.info().instance, info["instance"].as_str().unwrap());
        assert_eq!(
            tunnel.info().terminal.generation,
            info["terminal"]["generation"].as_str().unwrap()
        );
        let connection = tsumugi_protocol::client::Connection::open_unscoped(&remote.work_socket())
            .await
            .unwrap();
        assert_eq!(
            connection.hello.endpoint.as_ref(),
            Some(&tunnel.info().work)
        );
        let id = tsumugi_term::Daemon::new(info["terminal"]["socket"].as_str().unwrap())
            .spawn(tsumugi_term::Spawn {
                program: "/bin/sh".into(),
                args: vec!["-c".into(), "printf alive; read line".into()],
                cwd: hosts.0.path().into(),
                cols: 40,
                rows: 6,
                ..Default::default()
            })
            .await
            .unwrap();
        let listed = |sessions: Vec<tsumugi_term::Session>| sessions.iter().any(|s| s.id == id);
        assert!(listed(remote.terminal().sessions().await.unwrap()));
        drop(connection);
        let seen = tunnel.info().clone();
        drop(tunnel);
        let again = remote.connect(Some(&seen)).await.unwrap();
        assert_eq!(again.info(), &seen);
        assert!(listed(remote.terminal().sessions().await.unwrap()));

        let stranger =
            tsumugi_connect::Remote::with_key(&target, &hosts.0.path().join("client/stranger.key"))
                .unwrap();
        let refused = stranger.connect(None).await.err().unwrap();
        assert!(refused.contains("refused this client's key"), "{refused}");
    });
}

/// Lines a child prints, read on a thread of their own.
fn lines_of(output: impl std::io::Read + Send + 'static) -> std::sync::mpsc::Receiver<String> {
    let (send, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(output).lines() {
            let Ok(line) = line else { break };
            if send.send(line).is_err() {
                break;
            }
        }
    });
    lines
}

fn line_with(lines: &std::sync::mpsc::Receiver<String>, needle: &str) -> String {
    loop {
        let line = lines
            .recv_timeout(Duration::from_secs(20))
            .unwrap_or_else(|_| panic!("no line with {needle:?}"));
        if line.contains(needle) {
            return line;
        }
    }
}

#[test]
fn the_cli_pairs_a_client_by_the_code_it_shows_and_saves_an_environment() {
    use std::io::Write;
    use std::process::Stdio;
    let hosts = Hosts::new();
    let gateway = gatewayed(&hosts, false);
    let mut client = isolated(hosts.0.path())
        .args(["connect", "pair", &gateway.address, "--name", "laptop"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let client_lines = lines_of(client.stdout.take().unwrap());
    // Asked before the operator allows pairing, the client waits for it.
    line_with(&client_lines, "not accepting pairing requests");

    let mut operator = isolated(hosts.0.path())
        .args(["remote", "pair"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let operator_lines = lines_of(operator.stdout.take().unwrap());
    let shown = line_with(&client_lines, "Type this code");
    let code = shown.split_whitespace().last().unwrap().to_string();
    let request = line_with(&operator_lines, "Request from");
    assert!(request.contains("\"laptop\""), "{request}");
    let mut typing = operator.stdin.take().unwrap();
    writeln!(typing, "{code}").unwrap();
    line_with(&operator_lines, "Paired");
    assert!(operator.wait().unwrap().success());
    line_with(&client_lines, "added the environment");
    assert!(client.wait().unwrap().success());

    let catalog =
        std::fs::read_to_string(hosts.0.path().join("config/tsumugi/environments.toml")).unwrap();
    assert!(catalog.contains("backend = \"native\""), "{catalog}");
    assert!(catalog.contains(&gateway.server), "{catalog}");
    let devices = isolated(hosts.0.path())
        .args(["remote", "devices"])
        .output()
        .unwrap();
    let devices = String::from_utf8_lossy(&devices.stdout);
    assert!(devices.contains("laptop"), "{devices}");
}

/// Whether the gateway listening at the loopback `address` answers there but
/// at none of the other addresses it is announced at.
async fn answers_only_on_loopback(
    client: &tsumugi_net::Identity,
    server: tsumugi_net::Fingerprint,
    address: &str,
) -> bool {
    let answers = |address: String| async move {
        let remote = tsumugi_net::Remote::new(client.clone(), server, address);
        matches!(
            tokio::time::timeout(Duration::from_secs(3), remote.info()).await,
            Ok(Ok(_))
        )
    };
    if !answers(address.to_string()).await {
        return false;
    }
    let heard = tsumugi_net::browse(Duration::from_secs(3))
        .await
        .unwrap_or_default();
    let elsewhere: Vec<_> = heard
        .into_iter()
        .filter(|found| found.server == server)
        .flat_map(|found| found.addresses)
        .filter(|announced| !announced.ip().is_loopback())
        .collect();
    if elsewhere.is_empty() {
        return false;
    }
    for announced in elsewhere {
        if answers(announced.to_string()).await {
            return false;
        }
    }
    true
}

#[test]
fn a_paired_work_machine_is_found_on_the_local_network_when_its_address_changed() {
    // Browsing listens on every interface from this test executable, and a
    // Mac's application firewall asks about each build of it anew.
    if std::env::var_os("TSUMUGI_TEST_LAN").is_none() {
        eprintln!("not tested on the local network unless TSUMUGI_TEST_LAN is set");
        return;
    }
    let hosts = Hosts::new();
    let gateway = gatewayed(&hosts, true);
    let key = hosts.0.path().join("client/paired.key");
    let client = tsumugi_net::Identity::load_or_create(&key).unwrap();
    tsumugi_net::Enroll::enroll(
        &tsumugi_net::PeerFile::open(
            hosts
                .0
                .path()
                .join("state/tsumugi/instances/headless-test/remote/peers.json"),
        )
        .unwrap(),
        client.fingerprint(),
        "test client",
    )
    .unwrap();
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let target = tsumugi_connect::Target::Native {
        address: closed.to_string(),
        server: gateway.server.clone(),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let discover = || {
        let heard = isolated(hosts.0.path())
            .args(["connect", "discover"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&heard.stdout).into_owned()
    };
    let reached = runtime.block_on(async {
        let remote = tsumugi_connect::Remote::with_key(&target, &key).unwrap();
        let tunnel = match remote.connect(None).await {
            Ok(tunnel) => tunnel,
            Err(error) => {
                let said = std::fs::read_to_string(&gateway.log).unwrap_or_default();
                // As on a macOS CI runner, which keeps a program from the
                // local network with no one to allow it.
                if said.contains("cannot announce itself on the local network") {
                    eprintln!("not tested where the gateway may not announce: {said}");
                    return false;
                }
                // As on a Mac whose local network privacy keeps the gateway
                // a freshly built executable runs from answering anywhere
                // but the loopback, while its announcements still go out.
                let server = gateway.server.parse().unwrap();
                if answers_only_on_loopback(&client, server, &gateway.address).await {
                    eprintln!("not tested where the gateway may answer only on the loopback");
                    return false;
                }
                panic!(
                    "{error}\nthe local network heard: {}\nthe gateway said: {said}",
                    discover()
                )
            }
        };
        assert_eq!(
            tunnel.info().instance,
            gateway.info["instance"].as_str().unwrap()
        );
        // Reached at whichever of the machine's addresses was announced.
        let reached: std::net::SocketAddr = tunnel.reached().parse().unwrap();
        let listening: std::net::SocketAddr = gateway.address.parse().unwrap();
        assert_eq!(reached.port(), listening.port(), "{reached}");
        true
    });
    if !reached {
        return;
    }
    let heard = discover();
    assert!(heard.contains(&gateway.server[..16]), "{heard}");
}

#[test]
fn a_gateway_starts_the_instance_s_hosts_where_none_run_and_leaves_them_running_when_it_stops() {
    let hosts = Hosts::new();
    let gateway = Service(
        isolated(hosts.0.path())
            .args([
                "remote",
                "gateway",
                "--listen",
                "127.0.0.1:0",
                "--no-advertise",
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    let info = remote_info(&hosts);
    drop(gateway);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(remote_info(&hosts)["work"]["pid"], info["work"]["pid"]);
    assert!(hosts.0.path().join("work.sock").exists());
}

/// An agent that starts idle and ends a turn after each line it keeps in `typed`.
fn replying_agent(root: &std::path::Path) -> std::path::PathBuf {
    let agent = root.join("agent.sh");
    let typed = root.join("typed");
    // The host waits for the image chip before sending the rest of the
    // reply, so the agent must read the quoted path before Enter.
    std::fs::write(
        &agent,
        format!(
            r#"case " $* " in *' --plugin-dir '*) ;; *) printf '[]\n'; exit 0;; esac
printf '\033]7501;state=idle\033\\'
while IFS= read -r line; do
    printf '%s\n' "$line" >> '{0}'
    printf '\033]7501;state=working\033\\'
    sleep 1
    printf '\033]7501;state=done\033\\'
    if [[ "$line" == *'hello from the phone'* ]]; then
        IFS= read -r -d '"' prefix || exit 1
        IFS= read -r -d '"' image || exit 1
        printf '%s"%s"' "$prefix" "$image" >> '{0}'
        printf '\n[Image #1]\n'
    fi
done
"#,
            typed.display(),
        ),
    )
    .unwrap();
    let config = root.join("config/tsumugi");
    std::fs::create_dir_all(&config).unwrap();
    let login = root.join("login");
    std::fs::create_dir_all(&login).unwrap();
    std::fs::write(
        config.join("settings.toml"),
        format!(
            "profile = \"fake\"\n[[profiles]]\nid = \"fake\"\nagent = \"claude\"\nhome = \"{}\"\n[profiles.launch]\ncommand = [\"bash\", \"{}\"]\nvia_shell = false\n",
            login.display(),
            agent.display(),
        ),
    )
    .unwrap();
    typed
}

#[test]
fn the_android_core_browses_reads_and_sends_images_to_a_session_through_the_paired_gateway() {
    use std::io::Write;
    use std::process::Stdio;
    use tsumugi_host::delegation::{app::database, store::Store};
    use tsumugi_mobile::{
        OutgoingPrompt, PromptImage, link,
        reply::Outcome,
        sessions::{Prompt, sessions},
    };
    use tsumugi_model::{
        Agent,
        timeline::{Entry, Op, Status},
    };
    let hosts = Hosts::new();
    let root = hosts.0.path().to_path_buf();
    let typed = replying_agent(&root);
    let gateway = gatewayed(&hosts, false);

    // The phone shows a code once the operator sees its request, and the
    // operator types it.
    let phone = tsumugi_net::Identity::generate().unwrap();
    let (codes, shown) = std::sync::mpsc::channel();
    let pairing = {
        let (phone, address) = (phone.clone(), gateway.address.clone());
        std::thread::spawn(move || {
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                tsumugi_mobile::pairing::pair(&phone, &address, "phone", |step| {
                    if let tsumugi_mobile::pairing::Step::Shown { code } = step {
                        let _ = codes.send(code);
                    }
                })
                .await
            })
        })
    };
    let mut operator = isolated(&root)
        .args(["remote", "pair"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let operator_lines = lines_of(operator.stdout.take().unwrap());
    let code = shown.recv_timeout(Duration::from_secs(30)).unwrap();
    line_with(&operator_lines, "Request from");
    writeln!(operator.stdin.take().unwrap(), "{code}").unwrap();
    line_with(&operator_lines, "Paired");
    assert!(operator.wait().unwrap().success());
    let server = pairing.join().unwrap().unwrap();
    assert_eq!(server.to_string(), gateway.server);

    let started = isolated(&root)
        .args(["session", "start", "--dir"])
        .arg(&root)
        .args(["--name", "phone-test", "--background", "--", "begin"])
        .output()
        .unwrap();
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );

    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let remote = tsumugi_net::Remote::new(phone, server, gateway.address.clone());
        let info = link::info(&remote).await.unwrap();
        let (select, selected) = tokio::sync::watch::channel(None);
        let (_usage, usage_wanted) = tokio::sync::watch::channel(false);
        let (_session_usage, session_usage_wanted) = tokio::sync::watch::channel(false);
        let (told, mut updates) = tokio::sync::mpsc::unbounded_channel();
        let watching = {
            let (remote, info) = (remote.clone(), info.clone());
            tokio::spawn(async move {
                link::watch(&remote, &info, selected, usage_wanted, session_usage_wanted, |shown| {
                    if let Some(shown) = shown {
                        let session = shown.work().tree.sessions().iter()
                            .find(|s| s.name == "phone-test").cloned();
                        let _ = told.send((sessions(shown.work()), session, shown.take_detail().flatten()));
                    }
                })
                .await
            })
        };
        let session = tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                let (listed, session, _) = updates.recv().await.expect("the watch ended");
                if listed.iter().any(|s| s.name == "phone-test" && s.prompt == Prompt::Message && s.wait.is_none()) {
                    return session.unwrap();
                }
            }
        })
        .await
        .expect("the idle session was never listed");

        let transcript_dir = root.join("login/projects")
            .join(tsumugi_agents::claude::places::transcripts_name(&root));
        std::fs::create_dir_all(&transcript_dir).unwrap();
        let messages = [
            serde_json::json!({"type":"user","message":{"role":"user","content":"First line\nSecond line"}}),
            serde_json::json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"I'll work on it. Shall I go on?"}]}}),
        ];
        std::fs::write(
            transcript_dir.join(format!("{}.jsonl", session.session_id)),
            format!("{}\n{}\n", messages[0], messages[1]),
        ).unwrap();
        let journal = root.join("state/tsumugi/instances/headless-test/delegation");
        Store::open(&database(&journal)).unwrap().record_timeline(
            session.code.as_ref().unwrap(),
            &Entry {
                order: None,
                at_ms: 42,
                ops: vec![Op::Add {
                    id: "build".into(),
                    parent: None,
                    title: "Build the project".into(),
                    weight: None,
                    status: Some(Status::InProgress),
                    progress: Some(35.0),
                    description: None,
                    note: None,
                }],
            }
        ).unwrap();

        select.send(Some(session.id.clone())).unwrap();
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let (_, _, detail) = updates.recv().await.expect("the watch ended");
                let Some(detail) = detail else { continue };
                if let (Some(conversation), Some(timeline)) = (detail.conversation, detail.timeline)
                    && conversation.parts.len() == 2
                    && let [card] = timeline.active.as_slice()
                {
                    assert_eq!(detail.session, session.id);
                    assert!(matches!(&conversation.parts[0], tsumugi_mobile::conversation::ConversationPart::Said { text, .. } if text == "First line\nSecond line"));
                    assert!(matches!(&conversation.parts[1], tsumugi_mobile::conversation::ConversationPart::Said { text, .. } if text == "I'll work on it. Shall I go on?"));
                    assert!(timeline.completed.is_empty());
                    assert_eq!(card.top.title, "Build the project");
                    assert_eq!(card.top.percent, 35.0);
                    break;
                }
            }
        })
        .await
        .expect("the selected conversation and timeline were never read");

        let send = async |wait, text: &str, images| {
            let prompt = OutgoingPrompt {
                generation: format!("{}:{}", info.work.generation, info.terminal.generation),
                session: session.id.clone(),
                agent: "claude".into(),
                wait,
                text: text.into(),
                images,
                files: Vec::new(),
            };
            link::send_prompt(&remote, &info, &prompt, Agent::Claude, || true).await
        };
        assert_eq!(send(None, "hello from the phone", Vec::new()).await, Outcome::Sent);

        let wait = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let (listed, _, _) = updates.recv().await.expect("the watch ended");
                if let Some(wait) = listed.into_iter().find_map(|s| {
                    if s.session == session.id && let Prompt::Reply { wait } = s.prompt {
                        return Some(wait);
                    }
                    None
                }) {
                    return wait;
                }
            }
        })
        .await
        .expect("the session's turn ending was never told");
        let png_header = b"\x89PNG\r\n\x1a\n";
        let image = PromptImage { mime: "image/png".into(), bytes: png_header.to_vec() };
        assert_eq!(send(Some(wait), "continue", vec![image]).await, Outcome::Sent);
        let again = send(Some(wait), "twice", Vec::new()).await;
        assert!(matches!(again, Outcome::Refused { .. }), "{again:?}");

        let typed = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let text = std::fs::read_to_string(&typed).unwrap_or_default();
                if text.contains("hello from the phone") && text.contains("continue") {
                    return text;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("the message and reply were never typed");
        let path = typed.split('"').nth(1).expect("the quoted image path was never typed");
        assert!(path.ends_with(".png"), "{typed:?}");
        assert_eq!(std::fs::read(path).unwrap(), png_header);
        assert!(!typed.contains("twice"), "{typed:?}");
        watching.abort();
    });
}

#[test]
fn the_phone_can_sign_in_a_profiles_own_login_across_paired_connections() {
    use tsumugi_mobile::link;
    use tsumugi_model::profile::LoginStanding;
    use tsumugi_protocol::{Answer, PhoneLoginAsk as Ask, PhoneLoginProgress as Progress};

    let hosts = Hosts::new();
    let root = hosts.0.path();
    let script = root.join("fake-login.sh");
    let login = root.join("claude-login");
    let marker = login.join("signed-in");
    std::fs::write(
        &script,
        r#"
case "$*" in
    'login status') exit 1 ;;
    'auth status --json')
        if [ -f "$CLAUDE_CONFIG_DIR/signed-in" ]; then
            printf '%s\n' '{"loggedIn":true}'
        else
            printf '%s\n' '{"loggedIn":false}'
            exit 1
        fi ;;
    'auth login')
        [ "$CLAUDE_CONFIG_DIR" = "$EXPECT_LOGIN_DIR" ] || exit 2
        printf "If the browser didn't open, visit:\nhttps://claude.ai/oauth/authorize?fake-state\n"
        IFS= read -r code
        [ "$code" = 'fake-authorization#fake-state' ] || exit 3
        touch "$CLAUDE_CONFIG_DIR/signed-in" ;;
    *) exit 4 ;;
esac
"#,
    )
    .unwrap();
    let settings = root.join("config/tsumugi");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(
        settings.join("settings.toml"),
        format!(
            r#"profile = "phone-test"
[[profiles]]
id = "phone-test"
name = "Test Claude"
agent = "claude"
home = "{login}"
[profiles.launch]
command = ["/bin/sh", "{script}"]
via_shell = false
[profiles.launch.env]
EXPECT_LOGIN_DIR = "{login}"

[[profiles]]
id = "phone-codex"
name = "Test Codex"
agent = "codex"
[profiles.launch]
command = ["/bin/sh", "{script}"]
via_shell = false
"#,
            login = login.display(),
            script = script.display(),
        ),
    )
    .unwrap();
    let gateway = gatewayed(&hosts, false);
    let phone = tsumugi_net::Identity::generate().unwrap();
    let stranger = tsumugi_net::Identity::generate().unwrap();
    let peers = tsumugi_net::PeerFile::open(
        root.join("state/tsumugi/instances/headless-test/remote/peers.json"),
    )
    .unwrap();
    tsumugi_net::Enroll::enroll(&peers, phone.fingerprint(), "test phone").unwrap();
    let server = gateway.server.parse().unwrap();
    let remote = tsumugi_net::Remote::new(phone, server, gateway.address.clone());
    let unpaired = tsumugi_net::Remote::new(stranger, server, gateway.address.clone());
    let attempt = "1234567890abcdef1234567890abcdef";
    let profile = "phone-test".parse().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let info = link::info(&remote).await.unwrap();
        assert!(
            link::phone_login(
                &unpaired,
                &info,
                Ask::Read {
                    attempt: attempt.into()
                },
                || true
            )
            .await
            .is_err()
        );
        let ask = async |ask| {
            link::phone_login(&remote, &info, ask, || true)
                .await
                .unwrap()
                .unwrap()
        };
        let listed = |answer| match answer {
            Answer::PhoneLoginProfiles { profiles } => profiles,
            other => panic!("unexpected answer: {other:?}"),
        };
        let profiles = listed(ask(Ask::Profiles).await);
        assert!(profiles.iter().any(|p| p.id == profile
            && p.name == "Test Claude"
            && p.standing == LoginStanding::LoggedOut));

        assert_eq!(
            ask(Ask::Start {
                profile: profile.clone(),
                attempt: attempt.into()
            })
            .await,
            Answer::PhoneLogin(Progress::Preparing),
        );
        let read = async || {
            ask(Ask::Read {
                attempt: attempt.into(),
            })
            .await
        };
        let challenge = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let answer @ Answer::PhoneLogin(Progress::PasteCode { .. }) = read().await {
                    break answer;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(
            challenge,
            Answer::PhoneLogin(Progress::PasteCode {
                url: "https://claude.ai/oauth/authorize?fake-state".into(),
            })
        );
        assert_eq!(
            ask(Ask::Read {
                attempt: "1234567890abcdef1234567890abcdee".into()
            })
            .await,
            Answer::PhoneLogin(Progress::Expired)
        );
        assert_eq!(
            ask(Ask::Submit {
                attempt: attempt.into(),
                code: "fake-authorization#fake-state".into()
            })
            .await,
            Answer::PhoneLogin(Progress::Verifying),
        );
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if read().await == Answer::PhoneLogin(Progress::Succeeded) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        assert!(marker.exists());
        assert!(
            listed(ask(Ask::Profiles).await)
                .iter()
                .any(|p| p.id == profile && p.standing == LoginStanding::LoggedIn)
        );
    });
    let log = std::fs::read_to_string(gateway.log).unwrap();
    assert!(!log.contains("fake-state") && !log.contains("fake-authorization"));
}

#[test]
fn the_android_core_lists_the_profiles_with_usage_limits_and_reads_their_logins_through_the_paired_gateway()
 {
    use tsumugi_mobile::link;
    use tsumugi_model::profile::LoginStanding;

    let hosts = Hosts::new();
    let root = hosts.0.path();
    let script = root.join("fake-agent.sh");
    // Only the Claude Code login that has no credentials is signed out; the
    // others are not asked, or answer that they are in.
    std::fs::write(
        &script,
        r#"
case "$*" in
    'auth status --json')
        if [ -f "$CLAUDE_CONFIG_DIR/signed-in" ]; then
            printf '%s\n' '{"loggedIn":true}'
        else
            printf '%s\n' '{"loggedIn":false}'
            exit 1
        fi ;;
    *) exit 0 ;;
esac
"#,
    )
    .unwrap();
    let settings = root.join("config/tsumugi");
    std::fs::create_dir_all(&settings).unwrap();
    let profile = |id: &str, agent: &str, home: Option<&str>, poll: bool| {
        format!(
            r#"[[profiles]]
id = "{id}"
name = "{id} name"
agent = "{agent}"
poll_usage = {poll}
{home}
[profiles.launch]
command = ["/bin/sh", "{script}"]
via_shell = false

"#,
            home = home.map(|h| format!("home = \"{h}\"")).unwrap_or_default(),
            script = script.display(),
        )
    };
    let signed_in = root.join("claude-in");
    std::fs::create_dir_all(&signed_in).unwrap();
    std::fs::write(signed_in.join("signed-in"), "").unwrap();
    let signed_out = root.join("claude-out");
    std::fs::write(
        settings.join("settings.toml"),
        format!(
            "profile = \"in\"\n{}{}{}{}",
            profile("in", "claude", signed_in.to_str(), true),
            profile("out", "claude", signed_out.to_str(), true),
            profile(
                "off",
                "claude",
                Some(root.join("claude-off").to_str().unwrap()),
                false
            ),
            profile("pi", "pi", None, true),
        ),
    )
    .unwrap();
    let gateway = gatewayed(&hosts, false);
    let phone = tsumugi_net::Identity::generate().unwrap();
    let peers = tsumugi_net::PeerFile::open(
        root.join("state/tsumugi/instances/headless-test/remote/peers.json"),
    )
    .unwrap();
    tsumugi_net::Enroll::enroll(&peers, phone.fingerprint(), "test phone").unwrap();
    let remote = tsumugi_net::Remote::new(
        phone,
        gateway.server.parse().unwrap(),
        gateway.address.clone(),
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let info = link::info(&remote).await.unwrap();
        let profiles = link::usage_profiles(&remote, &info, || true)
            .await
            .unwrap()
            .expect("this work host lists its profiles");
        let by_id = |id: &str| {
            profiles
                .iter()
                .find(|p| p.id.to_string() == id)
                .unwrap_or_else(|| panic!("{id} is not listed in {profiles:?}"))
        };
        // The agent without limits is not listed, and the order is the
        // settings'.
        assert!(profiles.iter().all(|p| p.id.to_string() != "pi"));
        assert_eq!(by_id("in").standing, LoginStanding::LoggedIn);
        assert!(by_id("in").default && by_id("in").poll_usage);
        assert_eq!(by_id("out").standing, LoginStanding::LoggedOut);
        assert_eq!(
            by_id("out").account.home.as_deref(),
            Some(signed_out.as_path())
        );
        // A profile not polled is not even asked how its login stands.
        assert!(!by_id("off").poll_usage);
        assert_eq!(by_id("off").standing, LoginStanding::Unknown);
    });
}

#[test]
fn the_android_core_lists_saves_and_groups_issues_and_tasks_through_the_paired_gateway() {
    use tsumugi_mobile::issues::{GroupKind, IssueTarget, NewIssue, board, new_issue_id};
    use tsumugi_mobile::{link, reply::Outcome};

    let hosts = Hosts::new();
    let root = hosts.0.path().to_path_buf();
    let gateway = gatewayed(&hosts, false);
    let phone = tsumugi_net::Identity::generate().unwrap();
    let peers = tsumugi_net::PeerFile::open(
        root.join("state/tsumugi/instances/headless-test/remote/peers.json"),
    )
    .unwrap();
    tsumugi_net::Enroll::enroll(&peers, phone.fingerprint(), "test phone").unwrap();
    let server = gateway.server.parse().unwrap();

    let project = hosts.run(&["project", "create", "--name", "API", "--json"]);
    let project = project["result"]["project"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let dir = root.join("notes");
    std::fs::create_dir_all(&dir).unwrap();
    let seeded = hosts.run(&[
        "issue",
        "create",
        "--title",
        "Seed",
        "--dir",
        dir.to_str().unwrap(),
        "--json",
    ]);
    let seed_number = seeded["result"]["issue"]["number"].as_u64().unwrap();

    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let remote = tsumugi_net::Remote::new(phone, server, gateway.address.clone());
        let info = link::info(&remote).await.unwrap();
        let (_select, selected) = tokio::sync::watch::channel(None);
        let (_usage, usage_wanted) = tokio::sync::watch::channel(false);
        let (_session_usage, session_usage_wanted) = tokio::sync::watch::channel(false);
        let (told, mut boards) = tokio::sync::mpsc::unbounded_channel();
        let watching = {
            let (remote, info) = (remote.clone(), info.clone());
            tokio::spawn(async move {
                link::watch(
                    &remote,
                    &info,
                    selected,
                    usage_wanted,
                    session_usage_wanted,
                    |shown| {
                        if let Some(shown) = shown {
                            let _ = told.send(board(shown.work(), true, true, true));
                        }
                    },
                )
                .await
            })
        };
        let mut latest = async |wanted: &dyn Fn(&tsumugi_mobile::issues::Board) -> bool| {
            tokio::time::timeout(Duration::from_secs(30), async {
                loop {
                    let board = boards.recv().await.expect("the watch ended");
                    if wanted(&board) {
                        return board;
                    }
                }
            })
            .await
            .expect("the board never showed it")
        };

        let first = latest(&|b| {
            b.groups
                .iter()
                .any(|g| g.project.as_deref() == Some(&project))
                && b.groups
                    .iter()
                    .any(|g| g.issues.iter().any(|i| i.title == "Seed"))
        })
        .await;
        let seed = first
            .groups
            .iter()
            .find(|g| g.issues.iter().any(|i| i.title == "Seed"))
            .unwrap();
        assert_eq!(seed.kind, GroupKind::Directory);
        assert_eq!(seed.issues[0].number, seed_number);
        let directory = seed.directory.clone().unwrap();

        let save = async |board: &tsumugi_mobile::issues::Board, issue: &NewIssue| {
            let request = issue.request(board)?;
            Ok::<_, String>(
                link::create_issue(&remote, &info, request, &issue.images, &issue.files, || {
                    true
                })
                .await,
            )
        };
        let task = NewIssue {
            id: new_issue_id(),
            target: IssueTarget::Project {
                id: project.clone(),
            },
            title: "Fix login".into(),
            body: "It fails on Android.".into(),
            images: Vec::new(),
            files: Vec::new(),
        };
        let issue = NewIssue {
            id: new_issue_id(),
            target: IssueTarget::Directory {
                path: directory.clone(),
            },
            title: "Tidy notes".into(),
            body: String::new(),
            images: Vec::new(),
            files: Vec::new(),
        };
        assert_eq!(save(&first, &task).await, Ok(Outcome::Sent));
        assert_eq!(save(&first, &issue).await, Ok(Outcome::Sent));
        // A lost answer is asked again with the same id and saves nothing more.
        assert_eq!(save(&first, &task).await, Ok(Outcome::Sent));
        let mut other = task.clone();
        other.title = "Another".into();
        let refused = save(&first, &other).await.unwrap();
        assert!(matches!(refused, Outcome::Refused { .. }), "{refused:?}");
        let long = NewIssue {
            id: new_issue_id(),
            title: "x".repeat(26),
            ..task.clone()
        };
        assert!(
            save(&first, &long).await.is_err(),
            "refused before it is sent"
        );

        let after = latest(&|b| {
            b.groups
                .iter()
                .flat_map(|g| &g.issues)
                .filter(|i| i.title == "Fix login")
                .count()
                == 1
                && b.groups
                    .iter()
                    .flat_map(|g| &g.issues)
                    .any(|i| i.title == "Tidy notes")
        })
        .await;
        let group_of = |title: &str| {
            after
                .groups
                .iter()
                .find(|g| g.issues.iter().any(|i| i.title == title))
                .unwrap()
        };
        let (tasks, notes) = (group_of("Fix login"), group_of("Tidy notes"));
        assert_eq!(
            (tasks.kind, tasks.project.as_deref()),
            (GroupKind::Project, Some(project.as_str()))
        );
        assert_eq!(notes.directory.as_deref(), Some(directory.as_str()));
        let numbers: Vec<_> = after
            .groups
            .iter()
            .flat_map(|g| &g.issues)
            .map(|i| i.number)
            .collect();
        let mut distinct = numbers.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(numbers.len(), 3, "{numbers:?}");
        assert_eq!(distinct.len(), 3, "numbers are never shared: {numbers:?}");
        assert!(!numbers.contains(&0));
        assert_eq!(after.overview.projects[0].tasks.open, 1);
        assert_eq!(after.overview.issues.open, 2);

        // The number the phone shows is the one the command line lists.
        let listed = hosts.run(&["issue", "list", "--json"]);
        let numbered = |title: &str| {
            listed["result"]["issues"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["title"] == title)
                .unwrap()["number"]
                .as_u64()
                .unwrap()
        };
        assert_eq!(numbered("Fix login"), tasks.issues[0].number);
        assert_eq!(
            numbered("Tidy notes"),
            notes
                .issues
                .iter()
                .find(|i| i.title == "Tidy notes")
                .unwrap()
                .number
        );
        watching.abort();
    });
}
