use super::*;
use crate::settings::Settings;
use crate::testing::{message, record};

#[tokio::test]
async fn wait_returns_immediately_when_a_session_can_be_woken_by_messages() {
    use std::time::Duration;

    for agent in [Agent::Claude, Agent::Codex, Agent::Antigravity] {
        let (_dir, context, caller, _) = super::super::fixtures::watching(agent, None, Vec::new());
        let empty = tokio::time::timeout(
            Duration::from_secs(2),
            wait(
                &context,
                &caller,
                protocol::Wait {
                    timeout_seconds: Some(60),
                },
            ),
        )
        .await
        .expect("wait must answer without waiting for a message")
        .unwrap();

        assert_eq!(empty["message"], Value::Null, "{agent:?}");
        assert_eq!(empty["timed_out"], true, "{agent:?}");
        assert_eq!(
            empty["hint"], "No message yet. End your turn: Tsumugi wakes you when one arrives.",
            "{agent:?}"
        );
    }
}

#[tokio::test]
async fn a_disconnected_wait_leaves_later_messages_for_the_next_wait() {
    let (_dir, context, caller, _) = super::super::fixtures::watching(Agent::Pi, None, Vec::new());
    let (client, server) = tokio::io::duplex(64);
    let (mut read, _write) = tokio::io::split(server);
    let (ctx, session) = (context.clone(), caller.clone());
    let waiting = tokio::spawn(async move {
        until_disconnected(
            &mut read,
            super::super::commands::wait(
                &ctx,
                &session,
                protocol::Wait {
                    timeout_seconds: Some(20),
                },
            ),
        )
        .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    drop(client);
    let disconnected = tokio::time::timeout(std::time::Duration::from_secs(2), waiting)
        .await
        .unwrap()
        .unwrap();
    assert!(disconnected.is_none());
    let id = caller.id;
    context
        .call(move |store| {
            let (sender, _) = store.register(crate::delegation::store::NewSession {
                parent: None,
                agent: Agent::Claude,
                profile: tsumugi_model::profile::ProfileId::builtin(Agent::Claude),
                home: None,
                name: "sender".into(),
                cwd: "/repo".into(),
                launch: Settings::default(),
                model: None,
                permissions: Default::default(),
                started_ms: 1,
                name_given: false,
                code: None,
            })?;
            store.send(sender, id, "after disconnect")
        })
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let found = super::super::commands::wait(
        &context,
        &caller,
        protocol::Wait {
            timeout_seconds: Some(0),
        },
    )
    .await
    .unwrap();
    assert!(
        found["message"]["content"]
            .as_str()
            .unwrap()
            .contains("after disconnect")
    );
}

#[test]
fn a_message_names_its_sender_by_its_code_and_where_it_works() {
    let sender = record("review").build();
    let message = message(sender.id, SessionId::new()).body("done").build();
    let read = envelope(&message, Some(&sender), None);
    assert!(
        read.starts_with(&format!("[message] from review ({})", sender.code)),
        "{read}"
    );
    assert!(read.ends_with("\ndone"), "{read}");
    let unknown = envelope(&message, None, None);
    assert!(unknown.contains(&sender.id.to_string()), "{unknown}");
}

#[test]
fn a_message_from_the_session_that_opened_the_recipient_says_so() {
    let opener = record("lead").build();
    let message = message(opener.id, SessionId::new()).body("wrap up").build();

    let from_opener = envelope(&message, Some(&opener), Some(opener.id));
    let from_peer = envelope(&message, Some(&opener), Some(SessionId::new()));
    let unopened = envelope(&message, Some(&opener), None);

    assert!(
        from_opener.starts_with(&format!(
            "[message] from lead ({}), the session that opened you, working in",
            opener.code
        )),
        "{from_opener}"
    );
    assert!(from_opener.ends_with("\nwrap up"), "{from_opener}");
    assert!(!from_peer.contains("opened you"), "{from_peer}");
    assert!(!unopened.contains("opened you"), "{unopened}");
}

#[test]
fn a_recipient_is_found_by_its_code_or_its_id_and_nothing_else() {
    use crate::delegation::store::NewSession;
    let dir = tempfile::tempdir().unwrap();
    let mut store = crate::delegation::store::tests::prepared_at(&dir.path().join("state.sqlite3"));
    let (id, _) = store
        .register(NewSession {
            parent: None,
            agent: Agent::Claude,
            profile: tsumugi_model::profile::ProfileId::builtin(Agent::Claude),
            home: None,
            name: "review".into(),
            cwd: "/repo".into(),
            launch: Settings::default(),
            model: None,
            permissions: Default::default(),
            started_ms: 1,
            name_given: false,
            code: Some("k7f3".parse().unwrap()),
        })
        .unwrap();

    assert_eq!(addressed(&store, "k7f3").unwrap(), id);
    assert_eq!(addressed(&store, &id.to_string()).unwrap(), id);
    for unknown in ["zzzz", "review", ""] {
        assert_eq!(
            addressed(&store, unknown).unwrap_err().code,
            Code::NotFound,
            "{unknown}"
        );
    }
}

#[test]
fn a_codex_subagent_cannot_act_for_the_session_it_runs_in() {
    let codex = record("review")
        .agent(Agent::Codex)
        .conversation("thread-a")
        .build();
    assert!(from_own_conversation(&codex, Some("thread-a")).is_ok());
    assert_eq!(
        from_own_conversation(&codex, Some("thread-b"))
            .unwrap_err()
            .code,
        Code::Refused
    );
    let fresh = record("review").agent(Agent::Codex).build();
    assert!(from_own_conversation(&fresh, Some("thread-b")).is_ok());
    let claude = record("review").conversation("x").build();
    assert!(from_own_conversation(&claude, Some("y")).is_ok());
}

/// A session recorded in the context's store, and the credential it acts with.
async fn credentialed(context: &Context) -> (SessionId, String) {
    context
        .call(|store| {
            store.register(crate::delegation::store::NewSession {
                parent: None,
                agent: Agent::Claude,
                profile: tsumugi_model::profile::ProfileId::builtin(Agent::Claude),
                home: None,
                name: "bridged".into(),
                cwd: "/repo".into(),
                launch: Settings::default(),
                model: None,
                permissions: Default::default(),
                started_ms: 1,
                name_given: false,
                code: None,
            })
        })
        .await
        .unwrap()
}

fn request(credential: &str, command: Command) -> Request {
    Request {
        version: VERSION,
        credential: credential.into(),
        command,
        client: None,
        thread: None,
    }
}

#[tokio::test]
async fn obsidian_vault_dispatch_checks_session_credentials_and_reads_the_current_environment() {
    use crate::environment::{Environment, run};
    use tsumugi_protocol::{Answer, Ask, ObsidianVaultEdit, ObsidianVaultStatus as Status};

    let (dir, context, _, _) = super::super::fixtures::conversation_watch("bot");
    let (_, original) = credentialed(&context).await;
    let (_, replacement) = credentialed(&context).await;
    let environment = Environment::at("work", dir.path()).unwrap();
    run(Some(environment), async {
        let command = Command::ObsidianVault(protocol::ObsidianVault {
            intent: protocol::VaultIntent::Read,
        });
        assert_eq!(
            dispatch(&context, request("unauthenticated", command.clone()))
                .await
                .unwrap_err()
                .code,
            Code::Refused
        );

        let config = crate::paths::config_dir();
        std::fs::create_dir_all(&config).unwrap();
        let absent = dir.path().join("absent");
        let kept = serde_json::json!({
            "path": absent.join("Vault"),
            "resolved": absent.join("Vault"),
            "mount": { "point": absent, "source": [], "root": [], "kind": [], "id": null }
        });
        crate::config::write(&config.join("obsidian-vault.json"), &kept.to_string()).unwrap();
        let asks = crate::asks::asks(
            context.watched.clone(),
            Arc::new(tokio::sync::watch::Sender::new(None)),
        );
        assert!(matches!(asks(Ask::ReadObsidianVault).await,
            Answer::ObsidianVault { vault } if vault.path.is_some()
                && matches!(vault.status, Status::Unmounted | Status::Unsupported)));
        let first = dispatch(&context, request(&original, command.clone()))
            .await
            .unwrap();
        assert!(matches!(
            first["status"].as_str(),
            Some("unmounted" | "unsupported")
        ));
        assert!(first.get("path").is_none());

        assert!(
            matches!(asks(Ask::SetObsidianVault { edit: ObsidianVaultEdit::Clear }).await,
            Answer::ObsidianVault { vault } if vault.status == Status::Unset)
        );
        let later = dispatch(&context, request(&replacement, command))
            .await
            .unwrap();
        assert_eq!(later, serde_json::json!({ "status": "unset" }));
    })
    .await;
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
#[tokio::test]
async fn obsidian_vault_settings_selection_reaches_the_home_chat_from_desktop_and_android() {
    use crate::delegation::{app, bridge, store::NewSession};
    use crate::environment::{Environment, run};
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    use tsumugi_model::profile::ProfileId;
    use tsumugi_protocol::{
        Answer, Ask, ObsidianVault, ObsidianVaultEdit, ObsidianVaultStatus, TerminalHostStanding,
        TreeChange, testing::listed,
    };

    #[derive(Clone)]
    struct InProcess(Context, String);

    impl bridge::Daemon for InProcess {
        async fn ask(&self, command: Command, thread: Option<String>) -> Result<Value> {
            let mut request = request(&self.1, command);
            request.thread = thread;
            dispatch(&self.0, request).await
        }
    }

    let (dir, mut context, _, _) = super::super::fixtures::conversation_watch("bot");
    let vault = tempfile::tempdir_in(dir.path()).unwrap();
    let expected = tsumugi_sys::fs::canonicalize(vault.path()).unwrap();
    let environment = Environment::at("work", dir.path()).unwrap();
    run(Some(environment), async {
        let root = app::root();
        assert!(root.starts_with(dir.path()));
        std::fs::create_dir_all(&root).unwrap();
        context.store = Arc::new(std::sync::Mutex::new(
            Store::open(&app::database(&root)).unwrap(),
        ));
        let terminal_id = crate::sessions::hex(12);
        let (running, token) = context
            .call(|store| {
                store.create_project("project-id", "API", "")?;
                store.create_bot("bot-id", "project-id", "Reviewer", "", None, None)?;
                let home = tsumugi_model::bot::home(
                    &crate::projects::projects_root(),
                    "project-id",
                    "bot-id",
                );
                let (id, token) = store.register(NewSession {
                    parent: None,
                    agent: Agent::Codex,
                    profile: ProfileId::builtin(Agent::Codex),
                    home: None,
                    name: "Reviewer".into(),
                    cwd: home,
                    launch: Settings::default(),
                    model: None,
                    permissions: Default::default(),
                    started_ms: 1,
                    name_given: false,
                    code: None,
                })?;
                store.attach(id, 12, None)?;
                Ok((id, token))
            })
            .await
            .unwrap();
        let mut session = tsumugi_model::testing::session(&terminal_id)
            .agent(Agent::Codex)
            .build();
        session.home_chat = Some("bot-id".into());
        context.watched.record([TreeChange::Listed {
            listed: Box::new(listed().session(session).build()),
        }]);

        let judged = Arc::new(tokio::sync::watch::Sender::new(Some(Ok(
            TerminalHostStanding::Works,
        ))));
        let asks = crate::asks::asks(context.watched.clone(), judged);
        assert_eq!(
            asks(Ask::SetObsidianVault {
                edit: ObsidianVaultEdit::Select {
                    path: vault.path().into()
                },
            })
            .await,
            Answer::ObsidianVault {
                vault: ObsidianVault {
                    path: Some(vault.path().into()),
                    status: ObsidianVaultStatus::Ready,
                },
            }
        );

        assert_eq!(
            asks(Ask::OpenBotChat {
                id: "bot-id".into(),
                fresh: false,
                force: false
            })
            .await,
            Answer::Done
        );
        let desktop = crate::bots::open_chat(&context.watched, "bot-id".into(), false, None)
            .await
            .unwrap();
        assert_eq!(desktop.session.id, running);
        assert_eq!(desktop.session.terminal, Some(12));

        let (client, server) = tokio::io::duplex(4096);
        let (input, output) = tokio::io::split(server);
        let (read, mut write) = tokio::io::split(client);
        let mut read = BufReader::new(read);
        let bridge = crate::environment::spawn(bridge::run(
            BufReader::new(input),
            output,
            InProcess(context, token),
            false,
        ));
        let initialize = json!({
            "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": "2025-11-25" }
        });
        protocol::write_frame(&mut write, &initialize)
            .await
            .unwrap();
        let ready: Value =
            serde_json::from_slice(&protocol::read_frame(&mut read).await.unwrap()).unwrap();
        assert_eq!(ready["result"]["protocolVersion"], "2025-11-25");

        for (id, intent) in [(1, "read"), (2, "save")] {
            if intent == "save" {
                let phone = crate::environment::asked_remotely(
                    true,
                    asks(Ask::EnterBotChat {
                        project: "project-id".into(),
                        bot: "bot-id".into(),
                    }),
                )
                .await;
                assert_eq!(
                    phone,
                    Answer::BotChat {
                        session: terminal_id.clone()
                    }
                );
            }
            let call = json!({
                "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": { "name": "obsidian_vault", "arguments": { "intent": intent } }
            });
            protocol::write_frame(&mut write, &call).await.unwrap();
            let bytes = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                protocol::read_frame(&mut read),
            )
            .await
            .unwrap()
            .unwrap();
            let response: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(response["id"], id);
            assert_eq!(response["result"]["isError"], false, "{response}");
            let resolved: Value =
                serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap())
                    .unwrap();
            assert_eq!(resolved, json!({ "path": expected, "status": "ready" }));
        }
        write.shutdown().await.unwrap();
        bridge.await.unwrap().unwrap();
        assert!(read.fill_buf().await.unwrap().is_empty());
        assert!(vault.path().read_dir().unwrap().next().is_none());
    })
    .await;
}

