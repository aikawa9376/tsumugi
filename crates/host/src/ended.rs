//! The summary of an ended session, put together when it is asked for from
//! what the store and its agent keep of it, and the few lines a model writes
//! of it when the user asks for them.

use std::path::Path;

use tsumugi_core::settings::Settings;
use tsumugi_model::ended::{End, EndedSession, Resumable};
use tsumugi_model::{Past, SessionCode};
use tsumugi_protocol::Answer;

use crate::delegation::app::{root, with_store};
use crate::delegation::store::Kept;
use crate::watch::PastKept;

mod written;

pub(crate) async fn read(code: SessionCode) -> Result<Answer, String> {
    Ok(Answer::EndedSession(Box::new(ended(code).await?)))
}

/// What is kept of the ended session `code`.
async fn ended(code: SessionCode) -> Result<EndedSession, String> {
    let kept = with_store(&root(), move |store| store.ended_session(&code))
        .await
        .map_err(|e| e.to_string())?;
    let conversation = match asked(&kept) {
        Some(past) => crate::watch::past_kept(past).await,
        None => PastKept::Gone,
    };
    crate::environment::spawn_blocking(move || {
        summary(kept, conversation, &crate::settings::current())
    })
    .await
    .map_err(|e| e.to_string())
}

/// A few lines a model writes of the ended session `code`, in the language
/// set for the user.
pub(crate) async fn summarize(code: SessionCode) -> Result<Answer, String> {
    let settings = crate::settings::current();
    let language = written::language(&settings, |name| std::env::var(name).ok());
    let text = written::within(async {
        let session = ended(code.clone()).await?;
        let prompt = written::request(&session, &language);
        written::SUMMARIES
            .write(&code, &language, prompt, |prompt| async move {
                let _run = written::RUNS.acquire().await;
                crate::generate::lightly(&prompt, written::WITHIN).await
            })
            .await
    })
    .await?;
    Ok(Answer::Told { text })
}

/// The conversation of a session as its record tells of it.
fn asked(kept: &Kept) -> Option<Past> {
    let record = &kept.record;
    Some(Past {
        agent: record.agent,
        home: record.home.clone(),
        profile: record.profile.clone(),
        id: record.conversation.clone().filter(|id| !id.is_empty())?,
        cwd: record.started_dir().to_path_buf(),
        title: record.name.clone(),
        at_ms: record.started_ms,
        ..Past::default()
    })
}

fn summary(kept: Kept, conversation: PastKept, settings: &Settings) -> EndedSession {
    let resume = resumable(&kept, &conversation, settings);
    let (written_ms, preview) = match conversation {
        PastKept::Found { past, preview } => (Some(past.at_ms), preview),
        PastKept::Gone | PastKept::Unread => (None, None),
    };
    let Kept {
        record,
        report,
        timeline,
        issue,
    } = kept;
    let seen = |at_ms: &u64| *at_ms >= record.started_ms;
    // Nothing records when a session was ended, so the last thing seen of it
    // stands for it.
    let ended_ms = record.exit.as_ref().map(|exit| exit.at_ms).or_else(|| {
        timeline
            .iter()
            .map(|entry| entry.at_ms)
            .chain(report.as_ref().map(|report| report.at_ms))
            .chain(written_ms)
            .filter(seen)
            .max()
    });
    let end = match &report {
        // One of an earlier run under the code does not tell how this ended.
        Some(report) if seen(&report.at_ms) => match report.succeeded {
            true => End::Completed,
            false => End::Failed,
        },
        _ if record.exit.is_some() => End::Exited,
        _ if record.interrupted => End::Interrupted,
        _ => End::Ended,
    };
    EndedSession {
        profile: settings.started_as(record.agent, &record.profile, record.home.as_deref(), ""),
        code: record.code,
        name: record.name,
        agent: record.agent,
        model: record.model,
        effort: record.effort,
        cwd: record.cwd,
        started_ms: record.started_ms,
        ended_ms,
        end,
        report,
        timeline,
        exit_tail: record
            .exit
            .map(|exit| exit.tail)
            .filter(|tail| !tail.trim().is_empty()),
        preview,
        issue,
        resume,
    }
}

