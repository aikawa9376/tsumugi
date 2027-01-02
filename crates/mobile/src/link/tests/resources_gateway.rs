use super::images::through_gateway_reads_at;
use super::*;
use crate::resources::ResourceOutcome;
use base64::Engine;

fn ask(entry: &str, relative: &str) -> Ask {
    Ask::ViewerChunk {
        entry: entry.into(),
        relative: relative.into(),
        offset: 0,
    }
}

#[tokio::test]
async fn a_kept_file_is_read_by_its_name_in_its_folder() {
    let answer = Answer::ViewerChunk {
        total: 6,
        data: base64::engine::general_purpose::STANDARD.encode("# Plan"),
    };
    let read =
        through_gateway_reads_at(
            tsumugi_protocol::REPORTS,
            vec![(ask("/p/docs/plan.md", "plan.md"), answer)],
            |remote, identity| async move {
                resources::read(&remote, &identity, "/p/docs/plan.md").await
            },
        )
        .await;
    assert_eq!(
        read,
        ResourceOutcome::Read {
            text: "# Plan".into(),
            markdown: true,
            language: "md".into(),
            cut: false
        }
    );
}

#[tokio::test]
async fn a_folder_or_a_file_that_is_gone_says_so() {
    let gone = Answer::Failed {
        text: "Viewer file unavailable".into(),
    };
    let read = through_gateway_reads_at(
        tsumugi_protocol::REPORTS,
        vec![(ask("/p/docs", "docs"), gone)],
        |remote, identity| async move { resources::read(&remote, &identity, "/p/docs").await },
    )
    .await;
    assert!(matches!(read, ResourceOutcome::Failed { why } if why.contains("folder")));
}
