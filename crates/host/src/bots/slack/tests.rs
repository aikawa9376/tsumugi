use super::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

#[test]
fn long_slack_replies_preserve_unicode_and_normalize_line_endings() {
    let text = format!("first\r\n{}\rlast", "猫".repeat(3000));
    let parts = reply_parts(&text);
    assert!(parts.len() >= 3);
    assert!(parts.iter().all(|part| plain(part, 4000)));
    assert_eq!(
        parts.concat(),
        text.replace("\r\n", "\n").replace('\r', "\n")
    );
}

#[test]
fn refused_slack_credentials_stop_the_worker() {
    assert!(matches!(startup_failure(refused("invalid")), Failure::Auth));
}

#[test]
fn a_delivery_pass_dispatches_only_one_dm() {
    let mut pass = Pass::default();
    assert!(pass.can_dispatch());
    pass.delivered(false);
    assert!(!pass.can_dispatch());
    assert!(pass.pending);
}

#[test]
fn a_dm_put_off_holds_back_those_after_it() {
    let mut pass = Pass::default();
    assert!(pass.can_dispatch());
    pass.defer();
    assert!(!pass.can_dispatch());
    assert!(pass.pending && !pass.dispatched);
}

#[tokio::test(start_paused = true)]
async fn socket_traffic_defers_idle_pings_but_cannot_replace_a_pong() {
    let (client, server) = tokio::io::duplex(8192);
    let peer = tokio::spawn(async move {
        let mut ws = tokio_tungstenite::accept_async(server).await.unwrap();
        let hello = Message::text(r#"{"type":"hello","connection_info":{"app_id":"A1"}}"#);
        ws.send(hello.clone()).await.unwrap();
        tokio::time::sleep(Duration::from_secs(40)).await;
        ws.send(hello).await.unwrap();
        tokio::time::sleep(Duration::from_secs(40)).await;
        ws.send(Message::Ping(vec![1].into())).await.unwrap();
        assert!(matches!(ws.next().await, Some(Ok(Message::Pong(_)))));
        let start = tokio::time::Instant::now();
        assert!(matches!(ws.next().await, Some(Ok(Message::Ping(_)))));
        assert!(start.elapsed() >= Duration::from_secs(60));
        tokio::time::sleep(Duration::from_secs(30)).await;
    });
    let (ws, _) = tokio_tungstenite::client_async("ws://localhost", client)
        .await
        .unwrap();
    let start = tokio::time::Instant::now();
    let result = socket(ws, "A1", Duration::from_secs(60), WAIT, |_| async {
        Ok(())
    })
    .await;
    assert!(matches!(result, Err(Failure::Retry)));
    assert!((155..157).contains(&start.elapsed().as_secs()));
    peer.await.unwrap();
}

fn dm() -> Value {
    json!({"type":"events_api","envelope_id":"en","payload":{"type":"event_callback","team_id":"T1","api_app_id":"A1","event_id":"Ev1","event":{"type":"message","channel_type":"im","channel":"D1","user":"U1","text":"private","ts":"1.000000"}}})
}

#[test]
fn only_bound_human_dms() {
    let mut v = dm();
    assert!(message(&v, "T1", "A1").is_some());
    assert!(message(&v, "T2", "A1").is_none());
    assert!(message(&v, "T1", "A2").is_none());
    for key in ["subtype", "bot_id", "app_id"] {
        let mut bad = dm();
        bad["payload"]["event"][key] = Value::Null;
        assert!(message(&bad, "T1", "A1").is_none());
    }
    v["payload"]["event"]["channel_type"] = json!("channel");
    assert!(message(&v, "T1", "A1").is_none());
}

#[test]
fn pending_retry_and_revocation() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let mut db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE bots(id TEXT PRIMARY KEY,name TEXT); INSERT INTO bots VALUES('b','Bot'),('c','Other');").unwrap();
    db.execute_batch(SCHEMA).unwrap();
    register(&db, "b", "T1", "A1", "Team").unwrap();
    assert!(
        register(&db, "c", "T1", "A1", "Team")
            .unwrap_err()
            .message
            .contains("Bot")
    );
    change(&db, "b", &Action::Enabled(true)).unwrap();
    let v = dm();
    let m = message(&v, "T1", "A1").unwrap();
    receive(&mut db, "b", &m).unwrap();
    assert_eq!(state(&db, "b").unwrap().pending.len(), 1);
    assert_eq!(unnamed(&db, "b").unwrap().as_deref(), Some("U1"));
    save_name(&db, "b", "U1", "Ada").unwrap();
    assert_eq!(unnamed(&db, "b").unwrap(), None);
    assert_eq!(state(&db, "b").unwrap().names["U1"], "Ada");
    assert!(
        !std::fs::read(&path)
            .unwrap()
            .windows(7)
            .any(|w| w == b"private")
    );
    change(&db, "b", &Action::Allow("U1".into())).unwrap();
    assert_eq!(state(&db, "b").unwrap().names["U1"], "Ada");
    receive(&mut db, "b", &m).unwrap();
    assert!(jobs(&db, "b").unwrap().is_empty());
    let m = MessageData { id: "Ev2", ..m };
    receive(&mut db, "b", &m).unwrap();
    drop(db);
    let mut db = Connection::open(path).unwrap();
    receive(&mut db, "b", &m).unwrap();
    assert_eq!(jobs(&db, "b").unwrap().len(), 1);
    assert!(!state(&db, "b").unwrap().automatic_replies);
    claim(&db, "b", "Ev2", false).unwrap().unwrap();
    assert!(jobs(&db, "b").unwrap().is_empty());
    requeue(&db, "b", "Ev2", "private").unwrap();
    assert_eq!(jobs(&db, "b").unwrap()[0].body.as_deref(), Some("private"));
    claim(&db, "b", "Ev2", false).unwrap().unwrap();
    change(&db, "b", &Action::Revoke("U1".into())).unwrap();
    requeue(&db, "b", "Ev2", "private").unwrap();
    assert!(jobs(&db, "b").unwrap().is_empty());
}

