use super::images::through_gateway_reads_at;
use super::*;
use crate::readiness::{ReadinessOutcome, ReadinessSnapshot, ReadinessTarget};
use tsumugi_protocol::{
    CATCH_UP, MOBILE_READINESS, MobileCounts, MobileReadiness, MobileReadinessTarget, TASK_OVERLAPS,
};

fn sample() -> MobileReadiness {
    MobileReadiness {
        path: "/repo/topic".into(),
        target: MobileReadinessTarget::Worktree,
        head: Some("abc".into()),
        read_at_ms: 42,
        counts: MobileCounts::default(),
        summary: None,
        checks: Vec::new(),
        worktrees: Vec::new(),
        overlaps: Vec::new(),
    }
}

fn ask() -> Ask {
    Ask::ReadMobileReadiness {
        path: "/repo/topic".into(),
    }
}

#[test]
fn mobile_readiness_checks_exact_version_58_advertisement() {
    let mut hello = Hello {
        speaks: vec![CATCH_UP, TASK_OVERLAPS],
        build: "old".into(),
        endpoint: None,
        terminal: None,
        mutation_epoch: None,
    };
    assert!(!readiness::supported(&hello, TASK_OVERLAPS));
    hello.speaks.push(MOBILE_READINESS);
    assert!(!readiness::supported(&hello, TASK_OVERLAPS));
    assert!(readiness::supported(&hello, MOBILE_READINESS));
}

#[test]
fn the_phone_always_offers_version_58() {
    assert!(tsumugi_protocol::SPOKEN.contains(&MOBILE_READINESS));
}

#[tokio::test]
async fn a_host_that_advertises_version_58_answers_readiness_without_loss() {
    let wire = sample();
    let read = through_gateway_reads_at(
        MOBILE_READINESS,
        vec![(ask(), Answer::MobileReadiness(Box::new(wire.clone())))],
        |remote, identity| async move { readiness::read(&remote, &identity, "/repo/topic").await },
    )
    .await;
    let ReadinessOutcome::Read { snapshot } = read else {
        panic!("{read:?}")
    };
    assert_eq!(snapshot, ReadinessSnapshot::from(wire));
    assert_eq!(snapshot.target, ReadinessTarget::Worktree);
}

#[tokio::test]
async fn a_host_without_the_58_advertisement_is_not_sent_the_ask() {
    // No ask is expected: the fake host would panic on one it was not told of.
    let read = through_gateway_reads_at(TASK_OVERLAPS, Vec::new(), |remote, identity| async move {
        readiness::read(&remote, &identity, "/repo/topic").await
    })
    .await;
    assert_eq!(read, ReadinessOutcome::Unsupported);
}

#[tokio::test]
async fn a_failed_answer_is_an_error_with_the_hosts_words() {
    let read = through_gateway_reads_at(
        MOBILE_READINESS,
        vec![(
            ask(),
            Answer::Failed {
                text: "No such worktree".into(),
            },
        )],
        |remote, identity| async move { readiness::read(&remote, &identity, "/repo/topic").await },
    )
    .await;
    assert_eq!(
        read,
        ReadinessOutcome::Failed {
            why: "No such worktree".into()
        }
    );
}

#[tokio::test]
async fn an_answer_of_another_kind_is_an_error_not_a_reading() {
    let read = through_gateway_reads_at(
        MOBILE_READINESS,
        vec![(ask(), Answer::Unconfirmed { text: "x".into() })],
        |remote, identity| async move { readiness::read(&remote, &identity, "/repo/topic").await },
    )
    .await;
    assert!(matches!(read, ReadinessOutcome::Failed { .. }), "{read:?}");
}
