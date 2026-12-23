use super::images::{through_gateway_mutations_at, through_gateway_reads_at};
use super::*;
use crate::ended::{EndedOutcome, ResumeOutcome};
use tsumugi_model::Past;
use tsumugi_model::ended::{EndedSession, Resumable};
use tsumugi_protocol::{ENDED_SESSIONS, HostPath, SessionStart, VOICE_INPUT};

fn past() -> Past {
    Past {
        id: "c1".into(),
        cwd: "/r".into(),
        ..Past::default()
    }
}

fn ended(resume: Resumable) -> EndedSession {
    let mut session: EndedSession = serde_json::from_value(serde_json::json!({
        "code": "f9vu", "name": "Fix", "agent": "claude", "profile": "Claude Code",
        "cwd": "/r", "started_ms": 1, "end": "ended",
        "resume": {"state": "refused", "why": "Gone"}}))
    .unwrap();
    session.resume = resume;
    session
}

fn asks() -> Ask {
    Ask::ReadEndedSession {
        code: "f9vu".parse().unwrap(),
    }
}

fn answers(resume: Resumable) -> (Ask, Answer) {
    (asks(), Answer::EndedSession(Box::new(ended(resume))))
}

#[test]
fn ended_sessions_check_the_exact_version_80_advertisement() {
    let mut hello = Hello {
        speaks: vec![VOICE_INPUT],
        build: "old".into(),
        endpoint: None,
        terminal: None,
        mutation_epoch: None,
    };
    assert!(!ended::supported(&hello, ENDED_SESSIONS));
    hello.speaks.push(ENDED_SESSIONS);
    assert!(!ended::supported(&hello, VOICE_INPUT));
    assert!(ended::supported(&hello, ENDED_SESSIONS));
}

#[tokio::test]
async fn an_ended_session_is_read_by_its_code() {
    let gone = Resumable::Refused { why: "Gone".into() };
    let read = through_gateway_reads_at(
        ENDED_SESSIONS,
        vec![answers(gone.clone())],
        |remote, identity| async move { ended::read(&remote, &identity, "f9vu").await },
    )
    .await;
    let summary = ended(gone).into();
    assert_eq!(read, EndedOutcome::Read { summary });
}

#[tokio::test]
async fn a_host_without_the_80_advertisement_is_not_asked_for_an_ended_session() {
    // The fake host panics on an ask it was not told of.
    let read = through_gateway_reads_at(VOICE_INPUT, Vec::new(), |remote, identity| async move {
        ended::read(&remote, &identity, "f9vu").await
    })
    .await;
    assert_eq!(read, EndedOutcome::Unsupported);
}

#[tokio::test]
async fn a_session_that_cannot_be_resumed_is_not_started() {
    let gone = Resumable::Refused { why: "Gone".into() };
    let resumed = through_gateway_reads_at(
        ENDED_SESSIONS,
        vec![
            (Ask::MutationEpoch, Answer::MutationEpoch { epoch: 1 }),
            answers(gone),
        ],
        |remote, identity| async move { ended::resume(&remote, &identity, "f9vu", || true).await },
    )
    .await;
    assert_eq!(resumed, ResumeOutcome::Failed { why: "Gone".into() });
}

fn started() -> Ask {
    Ask::StartSession(Box::new(SessionStart {
        agent: past().agent,
        profile: Some(past().profile),
        name: "Fix".into(),
        cwd: HostPath::local(std::path::Path::new("/r")),
        resume: Some("c1".into()),
        ..SessionStart::default()
    }))
}

async fn resumed(answer: Answer) -> ResumeOutcome {
    let ready = Resumable::Ready {
        past: Box::new(past()),
    };
    through_gateway_mutations_at(
        ENDED_SESSIONS,
        vec![answers(ready), (started(), answer)],
        |remote, identity| async move { ended::resume(&remote, &identity, "f9vu", || true).await },
    )
    .await
}

#[tokio::test]
async fn resuming_starts_a_session_with_the_conversation_and_lets_it_go() {
    let id = "00000000000000000000000000000007";
    let session = resumed(Answer::Session { id: id.into() }).await;
    assert_eq!(session, ResumeOutcome::Resumed { session: id.into() });
}

#[tokio::test]
async fn a_resume_the_host_refuses_or_cannot_confirm_says_so() {
    let text = "no such folder".to_string();
    assert_eq!(
        resumed(Answer::Failed { text: text.clone() }).await,
        ResumeOutcome::Failed { why: text.clone() }
    );
    assert_eq!(
        resumed(Answer::Unconfirmed { text: text.clone() }).await,
        ResumeOutcome::Unknown { why: text }
    );
}