#[test]
fn secrets_stay_private() {
    let tokens = Tokens::parse("xapp-1-A1-secret\nxoxb-secret").unwrap();
    assert!(!format!("{tokens:?}").contains("secret"));
    assert!(Tokens::parse("bad\nxoxb-secret").is_err());
    for bad in [
        "ws://slack.com",
        "wss://evilslack.com",
        "wss://slack.com@evil.org",
        "wss://slack.com.evil.org",
    ] {
        assert!(!safe_url(bad));
    }
    assert!(safe_url("wss://wss-primary.slack.com/link/?ticket=secret"));
}

#[test]
fn interrupted_work_is_never_replayed() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE bots(id TEXT PRIMARY KEY); INSERT INTO bots VALUES('b')")
        .unwrap();
    db.execute_batch(SCHEMA).unwrap();
    db.execute_batch(
        "INSERT INTO slack_apps(bot,team,app,workspace,enabled) VALUES('b','T','A','team',1);
 INSERT INTO slack_events(bot,id,status,body) VALUES('b','1','dispatching',NULL),
 ('b','2','replying',NULL),('b','3','dispatching','not typed yet'),('b','4','dispatching','typed');",
    )
    .unwrap();
    assert!(typing(&db, "b", "4").unwrap());
    assert!(!typing(&db, "b", "2").unwrap());
    recover(&db, "b").unwrap();
    let queued: String = db
        .query_row(
            "SELECT id FROM slack_events WHERE status='queued'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(queued, "3");
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM slack_events WHERE status='uncertain'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        3
    );
}

