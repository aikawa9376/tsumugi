use super::images::{through_gateway_mutations_at, through_gateway_reads_at};
use super::*;
use crate::link::manage::Sent;
use tsumugi_model::repository::Rev;
use tsumugi_model::review_resume::{ResumeState, ReviewPosition, ReviewResume};
use tsumugi_protocol::{MobileReviewRead, REVIEW_MOBILE, REVIEW_RESUME, ReviewScope, SKILLS};

fn hello(speaks: Vec<Version>) -> Hello {
    Hello {
        speaks,
        build: "test".into(),
        endpoint: None,
        terminal: None,
        mutation_epoch: None,
    }
}

fn read(what: MobileReviewRead) -> Ask {
    Ask::ReadMobileReview {
        session: "one".into(),
        read: what,
        range: Default::default(),
    }
}

fn scope() -> ReviewScope {
    ReviewScope {
        worktree: "/work".into(),
        rev: Rev::WorkingCopy,
    }
}

fn unread() -> Answer {
    Answer::ReviewResume {
        resume: Box::new(ReviewResume {
            revision: 0,
            guide: Some("g1".into()),
            state: ResumeState::Unread,
        }),
    }
}

fn mv() -> Ask {
    Ask::MoveReviewPosition {
        scope: scope(),
        guide: "g1".into(),
        based_on: 0,
        position: ReviewPosition {
            section: 0,
            title: "Core".into(),
            item: None,
            path: None,
        },
    }
}

#[test]
fn the_resume_asks_need_version_66_advertised_and_not_only_negotiated() {
    let mut host = hello(vec![SKILLS]);
    assert!(!review::resume_supported(&host, REVIEW_RESUME));
    host.speaks.push(REVIEW_RESUME);
    assert!(review::resume_supported(&host, REVIEW_RESUME));
    // Advertised, but not what was agreed.
    assert!(!review::resume_supported(
        &host,
        Version(REVIEW_RESUME.0 - 1)
    ));
}

#[tokio::test]
async fn a_host_before_66_is_sent_none_of_the_resume_asks() {
    for version in [Version(REVIEW_RESUME.0 - 1), REVIEW_MOBILE] {
        for ask in [
            read(MobileReviewRead::Resume),
            read(MobileReviewRead::Since),
            read(MobileReviewRead::Comments),
            mv(),
            Ask::ConfirmReviewPoint {
                scope: scope(),
                token: "t".into(),
            },
        ] {
            let sent =
                through_gateway_reads_at(version, Vec::new(), |remote, identity| async move {
                    review::resume(&remote, &identity, ask, || true).await
                })
                .await;
            assert!(matches!(sent, Sent::Unsupported), "{version:?}");
        }
    }
}

#[tokio::test]
async fn reading_the_position_sends_one_read_and_nothing_that_writes() {
    let sent = through_gateway_reads_at(
        REVIEW_RESUME,
        vec![(read(MobileReviewRead::Resume), unread())],
        |remote, identity| async move {
            review::resume(&remote, &identity, read(MobileReviewRead::Resume), || true).await
        },
    )
    .await;
    let Sent::Answer(answer) = sent else {
        panic!("not answered")
    };
    assert_eq!(answer, unread());
}

#[tokio::test]
async fn a_move_and_a_confirmation_go_stamped_so_a_reconnect_cannot_apply_them_twice() {
    let moved = Answer::ReviewPositionMoved {
        accepted: true,
        resume: Box::new(ReviewResume {
            revision: 1,
            guide: Some("g1".into()),
            state: ResumeState::Unread,
        }),
    };
    let sent = through_gateway_mutations_at(
        REVIEW_RESUME,
        vec![(mv(), moved.clone())],
        |remote, identity| async move { review::resume(&remote, &identity, mv(), || true).await },
    )
    .await;
    let Sent::Answer(answer) = sent else {
        panic!("not answered")
    };
    assert_eq!(answer, moved);
}

#[tokio::test]
async fn a_connection_that_changed_before_the_move_sends_nothing() {
    let sent =
        through_gateway_mutations_at(REVIEW_RESUME, Vec::new(), |remote, identity| async move {
            review::resume(&remote, &identity, mv(), || false).await
        })
        .await;
    assert!(matches!(sent, Sent::Unsent(_)));
}
