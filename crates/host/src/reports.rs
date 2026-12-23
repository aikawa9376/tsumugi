//! Keeping what scheduled runs say at their end. Each run whose report is
//! awaited is followed until its session has written it down.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use tsumugi_model::report::{Answer, fullest_answer, turn_answer};
use tsumugi_model::{LocalIssueState, Session, SessionId, State};

use crate::delegation::app::{root, with_store};
use crate::delegation::store::{Awaited, Source};

/// How long after a turn ended words that something of the same turn follows
/// are taken as its last. An agent reports the end of a turn before it writes
/// down the last of it.
const SETTLE: Duration = Duration::from_secs(30);

/// How long a turn that ended without words is waited on. A tick handed over
/// is not a turn yet, so this also covers an agent slow to begin.
const SILENT: Duration = Duration::from_secs(10 * 60);

/// What is to be done about an awaited run now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Its report is not to be read yet.
    Wait,
    /// It will never report.
    Forget,
    /// Read the session of the record; `finished` when no turn is to follow.
    Read { writer: SessionId, finished: bool },
}

/// Whether nothing of `session`'s turn is to come, as it is listed now: one
/// no longer listed, or at rest, runs nothing.
fn at_end(session: Option<&Session>) -> bool {
    session.is_none_or(|s| {
        s.rest.is_some() || matches!(s.state, State::Done | State::Idle | State::Failed)
    })
}

fn step(
    of: &Source,
    listed: impl Fn(SessionId) -> Option<Session>,
    awaits: impl Fn(&str) -> bool,
) -> Step {
    match of {
        Source::Chat {
            session,
            undelivered,
        } => match (listed(*session), undelivered) {
            (None, true) => Step::Forget,
            (_, true) => Step::Wait,
            (session, false) if !at_end(session.as_ref()) => Step::Wait,
            _ => Step::Read {
                writer: *session,
                finished: true,
            },
        },
        Source::Issue(None) => Step::Forget,
        Source::Issue(Some((state, session))) => match (state, session) {
            (LocalIssueState::Cancelled | LocalIssueState::Closed, _)
            | (LocalIssueState::Done, None) => Step::Forget,
            (LocalIssueState::Done, Some(id)) if at_end(listed(*id).as_ref()) => Step::Read {
                writer: *id,
                finished: true,
            },
            (LocalIssueState::Waiting, Some(id))
                if listed(*id).is_some_and(|s| s.state == State::Done && awaits(&s.id)) =>
            {
                Step::Read {
                    writer: *id,
                    finished: false,
                }
            }
            // A failed one may be tried again.
            _ => Step::Wait,
        },
    }
}

/// What reading a run's session came to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Verdict {
    /// More of the turn may still be written down.
    Again,
    Keep(Answer),
    Nothing,
}

/// Judge what was read of a turn that ended `ago`.
fn judge(answer: Option<Answer>, ago: Duration) -> Verdict {
    match answer {
        Some(answer) if answer.last || ago >= SETTLE => Verdict::Keep(answer),
        None if ago >= SILENT => Verdict::Nothing,
        _ => Verdict::Again,
    }
}

/// A run whose turn was seen to have ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ended {
    due_ms: u64,
    finished: bool,
    since: Instant,
    /// Whether nothing more is to be read of it until it goes on.
    read: bool,
}

/// The runs whose turn ended, by schedule.
static ENDED: LazyLock<Mutex<HashMap<String, Ended>>> = LazyLock::new(Default::default);

fn ended() -> std::sync::MutexGuard<'static, HashMap<String, Ended>> {
    ENDED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Look at every awaited run with `sessions` as listed now, and keep the
