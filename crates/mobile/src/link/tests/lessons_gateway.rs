use super::images::{through_gateway_mutations_at, through_gateway_reads_at};
use super::*;
use crate::lessons::LessonOutcome;
use tsumugi_model::LessonDestination;
use tsumugi_protocol::{ENDED_SESSIONS, LESSONS};

fn apply() -> Ask {
    Ask::ApplyLesson {
        id: 5,
        title: "Run tests through xtask".into(),
        lesson: "Bare cargo test reaches the live socket.".into(),
        destination: LessonDestination::ProjectResource,
    }
}

async fn settle_at(version: Version, answers: Vec<(Ask, Answer)>, ask: Ask) -> LessonOutcome {
    through_gateway_mutations_at(version, answers, move |remote, identity| async move {
        lessons::settle(&remote, &identity, ask, || true).await
    })
    .await
}

#[test]
fn lessons_check_the_exact_version_82_advertisement() {
    let mut hello = Hello {
        speaks: vec![ENDED_SESSIONS],
        build: "old".into(),
        endpoint: None,
        terminal: None,
        mutation_epoch: None,
    };
    assert!(!lessons::supported(&hello, LESSONS));
    hello.speaks.push(LESSONS);
    assert!(!lessons::supported(&hello, ENDED_SESSIONS));
    assert!(lessons::supported(&hello, LESSONS));
}

#[tokio::test]
async fn the_phone_settles_a_lesson_only_on_a_host_that_advertised_version_82() {
    // The fake host would panic on an ask it was not told of, and a host
    // that did not advertise lessons is not even asked for its epoch.
    let unsupported =
        through_gateway_reads_at(ENDED_SESSIONS, Vec::new(), |remote, identity| async move {
            lessons::settle(&remote, &identity, apply(), || true).await
        })
        .await;
    assert_eq!(unsupported, LessonOutcome::Unsupported);
    let kept = Answer::Kept {
        path: "/data/memos/x.memo.md".into(),
    };
    assert_eq!(
        settle_at(LESSONS, vec![(apply(), kept)], apply()).await,
        LessonOutcome::Settled
    );
    let dismiss = Ask::DismissLesson { id: 5 };
    assert_eq!(
        settle_at(LESSONS, vec![(dismiss.clone(), Answer::Done)], dismiss).await,
        LessonOutcome::Settled
    );
    let refused = Answer::Failed {
        text: "No default Obsidian vault is set on this work machine".into(),
    };
    assert_eq!(
        settle_at(LESSONS, vec![(apply(), refused)], apply()).await,
        LessonOutcome::Refused {
            why: "No default Obsidian vault is set on this work machine".into()
        }
    );
}