#[tokio::test]
async fn fake_socket_acks_after_storage_and_disconnects() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let stored = Arc::new(AtomicBool::new(false));
    let flag = stored.clone();
    let (client, server) = tokio::io::duplex(8192);
    let server = tokio::spawn(async move {
        let mut ws = tokio_tungstenite::accept_async(server).await.unwrap();
        for v in [
            json!({"type":"hello","connection_info":{"app_id":"A1"}}),
            dm(),
        ] {
            ws.send(Message::text(v.to_string())).await.unwrap();
        }
        let ack = ws.next().await.unwrap().unwrap();
        assert!(flag.load(Ordering::SeqCst));
        assert_eq!(ack.to_text().unwrap(), r#"{"envelope_id":"en"}"#);
        ws.send(Message::text(r#"{"type":"disconnect"}"#))
            .await
            .unwrap();
    });
    let (ws, _) = tokio_tungstenite::client_async("ws://localhost", client)
        .await
        .unwrap();
    assert!(
        socket(ws, "A1", WAIT, WAIT, |v| {
            let stored = stored.clone();
            async move {
                if v["type"] == "events_api" {
                    stored.store(true, Ordering::SeqCst);
                }
                Ok(())
            }
        })
        .await
        .is_ok()
    );
    server.await.unwrap();
}

#[tokio::test]
async fn fake_authentication_failure_is_terminal() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let _ = stream.read(&mut [0; 2048]).await.unwrap();
        stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"ok\":false,\"error\":\"invalid_auth\"}").await.unwrap();
    });
    assert!(matches!(
        api(&url, "secret", json!({})).await,
        Err(Failure::Auth)
    ));
}

#[test]
fn reply_requires_continuous_opt_in_and_is_claimed_once() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE bots(id TEXT PRIMARY KEY,name TEXT); INSERT INTO bots VALUES('b','Bot')",
    )
    .unwrap();
    db.execute_batch(SCHEMA).unwrap();
    register(&db, "b", "T1", "A1", "Team").unwrap();
    for a in [
        Action::Enabled(true),
        Action::Allow("U1".into()),
        Action::AutoReply(true),
    ] {
        change(&db, "b", &a).unwrap();
    }
    for id in ["Ev1", "Ev2", "Ev3", "Ev4", "Ev5"] {
        let v = dm();
        receive(
            &mut db,
            "b",
            &MessageData {
                id,
                ..message(&v, "T1", "A1").unwrap()
            },
        )
        .unwrap();
        assert_eq!(claim(&db, "b", id, false).unwrap(), Some(true));
        assert_eq!(claim(&db, "b", id, false).unwrap(), None);
        finish(&db, "b", id, Some(("session".into(), "ref".into()))).unwrap();
    }
    settle(&db, "b", "Ev4").unwrap();
    assert_eq!(claim(&db, "b", "Ev5", true).unwrap(), Some(true));
    posted(&db, "b", "Ev5", false).unwrap();
    assert_eq!(jobs(&db, "b").unwrap().len(), 3);
    assert_eq!(claim(&db, "b", "Ev1", true).unwrap(), Some(true));
    assert_eq!(claim(&db, "b", "Ev1", true).unwrap(), None);
    assert!(still_replying(&db, "b", "Ev1").unwrap());
    db.execute("UPDATE slack_events SET deadline=0 WHERE id='Ev2'", [])
        .unwrap();
    assert_eq!(claim(&db, "b", "Ev2", true).unwrap(), None);
    change(&db, "b", &Action::AutoReply(false)).unwrap();
    change(&db, "b", &Action::AutoReply(true)).unwrap();
    assert_eq!(claim(&db, "b", "Ev3", true).unwrap(), None);
    assert!(!still_replying(&db, "b", "Ev1").unwrap());
}