/// reports written since the last look.
pub(crate) async fn follow(sessions: &[Session]) -> Result<(), String> {
    let awaited = with_store(&root(), |store| store.awaited_reports())
        .await
        .map_err(|e| e.to_string())?;
    ended().retain(|schedule, _| awaited.iter().any(|run| run.schedule == *schedule));
    for run in awaited {
        let listed = |id| sessions.iter().find(|s| s.delegation == Some(id)).cloned();
        match step(&run.of, listed, crate::replies::awaits) {
            Step::Wait => {
                ended().remove(&run.schedule);
            }
            Step::Forget => forget(run).await?,
            Step::Read { writer, finished } => {
                let now = Instant::now();
                let mut turn = ended()
                    .get(&run.schedule)
                    .copied()
                    .filter(|e| e.due_ms == run.due_ms && e.finished == finished)
                    .unwrap_or(Ended {
                        due_ms: run.due_ms,
                        finished,
                        since: now,
                        read: false,
                    });
                if turn.read {
                    continue;
                }
                let verdict = judge(
                    read_answer(&run, listed(writer), writer).await?,
                    now.duration_since(turn.since),
                );
                ended().insert(run.schedule.clone(), turn);
                turn.read = verdict != Verdict::Again;
                let schedule = run.schedule.clone();
                match verdict {
                    Verdict::Again => {}
                    Verdict::Keep(answer) => {
                        with_store(&root(), move |store| {
                            let now = tsumugi_model::time::now_ms();
                            store.save_report(&run, writer, &answer, finished, now)
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                    }
                    Verdict::Nothing if finished => forget(run).await?,
                    Verdict::Nothing => {}
                }
                // Only now, so that a report that could not be kept is tried
                // again.
                ended().insert(schedule, turn);
            }
        }
    }
    Ok(())
}

async fn forget(run: Awaited) -> Result<(), String> {
    with_store(&root(), move |store| store.forget_awaited(&run))
        .await
        .map_err(|e| e.to_string())
}

/// The answer of `run` as its session has it written down now: the one
/// listed, or else as its record tells of it.
async fn read_answer(
    run: &Awaited,
    listed: Option<Session>,
    writer: SessionId,
) -> Result<Option<Answer>, String> {
    let session = match listed {
        Some(session) => Some(session),
        None => with_store(&root(), move |store| store.session(writer))
            .await
            .map_err(|e| e.to_string())?
            .map(|record| crate::watch::task_usage::recorded(&record)),
    };
    let Some(session) = session else {
        return Ok(None);
    };
    let Some(mut reader) = crate::watch::conversation::reader_of(&session).await else {
        return Ok(None);
    };
    let of = run.of.clone();
    let marker = format!("schedule: #{} ", run.number);
    let since_ms = run.since_ms;
    crate::environment::spawn_blocking(move || {
        reader.read();
        let messages = reader.messages();
        match of {
            Source::Chat { .. } => turn_answer(&messages, &marker, since_ms),
            Source::Issue(_) => fullest_answer(&messages),
        }
    })
    .await
    .map_err(|e| e.to_string())
}

pub(crate) async fn read(id: u64) -> Result<tsumugi_protocol::Answer, String> {
    with_store(&root(), move |store| store.report(id))
        .await
        .map(tsumugi_protocol::Answer::Report)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::testing::session;

    fn step_of(of: Source, listed: Option<State>, awaits: bool) -> Step {
        step(
            &of,
            |_| {
                listed
                    .clone()
                    .map(|state| session("one").state(state).build())
            },
            |_| awaits,
        )
    }

    #[test]
    fn a_home_chat_is_read_once_its_tick_arrived_and_its_turn_ended() {
        let writer = SessionId::new();
        let chat = |undelivered| Source::Chat {
            session: writer,
            undelivered,
        };
        let read = Step::Read {
            writer,
            finished: true,
        };
        assert_eq!(step_of(chat(true), Some(State::Idle), false), Step::Wait);
        assert_eq!(step_of(chat(true), None, false), Step::Forget);
        for state in [State::Working, State::Background, State::Awaiting] {
            assert_eq!(step_of(chat(false), Some(state), false), Step::Wait);
        }
        assert_eq!(step_of(chat(false), Some(State::Done), false), read);
        assert_eq!(step_of(chat(false), Some(State::Idle), false), read);
        assert_eq!(step_of(chat(false), None, false), read);
    }

    #[test]
    fn an_issue_is_read_when_done_or_when_its_leader_waits_for_a_reply() {
        let writer = SessionId::new();
        let issue = |state| Source::Issue(Some((state, Some(writer))));
        let read = |finished| Step::Read { writer, finished };
        use LocalIssueState as Is;
        assert_eq!(step_of(issue(Is::Done), None, false), read(true));
        assert_eq!(
            step_of(issue(Is::Done), Some(State::Working), false),
            Step::Wait
        );
        assert_eq!(
            step_of(issue(Is::Waiting), Some(State::Done), true),
            read(false)
        );
        assert_eq!(
            step_of(issue(Is::Waiting), Some(State::Done), false),
            Step::Wait
        );
        for state in [Is::Queued, Is::Running, Is::Failed, Is::Open] {
            assert_eq!(step_of(issue(state), Some(State::Done), true), Step::Wait);
        }
        for state in [Is::Cancelled, Is::Closed] {
            assert_eq!(step_of(issue(state), None, false), Step::Forget);
        }
        assert_eq!(step_of(Source::Issue(None), None, false), Step::Forget);
        assert_eq!(
            step_of(Source::Issue(Some((Is::Done, None))), None, false),
            Step::Forget
        );
    }

    #[test]
    fn a_run_waits_for_its_words_to_be_written_down_but_not_for_ever() {
        let answer = |last| Answer {
            text: "Report".into(),
            at_ms: None,
            last,
        };
        let soon = Duration::from_secs(1);
        assert_eq!(judge(Some(answer(true)), soon), Verdict::Keep(answer(true)));
        assert_eq!(judge(Some(answer(false)), soon), Verdict::Again);
        assert_eq!(
            judge(Some(answer(false)), SETTLE),
            Verdict::Keep(answer(false))
        );
        assert_eq!(judge(None, SETTLE), Verdict::Again);
        assert_eq!(judge(None, SILENT), Verdict::Nothing);
    }
}