#[tokio::test]
async fn a_session_is_known_to_reach_mcp_by_a_command_that_is_no_hooks() {
    use crate::delegation::reach::{NoMcp, lacking};
    let (_dir, context, _, _) = super::super::fixtures::conversation_watch("lead");
    let (hooked, hook_credential) = credentialed(&context).await;
    let (bridged, credential) = credentialed(&context).await;
    crate::delegation::reach::started(hooked);
    crate::delegation::reach::started(bridged);

    dispatch(&context, request(&hook_credential, Command::Next))
        .await
        .unwrap();
    dispatch(&context, request(&credential, Command::Context))
        .await
        .unwrap();

    assert_eq!(lacking(hooked, Agent::Claude), Some(NoMcp::NeverConnected));
    assert_eq!(lacking(bridged, Agent::Claude), None);
}

#[tokio::test]
async fn a_request_of_another_protocol_version_marks_its_session_and_a_request_of_none_marks_nothing()
 {
    use crate::delegation::reach::{NoMcp, lacking};
    let (_dir, context, _, _) = super::super::fixtures::conversation_watch("lead");
    let (id, credential) = credentialed(&context).await;
    let (other, _) = credentialed(&context).await;

    other_version(&context, b"not json").await;
    other_version(&context, br#"{"version": 99, "credential": "unknown"}"#).await;
    other_version(
        &context,
        format!(r#"{{"version": {VERSION}, "credential": "{credential}"}}"#).as_bytes(),
    )
    .await;
    assert_eq!(lacking(id, Agent::Claude), None);
    other_version(
        &context,
        format!(r#"{{"version": 99, "credential": "{credential}", "command": {{"op": "later"}}}}"#)
            .as_bytes(),
    )
    .await;

    assert_eq!(lacking(id, Agent::Claude), Some(NoMcp::OtherVersion));
    assert_eq!(lacking(other, Agent::Claude), None);
}

#[tokio::test]
async fn a_proxy_that_goes_away_withdraws_the_question_it_waited_on() {
    let (_dir, context, mut caller, _) = super::super::fixtures::conversation_watch("lead");
    caller.terminal = Some(0x5a44);
    let session = tsumugi_model::daemon::hex(0x5a44);
    let (client, server) = tokio::io::duplex(64);
    let (mut read, _write) = tokio::io::split(server);
    let (ctx, who) = (context.clone(), caller.clone());
    let waiting = tokio::spawn(async move {
        until_disconnected(
            &mut read,
            super::super::commands::connector_approval(
                &ctx,
                &who,
                protocol::ConnectorApproval {
                    question: tsumugi_protocol::ChoiceQuestion {
                        header: "Google Drive".into(),
                        text: "Trash it?".into(),
                        options: vec![tsumugi_protocol::ChoiceOption {
                            label: "Allow once".into(),
                            about: String::new(),
                        }],
                        multiple: false,
                        allows_own: false,
                    },
                    timeout_seconds: 600,
                },
            ),
        )
        .await
    });
    while !crate::approvals::holds(&session) {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    drop(client);

    let ended = tokio::time::timeout(std::time::Duration::from_secs(2), waiting)
        .await
        .unwrap()
        .unwrap();
    assert!(ended.is_none(), "the request ended with the connection");
    assert!(
        !crate::approvals::holds(&session),
        "the question is withdrawn with it"
    );
}

fn as_client(grant: protocol::Grant, command: Command) -> Request {
    Request {
        client: Some(grant),
        ..request("", command)
    }
}

fn command_of(json: serde_json::Value) -> Command {
    serde_json::from_value(json).unwrap()
}

#[tokio::test]
async fn a_request_that_names_a_client_is_served_as_the_client_whatever_credential_it_holds() {
    use protocol::Grant;
    let (_dir, context, _, _) = super::super::fixtures::conversation_watch("lead");
    let (_, credential) = credentialed(&context).await;
    // A session's own commands are no client's, even with the session's
    // credential in hand.
    for command in [
        Command::AwaitReply,
        Command::Timeline,
        Command::ResetHomeChat,
        command_of(serde_json::json!({"op": "close"})),
        command_of(
            serde_json::json!({"op": "report_done", "outcome": "succeeded", "summary": "x"}),
        ),
    ] {
        let mut asked = as_client(Grant::Start, command.clone());
        asked.credential = credential.clone();
        let refused = dispatch(&context, asked).await.unwrap_err();
        assert_eq!(refused.code, Code::Refused, "{command:?}");
    }
    // The same request without the client is the session's, and works.
    let mut session = request(&credential, Command::Timeline);
    session.client = None;
    dispatch(&context, session).await.unwrap();
}

#[tokio::test]
async fn a_client_is_answered_only_for_what_its_grant_allows() {
    use protocol::Grant;
    let (dir, context, _, _) = super::super::fixtures::conversation_watch("lead");
    let work = dir.path().to_string_lossy().into_owned();
    let read = vec![
        Command::Context,
        Command::Models,
        Command::Projects,
        command_of(serde_json::json!({"op": "sessions"})),
        command_of(serde_json::json!({"op": "local_issues"})),
    ];
    let write = vec![
        command_of(
            serde_json::json!({"op": "create_local_issue", "title": "t", "body": "b", "dir": work}),
        ),
        command_of(serde_json::json!({"op": "bot_chat", "bot": "nobody"})),
    ];
    let start = vec![
        command_of(serde_json::json!({"op": "start_local_issue", "issue": "nope"})),
        command_of(
            serde_json::json!({"op": "start_task", "project": "none", "title": "t", "body": "b"}),
        ),
    ];
    let refused = |outcome: Result<Value>| {
        matches!(
            outcome,
            Err(Error {
                code: Code::Refused,
                ..
            })
        )
    };
    for (grant, allowed, left_out) in [
        (Grant::Read, vec![&read], vec![&write, &start]),
        (Grant::Write, vec![&read, &write], vec![&start]),
        (Grant::Start, vec![&read, &write, &start], vec![]),
    ] {
        for command in allowed.into_iter().flatten() {
            let outcome = dispatch(&context, as_client(grant, command.clone())).await;
            // Refused by the grant would say Refused; the commands that reach
            // their work may fail for other reasons, such as an unknown bot.
            assert!(!refused(outcome), "{grant:?} {command:?}");
        }
        for command in left_out.into_iter().flatten() {
            let outcome = dispatch(&context, as_client(grant, command.clone())).await;
            assert!(refused(outcome), "{grant:?} {command:?}");
        }
    }
}

#[tokio::test]
async fn nothing_a_client_reads_holds_the_credential_of_a_session() {
    use protocol::Grant;
    let (_dir, context, _, _) = super::super::fixtures::conversation_watch("lead");
    let (_, credential) = credentialed(&context).await;
    context
        .call(|store| store.create_project("p1", "EC", ""))
        .await
        .unwrap();
    let mut told = String::new();
    for command in [
        Command::Context,
        Command::Models,
        Command::Projects,
        command_of(serde_json::json!({"op": "sessions"})),
        command_of(serde_json::json!({"op": "local_issues"})),
        command_of(serde_json::json!({"op": "bots", "project": "EC"})),
    ] {
        let answer = dispatch(&context, as_client(Grant::Read, command.clone()))
            .await
            .unwrap_or_else(|error| panic!("{command:?}: {error}"));
        told.push_str(&answer.to_string());
    }
    assert!(told.contains("bridged"), "the session is listed: {told}");
    assert!(!told.contains(&credential), "{told}");
}

#[tokio::test]
async fn a_receipt_checks_only_its_message_and_recipient_and_can_be_repeated() {
    let (dir, context, _, _) = super::super::fixtures::conversation_watch("lead");
    let (from, sender) = credentialed(&context).await;
    let (to, recipient) = credentialed(&context).await;
    let (id, old) = context
        .call(move |store| {
            let old = store.send(from, to, "old")?;
            store.delivered(old)?;
            Ok((store.send(from, to, "new")?, old))
        })
        .await
        .unwrap();
    let receipt = |token: &str| request(token, Command::Delivered { id });
    assert_eq!(
        dispatch(&context, receipt(&sender)).await.unwrap_err().code,
        Code::Refused
    );
    assert_eq!(
        context
            .store
            .lock()
            .unwrap()
            .next_undelivered(to)
            .unwrap()
            .unwrap()
            .id,
        id
    );

    // Reading all of this session's history would now fail.
    rusqlite::Connection::open(dir.path().join("state.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE messages SET body = X'FF' WHERE id = ?1",
            [old.to_string()],
        )
        .unwrap();
    for _ in 0..2 {
        assert_eq!(
            dispatch(&context, receipt(&recipient)).await.unwrap(),
            Value::Null
        );
    }
    assert!(
        context
            .store
            .lock()
            .unwrap()
            .next_undelivered(to)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        dispatch(&context, receipt(&sender)).await.unwrap_err().code,
        Code::Refused
    );
}
