use super::images::through_gateway_reads_at;
use super::*;
use crate::link::manage::Sent;
use tsumugi_protocol::{MOBILE_EFFORT, SESSION_CONSOLE, SessionKey, SessionScreen};

fn hello(speaks: Vec<Version>) -> Hello {
    Hello {
        speaks,
        build: "test".into(),
        endpoint: None,
        terminal: None,
        mutation_epoch: None,
    }
}

fn asks() -> Vec<Ask> {
    vec![
        Ask::InterruptSession {
            session: "a".into(),
        },
        Ask::ReadSessionScreen {
            session: "a".into(),
        },
        Ask::SendSessionKeys {
            session: "a".into(),
            keys: vec![SessionKey::Esc],
        },
    ]
}

async fn send_at(version: Version, ask: Ask, answers: Vec<(Ask, Answer)>, still: bool) -> Sent {
    through_gateway_reads_at(version, answers, move |remote, identity| async move {
        console::send(&remote, &identity, ask, || still).await
    })
    .await
}

#[test]
fn the_console_asks_need_version_69_advertised_and_not_only_negotiated() {
    let mut host = hello(vec![MOBILE_EFFORT]);
    assert!(!console::supported(&host, SESSION_CONSOLE));
    host.speaks.push(SESSION_CONSOLE);
    assert!(console::supported(&host, SESSION_CONSOLE));
    assert!(!console::supported(&host, MOBILE_EFFORT));
}

#[tokio::test]
async fn a_host_at_68_is_sent_no_console_ask_of_any_kind() {
    for ask in asks() {
        assert!(matches!(
            send_at(MOBILE_EFFORT, ask, Vec::new(), true).await,
            Sent::Unsupported
        ));
    }
}

#[tokio::test]
async fn a_host_at_69_answers_each_ask_unstamped() {
    let screen = Answer::SessionScreen {
        screen: SessionScreen {
            rows: vec!["$ ".into()],
            captured_at_ms: 9,
        },
    };
    for (ask, answer) in asks().into_iter().zip([Answer::Done, screen, Answer::Done]) {
        let Sent::Answer(got) = send_at(
            SESSION_CONSOLE,
            ask.clone(),
            vec![(ask, answer.clone())],
            true,
        )
        .await
        else {
            panic!("not answered")
        };
        assert_eq!(got, answer);
    }
}

#[tokio::test]
async fn a_connection_that_changed_before_the_ask_sends_nothing() {
    for ask in asks() {
        assert!(matches!(
            send_at(SESSION_CONSOLE, ask, Vec::new(), false).await,
            Sent::Unsent(_)
        ));
    }
}

#[tokio::test]
async fn console_text_is_stamped_and_extended_input_never_reaches_old_hosts() {
    let version = tsumugi_protocol::SESSION_CONSOLE_INPUT;
    let keys = Ask::SendSessionKeys {
        session: "a".into(),
        keys: vec![SessionKey::Left, SessionKey::BackTab, SessionKey::CtrlD],
    };
    let text = Ask::SendSessionText {
        session: "a".into(),
        text: tsumugi_protocol::Secret::new("日本語"),
        submit: false,
    };
    for ask in [keys.clone(), text.clone()] {
        assert!(matches!(
            send_at(SESSION_CONSOLE, ask, vec![], true).await,
            Sent::Unsupported
        ));
    }
    assert!(matches!(
        send_at(version, keys.clone(), vec![(keys, Answer::Done)], true).await,
        Sent::Answer(Answer::Done)
    ));
    let sent =
        super::images::through_gateway_mutations_at(
            version,
            vec![(text.clone(), Answer::Done)],
            move |remote, identity| async move {
                console::send(&remote, &identity, text, || true).await
            },
        )
        .await;
    assert!(matches!(sent, Sent::Answer(Answer::Done)));
}

#[tokio::test]
async fn terminal_console_requires_110_and_stamps_only_text() {
    use tsumugi_protocol::{Secret, TERMINAL_CONSOLE, TerminalScreen, WINDOW_COMMANDS};
    let id = u128::MAX;
    let read = Ask::ReadTerminalScreen { id };
    let keys = Ask::SendTerminalKeys {
        id,
        keys: vec![SessionKey::CtrlD],
    };
    let text = Ask::SendTerminalText {
        id,
        text: Secret::new("hidden-input"),
        submit: true,
    };
    for ask in [read.clone(), keys.clone(), text.clone()] {
        assert!(matches!(
            send_at(WINDOW_COMMANDS, ask, vec![], true).await,
            Sent::Unsupported
        ));
    }
    let screen = Answer::TerminalScreen {
        screen: TerminalScreen {
            rows: vec!["done".into()],
            captured_at_ms: 15,
            exit: Some(0),
            title: Some("build".into()),
        },
    };
    for (ask, answer) in [(read, screen), (keys, Answer::Done)] {
        let got = send_at(
            TERMINAL_CONSOLE,
            ask.clone(),
            vec![(ask, answer.clone())],
            true,
        )
        .await;
        assert!(matches!(got, Sent::Answer(actual) if actual == answer));
    }
    let sent =
        super::images::through_gateway_mutations_at(
            TERMINAL_CONSOLE,
            vec![(text.clone(), Answer::Done)],
            move |remote, identity| async move {
                console::send(&remote, &identity, text, || true).await
            },
        )
        .await;
    assert!(matches!(sent, Sent::Answer(Answer::Done)));
}

#[tokio::test]
async fn a_lost_terminal_text_answer_is_unconfirmed_without_exposing_the_input() {
    let text = Ask::SendTerminalText {
        id: 42,
        text: tsumugi_protocol::Secret::new("hidden-input"),
        submit: true,
    };
    let sent =
        super::images::through_gateway_hanging_up_at(
            tsumugi_protocol::TERMINAL_CONSOLE,
            vec![(text.clone(), Answer::Done)],
            move |remote, identity| async move {
                console::send(&remote, &identity, text, || true).await
            },
        )
        .await;
    let outcome = crate::console::finish_send(crate::manage::reached_change(sent));
    assert!(
        matches!(outcome, crate::ConsoleSendOutcome::Unconfirmed { why } if !why.contains("hidden-input"))
    );
}
