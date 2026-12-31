//! Keeping what scheduled runs say at their end. Each run whose report is
//! awaited is followed until its session has written it down.

use std::collections::HashMap;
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
    finished: bool,
    since: Instant,
    /// Whether nothing more is to be read of it until it goes on.
    read: bool,
}

/// The runs whose turn ended, by schedule and due time.
type RunKey = (String, u64);
#[derive(Default)]
pub(crate) struct Reports(HashMap<RunKey, Ended>);

impl Reports {
    fn turn(&mut self, key: &RunKey, finished: bool, now: Instant) -> &mut Ended {
        let new = Ended {
            finished,
            since: now,
            read: false,
        };
        let turn = self.0.entry(key.clone()).or_insert(new);
        if turn.finished != finished {
            *turn = new;
        }
        turn
    }

    fn retain(&mut self, awaited: &[Awaited]) {
        self.0.retain(|(schedule, due), _| {
            awaited
                .iter()
                .any(|run| run.schedule == *schedule && run.due_ms == *due)
        });
    }

    /// Look at every awaited run with `sessions` as listed now, and keep the
    /// reports written since the last look.
    pub(crate) async fn follow(&mut self, sessions: &[Session]) -> Result<(), String> {
        let awaited = with_store(&root(), |store| store.awaited_reports())
            .await
            .map_err(|e| e.to_string())?;
        self.retain(&awaited);
        for run in awaited {
            let key = (run.schedule.clone(), run.due_ms);
            let listed = |id| sessions.iter().find(|s| s.delegation == Some(id)).cloned();
            match step(&run.of, listed, crate::replies::awaits) {
                Step::Wait => {
                    self.0.remove(&key);
                }
                Step::Forget => forget(run).await?,
                Step::Read { writer, finished } => {
                    let now = Instant::now();
                    let turn = self.turn(&key, finished, now);
                    if turn.read {
                        continue;
                    }
                    let verdict = judge(
                        read_answer(&run, listed(writer), writer).await?,
                        now.duration_since(turn.since),
                    );
                    let read = verdict != Verdict::Again;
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
                    turn.read = read;
                }
            }
        }
        Ok(())
    }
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
    let number = run.number;
    let since_ms = run.since_ms;
    let before_ms = run.before_ms;
    crate::environment::spawn_blocking(move || {
        reader.read();
        let messages = reader.messages();
        match of {
            Source::Chat { .. } => chat_answer(&messages, number, since_ms, before_ms),
            Source::Issue(_) => fullest_answer(&messages),
        }
    })
    .await
    .map_err(|e| e.to_string())
}

fn chat_answer(
    messages: &[tsumugi_model::conversation::Message],
    number: u64,
    since_ms: u64,
    before_ms: Option<u64>,
) -> Option<Answer> {
    // Agents that hide ticks leave only timestamps. Others omit timestamps
    // but keep the tick, including its run marker.
    let marker = format!("schedule_run: #{number} {since_ms}\n");
    let legacy = format!("schedule: #{number} ");
    let mut start = None;
    let mut end = messages.len();
    for (at, message) in messages.iter().enumerate() {
        if before_ms.is_some_and(|limit| message.at_ms.is_some_and(|ms| ms >= limit)) {
            end = at;
            break;
        }
        // A summary quotes earlier prompts: they start nothing again.
        if message.incoming.as_ref().is_some_and(|i| i.compaction) {
            continue;
        }
        let prompt = if message.incoming.is_some() {
            message
                .tool
                .as_ref()
                .and_then(|t| t.output.as_deref())
                .unwrap_or(&message.text)
        } else if message.role == tsumugi_model::conversation::Role::User && message.tool.is_none()
        {
            &message.text
        } else {
            continue;
        };
        if prompt.contains(&marker) {
            start = Some((at, &marker));
        } else if !prompt.contains("\nschedule_run: #")
            && prompt.contains(&legacy)
            && message.at_ms.is_none_or(|ms| ms >= since_ms)
        {
            start = Some((at, &legacy));
        } else if before_ms.is_some()
            && prompt.contains("\nschedule_run: #")
            && message.at_ms.is_none_or(|ms| ms >= since_ms)
            && start.is_some()
        {
            end = at;
            break;
        }
    }
    if let Some((start, found)) = start {
        turn_answer(&messages[start..end], found, 0)
    } else {
        turn_answer(&messages[..end], &marker, since_ms)
    }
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

    #[test]
    fn a_later_tick_cannot_supply_the_previous_report() {
        use tsumugi_model::conversation::{Message, Role};
        let message = |role, text: &str, at_ms| Message {
            role,
            text: text.into(),
            at_ms,
            thinking: false,
            narration: false,
            turn_error: false,
            incoming: None,
            tool: None,
        };
        for timed in [true, false] {
            let messages = [
                message(
                    Role::User,
                    "schedule: #1 Brief\nschedule_run: #1 10\n",
                    timed.then_some(10),
                ),
                message(Role::Assistant, "first", timed.then_some(15)),
                message(
                    Role::User,
                    "schedule: #1 Brief\nschedule_run: #1 20\n",
                    timed.then_some(20),
                ),
                message(Role::Assistant, "second", timed.then_some(25)),
            ];
            assert_eq!(
                chat_answer(&messages, 1, 10, Some(20)).unwrap().text,
                "first"
            );
            assert_eq!(chat_answer(&messages, 1, 20, None).unwrap().text, "second");
        }
    }

    #[test]
    fn a_compaction_that_quotes_a_scheduled_prompt_does_not_start_its_run_again() {
        use tsumugi_model::conversation::{Message, Role, incoming};
        let quoted = incoming::schedule("schedule: #1 Brief\nschedule_run: #1 10\n");
        let run = incoming::parse(&quoted, Some(10)).unwrap();
        let mut summary = incoming::parse(&quoted, Some(20)).unwrap();
        summary.incoming.as_mut().unwrap().compaction = true;
        let said = |text: &str, at| Message {
            role: Role::Assistant,
            text: text.into(),
            at_ms: Some(at),
            thinking: false,
            narration: false,
            turn_error: false,
            incoming: None,
            tool: None,
        };
        let answer = |messages: &[Message]| chat_answer(messages, 1, 10, None).map(|a| a.text);
        let mut messages = vec![run, said("the report", 15)];
        let before = answer(&messages);
        assert_eq!(before.as_deref(), Some("the report"));
        messages.push(summary);
        assert_eq!(answer(&messages), before);
        messages.push(said("the rest of the report", 30));
        assert_eq!(answer(&messages).as_deref(), Some("the rest of the report"));
    }

    #[test]
    fn an_empty_watch_does_not_restart_another_environments_silent_report() {
        let mut a = Reports::default();
        let mut b = Reports::default();
        let key = ("daily".to_string(), 1);
        let now = Instant::now();
        a.turn(&key, true, now);
        b.retain(&[]);
        let turn = a.turn(&key, true, now + SILENT);
        assert_eq!(
            judge(None, (now + SILENT).duration_since(turn.since)),
            Verdict::Nothing
        );
    }
}
