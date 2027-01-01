//! Reading and resuming an ended session over the paired route, asked only of
//! a host that itself advertised protocol version 80 (`ENDED_SESSIONS`), and
//! having a summary of it written, asked only of one that advertised 81
//! (`ENDED_SUMMARIES`).

use super::*;
use crate::ended::{AiSummaryOutcome, EndedOutcome, EndedSummary, ResumeOutcome};
use tsumugi_model::SessionCode;
use tsumugi_model::ended::Resumable;
use tsumugi_protocol::{Hello, HostPath, SessionStart};

// The host gives the model 60 seconds before returning its answer.
const SUMMARY_WAIT: Duration = Duration::from_secs(65);

pub(super) fn supported(hello: &Hello, version: Version) -> bool {
    hello.supports_ended_sessions(version)
}

pub(crate) async fn read(remote: &Remote, identity: &RemoteInfo, code: &str) -> EndedOutcome {
    let failed = |why: String| EndedOutcome::Failed { why };
    let Ok(code) = code.parse() else {
        return failed(format!("{code} is not the code of a session"));
    };
    let (mut work, hello) = match Work::open_ask(remote).await {
        Ok(opened) => opened,
        Err(error) => return failed(error.to_string()),
    };
    if !same_hosts(&hello, identity) {
        return failed("The work or terminal host changed".into());
    }
    if !supported(&hello, work.version) {
        return EndedOutcome::Unsupported;
    }
    match work.ask(Ask::ReadEndedSession { code }).await {
        Ok(Answer::EndedSession(session)) => EndedOutcome::Read {
            summary: EndedSummary {
                summarizes: hello.supports_ended_summaries(work.version),
                ..(*session).into()
            },
        },
        Ok(Answer::Failed { text }) => failed(text),
        Ok(_) => failed("The work machine did not return the session".into()),
        Err(error) => failed(error.to_string()),
    }
}

/// A few lines a model on the work machine writes of the ended session
/// `code`, in the language set there.
pub(crate) async fn summarize(
    remote: &Remote,
    identity: &RemoteInfo,
    code: &str,
) -> AiSummaryOutcome {
    let failed = |why: String| AiSummaryOutcome::Failed { why };
    let Ok(code) = code.parse() else {
        return failed(format!("{code} is not the code of a session"));
    };
    let (mut work, hello) = match Work::open_ask(remote).await {
        Ok(opened) => opened,
        Err(error) => return failed(error.to_string()),
    };
    if !same_hosts(&hello, identity) {
        return failed("The work or terminal host changed".into());
    }
    if !hello.supports_ended_summaries(work.version) {
        return AiSummaryOutcome::Unsupported;
    }
    write_summary(&mut work, code).await
}

pub(super) async fn write_summary<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    work: &mut Work<R, W>,
    code: SessionCode,
) -> AiSummaryOutcome {
    let failed = |why: String| AiSummaryOutcome::Failed { why };
    match work
        .ask_with_timeout(Ask::SummarizeEndedSession { code }, SUMMARY_WAIT)
        .await
    {
        Ok(Answer::Told { text }) => AiSummaryOutcome::Written { text },
        Ok(Answer::Failed { text }) => failed(text),
        Ok(_) => failed("The work machine did not return a summary".into()),
        Err(error) => failed(error.to_string()),
    }
}

/// Go on with the conversation of the ended session `code` in a new session.
/// What it is resumed from is read again first, so a session resumed or a
/// directory deleted since the summary was read is not started over.
pub(crate) async fn resume(
    remote: &Remote,
    identity: &RemoteInfo,
    code: &str,
    still_current: impl FnOnce() -> bool,
) -> ResumeOutcome {
    let Ok(code) = code.parse() else {
        return ResumeOutcome::Failed {
            why: "This is not the code of a session".into(),
        };
    };
    launch(remote, identity, Launch::Resume(code), still_current).await
}

pub(crate) enum Launch {
    Resume(SessionCode),
    New(Box<SessionStart>),
}
pub(crate) async fn launch(
    remote: &Remote,
    identity: &RemoteInfo,
    requested: Launch,
    still_current: impl FnOnce() -> bool,
) -> ResumeOutcome {
    let started = async {
        let (mut work, epoch, hello) = open_mutation_hello(remote, identity).await?;
        let start = match requested {
            Launch::Resume(code) => resume_start(&mut work, &hello, code).await?,
            Launch::New(start) if work.version >= tsumugi_protocol::PRESETS => *start,
            Launch::New(_) => return Err(not_sent("Update the work host to start a new session")),
        };
        check_current(still_current)?;
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::StartSession(Box::new(start))),
        };
        let status = apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)?;
        let session = match status {
            MutationState::Result { answer } => match *answer {
                Answer::Session { id } => id,
                Answer::Failed { text } => return Err(Outcome::Refused { why: text }),
                Answer::Unconfirmed { text } => return Err(Outcome::Unknown { why: text }),
                _ => {
                    return Err(Outcome::Unknown {
                        why: "The work machine did not say which session it started".into(),
                    });
                }
            },
            status => return Err(settled(status)),
        };
        // Its program is held for a window to tell it its colours first. A
        // phone has none to tell, and one not let go starts by itself later.
        if let Ok(id) = u128::from_str_radix(&session, 16) {
            let _ = apply(&mut work, stamp(identity, epoch), Request::Release { id }).await;
        }
        Ok(session)
    }
    .await;
    match started {
        Ok(session) => ResumeOutcome::Resumed { session },
        Err(Outcome::NotSent { why } | Outcome::Refused { why }) => ResumeOutcome::Failed { why },
        Err(Outcome::Unknown { why }) => ResumeOutcome::Unknown { why },
        Err(Outcome::Sent) => ResumeOutcome::Unknown {
            why: "The work machine did not confirm that the session started".into(),
        },
    }
}

pub(super) async fn resume_start<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    work: &mut Work<R, W>,
    hello: &Hello,
    code: SessionCode,
) -> Result<SessionStart, Outcome> {
    if !supported(hello, work.version) {
        return Err(not_sent("The work machine does not tell of ended sessions"));
    }
    let start = match work.ask(Ask::ReadEndedSession { code }).await {
        Ok(Answer::EndedSession(session)) => match session.resume {
            Resumable::Ready { past } => SessionStart {
                agent: past.agent,
                profile: Some(past.profile),
                name: session.name,
                cwd: HostPath::local(&past.cwd),
                resume: Some(past.id),
                home: past.home,
                ..SessionStart::default()
            },
            Resumable::Refused { why } => return Err(not_sent(why)),
        },
        Ok(Answer::Failed { text }) => return Err(not_sent(text)),
        Ok(_) => return Err(not_sent("The work machine did not return the session")),
        Err(error) => return Err(not_sent(error.to_string())),
    };
    Ok(start)
}
