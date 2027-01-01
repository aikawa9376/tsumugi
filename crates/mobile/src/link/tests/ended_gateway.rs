use super::images::{through_gateway_mutations_at, through_gateway_reads_at};
use super::*;
use crate::ended::{AiSummaryOutcome, EndedOutcome, ResumeOutcome};
use tsumugi_model::Past;
use tsumugi_model::ended::{EndedSession, Resumable};
use tsumugi_protocol::{ENDED_SESSIONS, ENDED_SUMMARIES, HostPath, SessionStart, VOICE_INPUT};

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
async fn a_summary_read_of_a_host_that_can_write_one_offers_it() {
    let gone = Resumable::Refused { why: "Gone".into() };
    let read = through_gateway_reads_at(
        ENDED_SUMMARIES,
        vec![answers(gone.clone())],
        |remote, identity| async move { ended::read(&remote, &identity, "f9vu").await },
    )
    .await;
    let EndedOutcome::Read { summary } = read else {
        panic!("{read:?}");
    };
    assert!(summary.summarizes);
    let older = crate::ended::EndedSummary::from(ended(gone));
    assert!(!older.summarizes);
}

fn summarizes() -> Ask {
    Ask::SummarizeEndedSession {
        code: "f9vu".parse().unwrap(),
    }
}

async fn summarized(version: Version, asked: Vec<(Ask, Answer)>) -> AiSummaryOutcome {
    through_gateway_reads_at(version, asked, |remote, identity| async move {
        ended::summarize(&remote, &identity, "f9vu").await
    })
    .await
}

#[tokio::test]
async fn a_summary_is_written_on_request_and_a_failure_says_why() {
    let told = Answer::Told {
        text: "要約".into(),
    };
    assert_eq!(
        summarized(ENDED_SUMMARIES, vec![(summarizes(), told)]).await,
        AiSummaryOutcome::Written {
            text: "要約".into()
        }
    );
    let failed = Answer::Failed {
        text: "slow".into(),
    };
    assert_eq!(
        summarized(ENDED_SUMMARIES, vec![(summarizes(), failed)]).await,
        AiSummaryOutcome::Failed { why: "slow".into() }
    );
}

#[tokio::test]
async fn a_host_without_the_81_advertisement_is_not_asked_for_a_summary() {
    // The fake host panics on an ask it was not told of.
    assert_eq!(
        summarized(ENDED_SESSIONS, Vec::new()).await,
        AiSummaryOutcome::Unsupported
    );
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

#[tokio::test(start_paused = true)]
async fn a_summary_allows_the_full_model_run_but_stops_after_65_seconds() {
    for delay in [60, 66] {
        let (read, mut host) = tokio::io::duplex(1024);
        let mut work = Work {
            events: Frames::new(BufReader::new(read)),
            requests: tokio::io::sink(),
            version: ENDED_SUMMARIES,
        };
        let reply = async {
            tokio::time::sleep(Duration::from_secs(delay)).await;
            let event = Event::Answer {
                asked: 1,
                answer: Answer::Told {
                    text: "done".into(),
                },
            };
            host.write_all(encode(&event).as_bytes()).await.unwrap();
        };
        let start = tokio::time::Instant::now();
        let ask = async {
            let outcome = ended::write_summary(&mut work, "f9vu".parse().unwrap()).await;
            (outcome, start.elapsed())
        };
        let ((outcome, elapsed), ()) = tokio::join!(ask, reply);
        if delay == 60 {
            assert_eq!(
                outcome,
                AiSummaryOutcome::Written {
                    text: "done".into()
                }
            );
        } else {
            assert_eq!(elapsed, Duration::from_secs(65));
            assert_eq!(
                outcome,
                AiSummaryOutcome::Failed {
                    why: "the work host did not answer".into()
                }
            );
        }
    }
}

#[tokio::test]
async fn resume_requires_80_even_when_the_host_speaks_81() {
    let hello = Hello {
        speaks: vec![ENDED_SUMMARIES],
        build: "test".into(),
        endpoint: None,
        terminal: None,
        mutation_epoch: None,
    };
    let mut work = Work {
        events: Frames::new(BufReader::new(tokio::io::empty())),
        requests: Vec::new(),
        version: ENDED_SUMMARIES,
    };
    let result = ended::resume_start(&mut work, &hello, "f9vu".parse().unwrap()).await;
    assert_eq!(
        result.unwrap_err(),
        not_sent("The work machine does not tell of ended sessions")
    );
    assert!(work.requests.is_empty());
}

#[tokio::test]
async fn new_sessions_carry_the_preset_to_the_host() {
    let start = Box::new(SessionStart {
        preset: Some("review".into()),
        prompt: "Review".into(),
        cwd: HostPath::local("/r"),
        ..Default::default()
    });
    let answer = through_gateway_mutations_at(
        tsumugi_protocol::PRESETS,
        vec![(
            Ask::StartSession(start.clone()),
            Answer::Failed {
                text: "missing preset".into(),
            },
        )],
        |remote, identity| async move {
            ended::launch(&remote, &identity, ended::Launch::New(start), || true).await
        },
    )
    .await;
    assert_eq!(
        answer,
        ResumeOutcome::Failed {
            why: "missing preset".into()
        }
    );
}
