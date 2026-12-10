use super::images::through_gateway_reads_at;
use super::*;
use tsumugi_protocol::{MobileReviewRead, QUESTION_DETAILS, REVIEW_GUIDE, REVIEW_MOBILE};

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
            },
            Answer::MobileReviewCount { count: Some(4) },
        )],
        |remote, identity| async move { review::count(&remote, &identity, "one").await },
    )
    .await;
    assert_eq!(result, Ok(Some(4)));
}
