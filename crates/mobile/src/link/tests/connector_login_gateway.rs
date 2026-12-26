use super::images::{through_gateway_mutations_at, through_gateway_reads_at};
use super::*;
use crate::connector_login::{self as login, ConnectorLoginOutcome};
use tokio::io::{AsyncWriteExt, BufReader};
use tsumugi_protocol::{
    BOT_CONNECTOR_LOGIN, BOT_CROSS_PROJECT_READ, BOT_MCP_SERVERS, CATCH_UP, CI_FAILURES,
    EVENT_TRIGGERS, MOBILE_EFFORT, MOBILE_READINESS, REVIEW_RESUME, Secret, TASK_OVERLAPS,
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

/// What a watch of a host that advertises `speaks` shows, as `read` reads it.
async fn watched(speaks: &'static [Version], read_shown: fn(&Shown) -> bool) -> bool {
    use tokio::sync::{mpsc, watch};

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
                earlier: None,
                issue_pulls: None,
                display: None,
            },
            false,
            |shown, _| {
                if let Some(shown) = shown {
                    tell.send(read_shown(shown)).unwrap();
                }
            },
        )
        .await
    });
    let shown = tokio::time::timeout(STEP, async {
        let initial: Event = snapshot().seq(5).into();
        events.write_all(encode(&initial).as_bytes()).await.unwrap();
        told.recv().await.unwrap()
    })
    .await
    .unwrap();
    app.abort();
    shown
}

#[tokio::test]
async fn the_watch_shows_the_sign_in_only_for_a_host_that_advertises_59() {
    let read = |shown: &Shown| shown.connector_login_supported;
    assert!(!watched(&[MOBILE_READINESS], read).await);
    assert!(watched(&[MOBILE_READINESS, BOT_CONNECTOR_LOGIN], read).await);
}

#[tokio::test]
async fn the_watch_offers_efforts_only_for_a_host_that_advertises_68() {
    let read = |shown: &Shown| shown.effort_supported;
    assert!(!watched(&[REVIEW_RESUME], read).await);
    assert!(watched(&[REVIEW_RESUME, MOBILE_EFFORT], read).await);
}

#[tokio::test]
async fn letting_a_bot_read_every_project_is_offered_and_sent_only_to_a_host_that_advertises_76() {
    let read = |shown: &Shown| shown.cross_project_read_supported;
    assert!(!watched(&[CI_FAILURES], read).await);
    assert!(watched(&[CI_FAILURES, BOT_CROSS_PROJECT_READ], read).await);

    let ask = || Ask::SetBotCrossProjectRead {
        id: "b".into(),
        on: true,
    };
    // The fake host would panic on an ask it was not told of.
    let refused =
        through_gateway_mutations_at(CI_FAILURES, Vec::new(), |remote, identity| async move {
            change_bot(&remote, &identity, ask(), || true).await
        })
        .await;
    assert_eq!(
        refused,
        crate::BotEditOutcome::Failed {
            why: "Update Tsumugi on the work machine to let a bot read all projects".into()
        }
    );
    let done = through_gateway_mutations_at(
        BOT_CROSS_PROJECT_READ,
        vec![(ask(), Answer::Done)],
        |remote, identity| async move { change_bot(&remote, &identity, ask(), || true).await },
    )
    .await;
    assert_eq!(done, crate::BotEditOutcome::Done);
}

#[tokio::test]
async fn a_bots_mcp_servers_are_offered_and_sent_only_to_a_host_that_advertises_91() {
    let read = |shown: &Shown| shown.bot_mcp_supported;
    assert!(!watched(&[EVENT_TRIGGERS], read).await);
    assert!(watched(&[EVENT_TRIGGERS, BOT_MCP_SERVERS], read).await);

    let ask = || Ask::SetBotMcpServer {
        id: "b".into(),
        server: "s".into(),
        on: true,
    };
    let refused =
        through_gateway_mutations_at(EVENT_TRIGGERS, Vec::new(), |remote, identity| async move {
            change_bot(&remote, &identity, ask(), || true).await
        })
        .await;
    assert_eq!(
        refused,
        crate::BotEditOutcome::Failed {
            why: "Update Tsumugi on the work machine to choose a bot's MCP servers".into()
        }
    );
    let done = through_gateway_mutations_at(
        BOT_MCP_SERVERS,
        vec![(ask(), Answer::Done)],
        |remote, identity| async move { change_bot(&remote, &identity, ask(), || true).await },
    )
    .await;
    assert_eq!(done, crate::BotEditOutcome::Done);
}

