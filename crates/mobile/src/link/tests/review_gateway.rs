use super::images::through_gateway_reads_at;
use super::*;
use crate::review::ReviewComparison;
use tsumugi_model::repository::Rev;
use tsumugi_protocol::{
    MOBILE_EFFORT, MobileReviewOverview, MobileReviewRead, QUESTION_DETAILS, REVIEW_GUIDE,
    REVIEW_MOBILE, REVIEW_RESUME, REVIEW_SCOPE, ReviewRange, ReviewScope, SESSION_CONSOLE, SKILLS,
};

#[tokio::test]
async fn the_phone_sends_no_review_ask_to_a_host_before_mobile_review() {
    for version in [REVIEW_GUIDE, QUESTION_DETAILS] {
        let result = through_gateway_reads_at(version, Vec::new(), |remote, identity| async move {
            review::count(&remote, &identity, "one").await
        })
        .await;
        assert_eq!(result, Err(LinkError::HostTooOld.to_string()));
    }
}

#[tokio::test]
async fn the_phone_reads_the_selected_sessions_changed_file_count_over_the_paired_gateway() {
    let result = through_gateway_reads_at(
        REVIEW_MOBILE,
        vec![(
            Ask::ReadMobileReview {
                session: "one".into(),
                read: MobileReviewRead::Count,
                range: ReviewRange::Worktree,
            },
            Answer::MobileReviewCount { count: Some(4) },
        )],
        |remote, identity| async move { review::count(&remote, &identity, "one").await },
    )
    .await;
    assert_eq!(result, Ok(Some(4)));
}

fn hello(speaks: Vec<Version>) -> Hello {
    Hello {
        speaks,
        build: "test".into(),
        endpoint: None,
        terminal: None,
        mutation_epoch: None,
    }
}

#[test]
fn the_range_asks_need_version_70_advertised_and_not_only_negotiated() {
    let mut host = hello(vec![SKILLS, SESSION_CONSOLE]);
    assert!(!review::scope_supported(&host, REVIEW_SCOPE));
    host.speaks.push(REVIEW_SCOPE);
    assert!(review::scope_supported(&host, REVIEW_SCOPE));
    // Advertised, but not what was agreed.
    assert!(!review::scope_supported(&host, SESSION_CONSOLE));
}

fn overview_of(range: ReviewRange) -> Answer {
    let (rev, worktree_base) = match range {
        ReviewRange::Worktree => (Rev::Base("abc".into()), Some("main".to_owned())),
        ReviewRange::Uncommitted => (Rev::WorkingCopy, Some("main".to_owned())),
    };
    Answer::MobileReviewOverview {
        overview: Box::new(MobileReviewOverview {
            scope: ReviewScope {
                worktree: "/work".into(),
                rev,
            },
            files: Vec::new(),
            generation: None,
            range,
            worktree_base,
        }),
    }
}

/// The asks an overview is built from after the overview itself.
fn companions(rev: Rev) -> Vec<(Ask, Answer)> {
    vec![
        (
            Ask::ReviewGuide {
                worktree: "/work".into(),
                rev,
            },
            Answer::ReviewGuide { guide: None },
        ),
        (
            Ask::Review {
                worktree: "/work".into(),
            },
            Answer::Review {
                comments: Vec::new(),
            },
        ),
        (
            Ask::Viewed {
                worktree: "/work".into(),
            },
            Answer::Viewed { marks: Vec::new() },
        ),
    ]
}

fn overview_ask(range: ReviewRange) -> Ask {
    Ask::ReadMobileReview {
        session: "one".into(),
        read: MobileReviewRead::Overview,
        range,
    }
}

#[tokio::test]
async fn the_uncommitted_changes_are_asked_for_and_named_by_a_host_that_advertised_70() {
    let mut asks = vec![(
        overview_ask(ReviewRange::Uncommitted),
        overview_of(ReviewRange::Uncommitted),
    )];
    asks.extend(companions(Rev::WorkingCopy));
    let snapshot = through_gateway_reads_at(REVIEW_SCOPE, asks, |remote, identity| async move {
        review::overview(&remote, &identity, "one", ReviewRange::Uncommitted).await
    })
    .await
    .unwrap();
    assert_eq!(snapshot.comparison, ReviewComparison::Uncommitted);
    assert!(snapshot.range_choosable);
    assert!(snapshot.target.uncommitted_only);
    assert_eq!(snapshot.target.base, None);
}

