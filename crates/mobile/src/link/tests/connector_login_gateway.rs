use super::images::through_gateway_reads_at;
use super::*;
use crate::connector_login::{self as login, ConnectorLoginOutcome};
use tokio::io::{AsyncWriteExt, BufReader};
use tsumugi_protocol::{
    BOT_CONNECTOR_LOGIN, CATCH_UP, MOBILE_EFFORT, MOBILE_READINESS, REVIEW_RESUME, Secret,
    TASK_OVERLAPS,
};

fn start() -> Ask {
    Ask::StartBotConnectorLogin {
        project: "p".into(),
        bot: "b".into(),
        connector: "slack".into(),
    }
}

async fn run(version: Version, asks: Vec<(Ask, Answer)>, ask: Ask) -> Result<Answer, String> {
    through_gateway_reads_at(version, asks, |remote, identity| async move {
        connector_login::run(&remote, &identity, ask, || true).await
    })
    .await
}

#[test]
fn signing_in_checks_exact_version_59_advertisement() {
    let mut hello = Hello {
        speaks: vec![CATCH_UP, TASK_OVERLAPS, MOBILE_READINESS],
        build: "old".into(),
        endpoint: None,
        terminal: None,
        mutation_epoch: None,
    };
    assert!(!connector_login::supported(&hello, MOBILE_READINESS));
    hello.speaks.push(BOT_CONNECTOR_LOGIN);
    assert!(!connector_login::supported(&hello, MOBILE_READINESS));
    assert!(connector_login::supported(&hello, BOT_CONNECTOR_LOGIN));
}

#[tokio::test]
async fn a_host_without_the_59_advertisement_is_not_sent_the_asks() {
    // No ask is expected: the fake host would panic on one it was not told of.
    let sent = run(MOBILE_READINESS, Vec::new(), start()).await;
    assert_eq!(sent, Err(login::TOO_OLD.to_owned()));
}

#[tokio::test]
async fn a_host_that_advertises_version_59_answers_the_login_asks() {
    let answer = Answer::BotConnectorLogin {
        authorize_url: "https://auth.example/a?state=s1".into(),
        redirect_uri: "http://localhost:47293/callback".into(),
    };
    let sent = run(
        BOT_CONNECTOR_LOGIN,
        vec![(start(), answer.clone())],
        start(),
    )
    .await;
    assert_eq!(sent, Ok(answer));
}

#[tokio::test]
async fn the_asks_that_carry_the_client_are_plain_asks_with_the_secret_intact() {
    let keep = Ask::SetBotConnectorClient {
        project: "p".into(),
        bot: "b".into(),
        connector: "slack".into(),
        client_id: "id".into(),
        client_secret: Secret::new("hush"),
    };
    assert!(!keep.mutates());
    let sent = run(
        BOT_CONNECTOR_LOGIN,
        vec![(keep.clone(), Answer::Done)],
        keep,
    )
    .await;
    assert_eq!(login::outcome(sent), ConnectorLoginOutcome::Done);
}

#[tokio::test]
async fn a_failed_answer_is_a_failure_with_the_hosts_words() {
    let sent = run(
        BOT_CONNECTOR_LOGIN,
        vec![(
            start(),
            Answer::Failed {
                text: "Keep a client first".into(),
            },
        )],
        start(),
    )
    .await;
    assert_eq!(
        login::outcome(sent),
        ConnectorLoginOutcome::Failed {
            why: "Keep a client first".into()
        }
    );
}

#[tokio::test]
async fn a_connection_that_changed_before_the_ask_sends_nothing() {
    let sent = through_gateway_reads_at(
        BOT_CONNECTOR_LOGIN,
        Vec::new(),
        |remote, identity| async move {
            connector_login::run(&remote, &identity, start(), || false).await
        },
    )
    .await;
    assert!(sent.is_err());
}

#[tokio::test]
async fn the_watch_shows_the_sign_in_only_for_a_host_that_advertises_59() {
    use tokio::sync::{mpsc, watch};

    let cases: &[(&[Version], bool)] = &[
        (&[MOBILE_READINESS], false),
        (&[MOBILE_READINESS, BOT_CONNECTOR_LOGIN], true),
    ];
    for &(speaks, supported) in cases {
        let version = versions(SPOKEN, speaks).unwrap();
        let (app, host) = tokio::io::duplex(16_384);
        let (read, requests) = tokio::io::split(app);
        let mut work = Work {
            events: Frames::new(BufReader::new(read)),
            requests,
            version,
        };
        let (_read, mut events) = tokio::io::split(host);
        let (_selected, selection) = watch::channel(None);
        let (_shown, usage) = watch::channel(false);
        let (_session, session_usage) = watch::channel(false);
        let (tell, mut told) = mpsc::unbounded_channel();
        let app = tokio::spawn(async move {
            watch_patches(
                &mut work,
                speaks,
                Views {
                    selection,
                    usage,
                    session_usage,
                    machine_ports: None,
                    task_usage: None,
                    issue_pulls: None,
                    display: None,
                },
                false,
                |shown, _| {
                    if let Some(shown) = shown {
                        tell.send(shown.connector_login_supported).unwrap();
                    }
                },
            )
            .await
        });
        tokio::time::timeout(STEP, async {
            let initial: Event = snapshot().seq(5).into();
            events.write_all(encode(&initial).as_bytes()).await.unwrap();
            assert_eq!(told.recv().await, Some(supported), "{speaks:?}");
        })
        .await
        .unwrap();
        app.abort();
    }
}

#[tokio::test]
async fn the_watch_offers_efforts_only_for_a_host_that_advertises_68() {
    use tokio::sync::{mpsc, watch};

    let cases: &[(&[Version], bool)] = &[
        (&[REVIEW_RESUME], false),
        (&[REVIEW_RESUME, MOBILE_EFFORT], true),
    ];
    for &(speaks, supported) in cases {
        let version = versions(SPOKEN, speaks).unwrap();
        let (app, host) = tokio::io::duplex(16_384);
        let (read, requests) = tokio::io::split(app);
        let mut work = Work {
            events: Frames::new(BufReader::new(read)),
            requests,
            version,
        };
        let (_read, mut events) = tokio::io::split(host);
        let (_selected, selection) = watch::channel(None);
        let (_shown, usage) = watch::channel(false);
        let (_session, session_usage) = watch::channel(false);
        let (tell, mut told) = mpsc::unbounded_channel();
        let app = tokio::spawn(async move {
            watch_patches(
                &mut work,
                speaks,
                Views {
                    selection,
                    usage,
                    session_usage,
                    machine_ports: None,
                    task_usage: None,
                    issue_pulls: None,
                    display: None,
                },
                false,
                |shown, _| {
                    if let Some(shown) = shown {
                        tell.send(shown.effort_supported).unwrap();
                    }
                },
            )
            .await
        });
        tokio::time::timeout(STEP, async {
            let initial: Event = snapshot().seq(5).into();
            events.write_all(encode(&initial).as_bytes()).await.unwrap();
            assert_eq!(told.recv().await, Some(supported), "{speaks:?}");
        })
        .await
        .unwrap();
        app.abort();
    }
}