#[tokio::test]
async fn starting_a_bot_on_an_event_is_offered_and_sent_only_to_a_host_that_advertises_78() {
    let read = |shown: &Shown| shown.event_triggers_supported;
    assert!(!watched(&[BOT_CROSS_PROJECT_READ], read).await);
    assert!(watched(&[BOT_CROSS_PROJECT_READ, EVENT_TRIGGERS], read).await);

    let ask = || Ask::SetTrigger {
        trigger: tsumugi_model::Trigger::new(
            "p",
            tsumugi_model::TriggerSource::GithubCheckFailed,
            "b",
        ),
    };
    let refused = through_gateway_mutations_at(
        BOT_CROSS_PROJECT_READ,
        Vec::new(),
        |remote, identity| async move { change_bot(&remote, &identity, ask(), || true).await },
    )
    .await;
    assert_eq!(
        refused,
        crate::BotEditOutcome::Failed {
            why: "Update Tsumugi on the work machine to start a bot on an event".into()
        }
    );
    let done = through_gateway_mutations_at(
        EVENT_TRIGGERS,
        vec![(ask(), Answer::Done)],
        |remote, identity| async move { change_bot(&remote, &identity, ask(), || true).await },
    )
    .await;
    assert_eq!(done, crate::BotEditOutcome::Done);
}

#[tokio::test]
async fn tidy_and_end_never_falls_back_to_an_ordinary_tidy() {
    let ask = || Ask::TidyBot {
        id: "b".into(),
        end_chat: true,
    };
    let refused = through_gateway_mutations_at(
        tsumugi_protocol::LESSONS,
        Vec::new(),
        |remote, identity| async move { change_bot(&remote, &identity, ask(), || true).await },
    )
    .await;
    assert_eq!(
        refused,
        crate::BotEditOutcome::Failed {
            why: "Update Tsumugi on the work machine to use Tidy & end".into()
        }
    );
    let done = through_gateway_mutations_at(
        tsumugi_protocol::TIDY_AND_END,
        vec![(ask(), Answer::Done)],
        |remote, identity| async move { change_bot(&remote, &identity, ask(), || true).await },
    )
    .await;
    assert_eq!(done, crate::BotEditOutcome::Done);
}

#[tokio::test]
async fn slack_uses_direct_asks_only_from_version_88() {
    use tsumugi_protocol::{BOT_SLACK, ORDERED_FALLBACKS, SlackChange};
    let read = |shown: &Shown| shown.slack_supported;
    assert!(!watched(&[ORDERED_FALLBACKS], read).await);
    assert!(watched(&[BOT_SLACK], read).await);
    for ask in [
        Ask::ReadBotSlack {
            project: "p".into(),
            bot: "b".into(),
        },
        Ask::ChangeBotSlack {
            project: "p".into(),
            bot: "b".into(),
            change: SlackChange::Connect {
                app_token: Secret::new("app"),
                bot_token: Secret::new("bot"),
            },
        },
    ] {
        assert!(!ask.mutates());
        let old = ask.clone();
        assert!(
            through_gateway_reads_at(ORDERED_FALLBACKS, vec![], |remote, identity| async move {
                direct_ask(&remote, &identity, old, || true).await
            })
            .await
            .is_err()
        );
        let answer = Answer::BotSlack {
            state: Default::default(),
        };
        assert_eq!(
            through_gateway_reads_at(
                BOT_SLACK,
                vec![(ask.clone(), answer.clone())],
                |remote, identity| async move { direct_ask(&remote, &identity, ask, || true).await }
            )
            .await,
            Ok(answer)
        );
    }
}
