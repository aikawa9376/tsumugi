use super::images::through_gateway_reads_at;
use super::*;
use crate::link::manage::Sent;
use tsumugi_protocol::{EVENT_TRIGGERS, VOICE_INPUT};

fn ask() -> Ask {
    Ask::RefineVoiceInput {
        session: "a".into(),
        raw_text: "ワークツリーを\n作って".into(),
        existing_text: String::new(),
    }
}

async fn send_at(version: Version, answers: Vec<(Ask, Answer)>, still: bool) -> Sent {
    through_gateway_reads_at(version, answers, move |remote, identity| async move {
        voice_input::refine(&remote, &identity, ask(), || still).await
    })
    .await
}

#[tokio::test]
async fn a_host_without_version_79_is_not_asked_to_correct_dictation() {
    assert!(matches!(
        send_at(EVENT_TRIGGERS, Vec::new(), true).await,
        Sent::Unsupported
    ));
}

#[tokio::test]
async fn a_host_at_79_answers_with_the_corrected_words_unstamped() {
    let answer = Answer::Told {
        text: "worktree を作って".into(),
    };
    let Sent::Answer(got) = send_at(VOICE_INPUT, vec![(ask(), answer.clone())], true).await else {
        panic!("not answered")
    };
    assert_eq!(got, answer);
}

#[tokio::test]
async fn dictation_is_not_sent_over_a_connection_that_changed() {
    assert!(matches!(
        send_at(VOICE_INPUT, Vec::new(), false).await,
        Sent::Unsent(_)
    ));
}
