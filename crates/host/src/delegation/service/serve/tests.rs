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