#[tokio::test]
async fn the_default_range_is_asked_for_as_it_always_was_and_named_by_its_base() {
    let mut asks = vec![(
        overview_ask(ReviewRange::Worktree),
        overview_of(ReviewRange::Worktree),
    )];
    asks.extend(companions(Rev::Base("abc".into())));
    let snapshot = through_gateway_reads_at(REVIEW_SCOPE, asks, |remote, identity| async move {
        review::overview(&remote, &identity, "one", ReviewRange::Worktree).await
    })
    .await
    .unwrap();
    assert_eq!(
        snapshot.comparison,
        ReviewComparison::Base {
            name: "main".into()
        }
    );
    assert!(snapshot.range_choosable);
    assert!(!snapshot.target.uncommitted_only);
}

#[tokio::test]
async fn a_host_before_70_still_reads_the_default_review_but_names_nothing_and_offers_no_switch() {
    let mut asks = vec![(
        overview_ask(ReviewRange::Worktree),
        overview_of(ReviewRange::Worktree),
    )];
    asks.extend(companions(Rev::Base("abc".into())));
    let snapshot = through_gateway_reads_at(SESSION_CONSOLE, asks, |remote, identity| async move {
        review::overview(&remote, &identity, "one", ReviewRange::Worktree).await
    })
    .await
    .unwrap();
    assert_eq!(snapshot.comparison, ReviewComparison::Unknown);
    assert!(!snapshot.range_choosable);
}

#[tokio::test]
async fn a_host_before_70_is_sent_no_review_ask_of_the_uncommitted_changes() {
    for version in [REVIEW_RESUME, MOBILE_EFFORT, SESSION_CONSOLE] {
        let overview =
            through_gateway_reads_at(version, Vec::new(), |remote, identity| async move {
                review::overview(&remote, &identity, "one", ReviewRange::Uncommitted).await
            })
            .await;
        assert!(overview.is_err(), "{version:?}");
        let patch = through_gateway_reads_at(version, Vec::new(), |remote, identity| async move {
            let scope = ReviewScope {
                worktree: "/work".into(),
                rev: Rev::WorkingCopy,
            };
            review::patch(
                &remote,
                &identity,
                "one",
                scope,
                ReviewRange::Uncommitted,
                "a.rs".into(),
            )
            .await
        })
        .await;
        assert!(patch.is_err(), "{version:?}");
        for read in [
            MobileReviewRead::Resume,
            MobileReviewRead::Since,
            MobileReviewRead::Comments,
        ] {
            let ask = Ask::ReadMobileReview {
                session: "one".into(),
                read,
                range: ReviewRange::Uncommitted,
            };
            let sent =
                through_gateway_reads_at(version, Vec::new(), |remote, identity| async move {
                    review::resume(&remote, &identity, ask, || true).await
                })
                .await;
            assert!(matches!(sent, crate::link::manage::Sent::Unsupported));
        }
    }
}

#[tokio::test]
async fn the_resume_reads_of_the_uncommitted_changes_go_to_a_host_that_advertised_70() {
    let ask = Ask::ReadMobileReview {
        session: "one".into(),
        read: MobileReviewRead::Since,
        range: ReviewRange::Uncommitted,
    };
    let sent = through_gateway_reads_at(
        REVIEW_SCOPE,
        vec![(ask.clone(), Answer::Done)],
        |remote, identity| async move { review::resume(&remote, &identity, ask, || true).await },
    )
    .await;
    assert!(matches!(
        sent,
        crate::link::manage::Sent::Answer(Answer::Done)
    ));
}

#[tokio::test]
async fn a_review_change_of_the_uncommitted_changes_is_not_sent_to_a_host_before_70() {
    let scope = ReviewScope {
        worktree: "/work".into(),
        rev: Rev::WorkingCopy,
    };
    let outcome =
        through_gateway_reads_at(SESSION_CONSOLE, Vec::new(), |remote, identity| async move {
            review::mutate(
                &remote,
                &identity,
                "one".into(),
                scope,
                ReviewRange::Uncommitted,
                crate::review::ReviewAction::Generate,
                || true,
            )
            .await
        })
        .await;
    assert!(matches!(outcome, Outcome::NotSent { .. }), "{outcome:?}");
}
