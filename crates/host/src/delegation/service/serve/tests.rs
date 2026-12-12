use super::*;
use crate::settings::Settings;
use crate::testing::{message, record};

#[tokio::test]
async fn a_disconnected_wait_leaves_later_messages_for_the_next_wait() {
    let (_dir, context, caller, _) = super::super::fixtures::conversation_watch("lead");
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
    tokio::time::timeout(std::time::Duration::from_secs(2), waiting)
        .await
        .unwrap()
        .unwrap();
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
    use crate::delegation::store::{NewSession, Store};
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("state.sqlite3")).unwrap();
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
