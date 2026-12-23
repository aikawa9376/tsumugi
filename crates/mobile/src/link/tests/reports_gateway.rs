use super::images::through_gateway_reads_at;
use super::*;
use crate::reports::ReportOutcome;
use tsumugi_model::{Report, ReportRead};
use tsumugi_protocol::{CI_FAILURES, REPORTS};

fn report() -> Report {
    Report {
        id: 4,
        title: "朝のブリーフィング".into(),
        at_ms: 9,
        project: Some("p".into()),
        bot: Some("Planner".into()),
        issue: None,
        session: Some("abcd".into()),
        sequence: 12,
        unread: true,
    }
}

#[test]
fn reports_check_the_exact_version_77_advertisement() {
    let mut hello = Hello {
        speaks: vec![CI_FAILURES],
        build: "old".into(),
        endpoint: None,
        terminal: None,
        mutation_epoch: None,
    };
    assert!(!reports::supported(&hello, REPORTS));
    hello.speaks.push(REPORTS);
    assert!(!reports::supported(&hello, CI_FAILURES));
    assert!(reports::supported(&hello, REPORTS));
}

#[tokio::test]
async fn a_report_is_read_as_the_markdown_the_host_keeps() {
    let answer = Answer::Report(ReportRead {
        report: report(),
        body: "# 今日\n\n- one".into(),
    });
    let read = through_gateway_reads_at(
        REPORTS,
        vec![(Ask::ReadReport { id: 4 }, answer)],
        |remote, identity| async move { reports::read(&remote, &identity, 4).await },
    )
    .await;
    assert_eq!(
        read,
        ReportOutcome::Read {
            report: report().into(),
            markdown: "# 今日\n\n- one".into(),
        }
    );
}

#[tokio::test]
async fn a_report_that_is_gone_says_why() {
    let gone = Answer::Failed {
        text: "The report is gone".into(),
    };
    let read = through_gateway_reads_at(
        REPORTS,
        vec![(Ask::ReadReport { id: 4 }, gone)],
        |remote, identity| async move { reports::read(&remote, &identity, 4).await },
    )
    .await;
    assert_eq!(
        read,
        ReportOutcome::Failed {
            why: "The report is gone".into()
        }
    );
}

#[tokio::test]
async fn a_host_without_the_77_advertisement_is_not_asked_for_a_report() {
    // The fake host panics on an ask it was not told of.
    let read = through_gateway_reads_at(CI_FAILURES, Vec::new(), |remote, identity| async move {
        reports::read(&remote, &identity, 4).await
    })
    .await;
    assert_eq!(read, ReportOutcome::Unsupported);
}