/// Whether the session's conversation can go on in a new one, checked before
/// it is offered: an agent asked to resume what it no longer keeps may start
/// afresh without a word of it.
fn resumable(kept: &Kept, conversation: &PastKept, settings: &Settings) -> Resumable {
    let refused = |why: String| Resumable::Refused { why };
    let record = &kept.record;
    let Some(mut past) = asked(kept) else {
        return refused("Its agent never told its conversation.".into());
    };
    let dir = record.started_dir();
    if !dir.is_dir() {
        return refused(format!("The directory it ran in, {}, is gone.", shown(dir)));
    }
    match conversation {
        PastKept::Found { past: found, .. } => past = (**found).clone(),
        PastKept::Gone => {
            return refused(format!(
                "{} keeps its conversation no more.",
                record.agent.label()
            ));
        }
        PastKept::Unread => {}
    }
    // It is found through its login's default profile, but goes on from its
    // own while that is there.
    if settings
        .find_profile(&record.profile)
        .is_some_and(|p| p.agent() == record.agent && p.home == record.home)
    {
        past.profile = record.profile.clone();
        past.profile_name = settings.profile_label(&record.profile);
    }
    Resumable::Ready {
        past: Box::new(past),
    }
}

fn shown(dir: &Path) -> String {
    tsumugi_model::paths::tilde(dir, &crate::paths::home())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{RecordBuilder, record};
    use tsumugi_model::ended::WorkReport;
    use tsumugi_model::{Exit, Preview};

    fn kept(record: RecordBuilder) -> Kept {
        Kept {
            record: record.started_ms(100).ended().build(),
            report: None,
            timeline: Vec::new(),
            issue: None,
        }
    }

    fn report(succeeded: bool, at_ms: u64) -> Option<WorkReport> {
        Some(WorkReport {
            succeeded,
            summary: "Done".into(),
            files: Vec::new(),
            at_ms,
        })
    }

    fn found(at_ms: u64) -> PastKept {
        PastKept::Found {
            past: Box::new(Past {
                id: "c1".into(),
                at_ms,
                ..Past::default()
            }),
            preview: Some(Preview {
                first: "Hello".into(),
                recent: Vec::new(),
            }),
        }
    }

    fn why(summary: &EndedSession) -> &str {
        match &summary.resume {
            Resumable::Refused { why } => why,
            Resumable::Ready { .. } => panic!("it can be resumed"),
        }
    }

    #[test]
    fn a_session_whose_log_and_worktree_are_gone_is_summarized_from_its_record() {
        let settings = Settings::default();
        let gone = kept(record("Fix").conversation("c1").cwd("/no/such/worktree"));

        let read = summary(gone, PastKept::Gone, &settings);

        assert_eq!((read.name.as_str(), read.end), ("Fix", End::Ended));
        assert_eq!((read.preview.clone(), read.ended_ms), (None, None));
        assert!(why(&read).contains("/no/such/worktree"), "{}", why(&read));
    }

    #[test]
    fn a_conversation_is_resumed_only_where_it_and_its_directory_are_kept() {
        let settings = Settings::default();
        let dir = tempfile::tempdir().unwrap();
        let told = || kept(record("Fix").conversation("c1").cwd(dir.path()));

        let read = summary(told(), found(500), &settings);
        assert!(matches!(&read.resume, Resumable::Ready { past } if past.id == "c1"));
        assert_eq!(read.preview.as_ref().unwrap().first, "Hello");
        assert_eq!(read.took_ms(), Some(400));

        let read = summary(told(), PastKept::Gone, &settings);
        assert!(why(&read).contains("conversation no more"));
        // A log that could not be read in time may be there all the same.
        let read = summary(told(), PastKept::Unread, &settings);
        assert!(matches!(&read.resume, Resumable::Ready { past } if past.id == "c1"));

        let untold = kept(record("Fix").cwd(dir.path()));
        assert!(asked(&untold).is_none());
        let read = summary(untold, PastKept::Gone, &settings);
        assert!(why(&read).contains("never told"));
    }

    #[test]
    fn how_a_session_ended_is_what_it_reported_or_else_how_it_left() {
        let settings = Settings::default();
        let end = |kept: Kept| {
            let read = summary(kept, PastKept::Gone, &settings);
            (read.end, read.ended_ms)
        };
        let exited = |mut kept: Kept| {
            kept.record.exit = Some(Exit {
                at_ms: 900,
                tail: "boom".into(),
            });
            kept
        };
        let reported = |report| Kept {
            report,
            ..kept(record("Fix"))
        };

        assert_eq!(end(kept(record("Fix"))), (End::Ended, None));
        assert_eq!(end(exited(kept(record("Fix")))), (End::Exited, Some(900)));
        assert_eq!(
            end(reported(report(true, 300))),
            (End::Completed, Some(300))
        );
        assert_eq!(
            end(exited(reported(report(false, 300)))),
            (End::Failed, Some(900))
        );
        // It reported, was brought back under its code, and then ended.
        assert_eq!(end(reported(report(true, 50))), (End::Ended, None));
        let mut interrupted = kept(record("Fix"));
        interrupted.record.interrupted = true;
        assert_eq!(end(interrupted), (End::Interrupted, None));
    }
}