#[tokio::test]
async fn no_ack_on_storage_failure() {
    let (client, server) = tokio::io::duplex(8192);
    let server = tokio::spawn(async move {
        let mut ws = tokio_tungstenite::accept_async(server).await.unwrap();
        for v in [
            json!({"type":"hello","connection_info":{"app_id":"A1"}}),
            dm(),
        ] {
            ws.send(Message::text(v.to_string())).await.unwrap();
        }
        assert!(!matches!(ws.next().await, Some(Ok(Message::Text(_)))));
    });
    let (ws, _) = tokio_tungstenite::client_async("ws://localhost", client)
        .await
        .unwrap();
    assert!(matches!(
        socket(ws, "A1", WAIT, WAIT, |v| async move {
            if v["type"] == "events_api" {
                Err(Failure::Storage)
            } else {
                Ok(())
            }
        })
        .await,
        Err(Failure::Storage)
    ));
    server.await.unwrap();
}

#[test]
fn credentials_are_private_and_forgotten_with_the_bot() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let t = Tokens::parse("xapp-1-A1-secret\nxoxb-secret").unwrap();
    {
        let _lock = connectors::locked(dir, "b", KEY).unwrap();
        connectors::save(dir, "b", KEY, &t).unwrap();
    }
    let path = connectors::file(dir, "b", KEY);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
    connectors::forget_bot(dir, "b");
    assert!(!path.exists());
}

#[test]
fn pending_is_bounded_and_ignore_does_not_allow() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE bots(id TEXT PRIMARY KEY,name TEXT); INSERT INTO bots VALUES('b','Bot')",
    )
    .unwrap();
    db.execute_batch(SCHEMA).unwrap();
    register(&db, "b", "T1", "A1", "Team").unwrap();
    change(&db, "b", &Action::Enabled(true)).unwrap();
    let v = dm();
    for i in 1..=101 {
        receive(
            &mut db,
            "b",
            &MessageData {
                id: &format!("Ev{i}"),
                user: &format!("U{i}"),
                ..message(&v, "T1", "A1").unwrap()
            },
        )
        .unwrap();
    }
    assert_eq!(state(&db, "b").unwrap().pending.len(), 100);
    change(&db, "b", &Action::Ignore("U101".into())).unwrap();
    let s = state(&db, "b").unwrap();
    assert_eq!(s.pending.len(), 99);
    assert!(s.allowed.is_empty());
}

#[tokio::test]
async fn fake_upgrade_detects_a_dead_socket_and_handles_ping() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/?ticket=private", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        ws.send(Message::text(
            r#"{"type":"hello","connection_info":{"app_id":"A1"}}"#,
        ))
        .await
        .unwrap();
        ws.send(Message::Ping(vec![1].into())).await.unwrap();
        assert!(matches!(ws.next().await,Some(Ok(Message::Pong(bytes))) if bytes.as_ref()==[1]));
        assert!(matches!(ws.next().await, Some(Ok(Message::Ping(_)))));
        // Keep the socket open without flushing the automatic pong.
        tokio::time::sleep(Duration::from_millis(400)).await;
    });
    let ws = upgrade(&url).await.unwrap();
    let result = socket(
        ws,
        "A1",
        Duration::from_millis(150),
        Duration::from_millis(150),
        |_| async { Ok(()) },
    )
    .await;
    assert!(matches!(result, Err(Failure::Retry)));
    server.await.unwrap();
}

#[tokio::test]
async fn names_are_optional_and_safe_to_display() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/users.info", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = [0; 2048];
        let n = stream.read(&mut bytes).await.unwrap();
        assert!(bytes[..n].starts_with(b"GET /users.info?user=U1 "));
        let body = json!({"ok":true,"user":{"profile":{"display_name":format!("A\n\u{202e}{}", "b".repeat(100))}}});
        stream
            .write_all(format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{body}").as_bytes())
            .await
            .unwrap();
    });
    assert_eq!(
        display_name(&url, "secret", "U1").await,
        format!("A{}", "b".repeat(79))
    );
    server.await.unwrap();
    assert_eq!(display_name(&url, "secret", "U1").await, "");
}
