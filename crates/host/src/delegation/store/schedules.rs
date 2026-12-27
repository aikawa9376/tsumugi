//! The schedules the work host runs on its own, beside the queue they add to.
//!
//! A time at which a schedule was due is settled once: its row in
//! `schedule_runs` is the record that it was, and it is written in the same
//! transaction that queues the issue it asks for, so a host that restarts, or
//! two that look at once, never queue it twice. A schedule that wakes a
//! session queues nothing: it holds at most one tick for the session, and hands
//! it over once the session waits for input.

use std::collections::BTreeSet;

use rusqlite::{OptionalExtension, Row, TransactionBehavior, params};
use tsumugi_model::{
    BotScheduleMode, Cadence, NewLocalIssue, NewSchedule, Rest, RunOutcome, Schedule, ScheduleEdit,
    ScheduleRun, ScheduleTarget, SessionId, TryAs,
};

use super::reports::await_report;
use super::{Code, Error, MESSAGE_COLUMNS, Message, Result, Store, insert_tick, read_message};

/// How many times a schedule was due that it remembers.
const KEPT_RUNS: i64 = 50;

/// The states of an issue that is still work in the queue: a schedule adds no
/// request while one of its own is in any of them.
const UNFINISHED: &str = "('queued', 'starting', 'running', 'waiting')";

const QUEUES_ISSUE: &str = "(json_extract(s.target,'$.kind') = 'queue' OR
    (json_extract(s.target,'$.kind') = 'bot' AND coalesce(json_extract(s.target,'$.mode'),'chat') = 'task'))";

const COLUMNS: &str = "s.id, s.seq, s.name, s.prompt, s.dir, s.profile, s.timezone, s.cadence,
     s.target, s.enabled, s.grace_minutes, s.cursor_ms,
     (SELECT t.held_ms FROM schedule_ticks t WHERE t.schedule = s.id)";

impl Store {
    /// Keep `new`, disabled. A schedule kept under its id before, with the
    /// same definition, is kept as it is.
    pub fn add_schedule(&mut self, new: NewSchedule) -> Result<()> {
        if new.id.parse::<SessionId>().is_err() {
            return Err(Error::new(Code::Invalid, "A schedule needs an identity"));
        }
        if let Some(refusal) = tsumugi_model::refuse_schedule(&new) {
            return Err(Error::new(Code::Invalid, refusal));
        }
        if let Some((_, kept)) = self
            .numbered_schedules()?
            .into_iter()
            .find(|(_, s)| s.id == new.id)
        {
            let same = kept.name == new.name.trim()
                && kept.prompt == new.prompt
                && kept.dir == new.dir
                && kept.profile == new.profile
                && kept.timezone == new.timezone
                && kept.cadence == new.cadence
                && kept.target == new.target
                && kept.grace_minutes == new.grace_minutes;
            return if same {
                Ok(())
            } else {
                Err(Error::new(
                    Code::Invalid,
                    "This schedule identity already holds a different definition",
                ))
            };
        }
        if let ScheduleTarget::Session { code } = &new.target
            && live_session(&self.connection, code)?.is_none()
        {
            return Err(Error::new(
                Code::Invalid,
                format!("Session {code} is no longer running"),
            ));
        }
        let bot = match &new.target {
            ScheduleTarget::Bot { bot, .. } => Some(bot.as_str()),
            _ => None,
        };
        let inserted = self.connection.execute(
            "INSERT INTO schedules (id, name, prompt, dir, profile, timezone, cadence, target, enabled, grace_minutes)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9
             WHERE ?10 IS NULL OR EXISTS (SELECT 1 FROM bots WHERE id = ?10)",
            params![
                new.id,
                new.name.trim(),
                new.prompt,
                new.dir.to_string_lossy(),
                new.profile,
                new.timezone,
                json(&new.cadence)?,
                json(&new.target)?,
                new.grace_minutes,
                bot,
            ],
        )?;
        if inserted == 0 {
            return Err(Error::new(Code::NotFound, "The bot is gone"));
        }
        Ok(())
    }

    /// Every schedule with its short number, as it was last settled. `next_ms`
    /// is the host's to fill in, since it holds the clock and the zones.
    pub fn numbered_schedules(&self) -> Result<Vec<(u64, Schedule)>> {
        let mut all = self.read_schedules("1")?;
        for (schedule, _) in &mut all {
            schedule.last = self.schedule_runs(&schedule.id, 1)?.into_iter().next();
        }
        Ok(all
            .into_iter()
            .map(|(schedule, _)| (schedule.number, schedule))
            .collect())
    }

    /// Enabled schedules that queue issues, with their last settled time.
    pub fn due_schedules(&self) -> Result<Vec<(Schedule, u64)>> {
        self.read_schedules(&format!("s.enabled=1 AND {QUEUES_ISSUE}"))
    }

    fn read_schedules(&self, filter: &str) -> Result<Vec<(Schedule, u64)>> {
        let mut query = self.connection.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM schedules s WHERE {filter} ORDER BY s.seq"
        ))?;
        Ok(query
            .query_map([], schedule_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// The schedule `selector` names: its number, or the start of its id when
    /// no schedule has that number.
    pub fn schedule_named(&self, selector: &str) -> Result<(u64, Schedule)> {
        let selector = selector.trim().trim_start_matches('#');
        if selector.is_empty() {
            return Err(Error::new(Code::Invalid, "Name a schedule by its number"));
        }
        let all = self.numbered_schedules()?;
        if let Ok(number) = selector.parse::<u64>()
            && let Some(found) = all.iter().find(|(n, _)| *n == number)
        {
            return Ok(found.clone());
        }
        let prefix = selector.to_ascii_lowercase();
        let mut matching: Vec<_> = all
            .into_iter()
            .filter(|(_, schedule)| schedule.id.starts_with(&prefix))
            .collect();
        match matching.len() {
            0 => Err(Error::new(
                Code::NotFound,
                format!("No schedule is named {selector}"),
            )),
            1 => Ok(matching.remove(0)),
            _ => {
                let numbers: Vec<String> = matching.iter().map(|(n, _)| format!("#{n}")).collect();
                Err(Error::new(
                    Code::Invalid,
                    format!(
                        "{selector} names several schedules ({}); use more of the id or a number",
                        numbers.join(", ")
                    ),
                ))
            }
        }
    }

    /// The times a schedule was due that it remembers, the latest first.
    pub fn schedule_runs(&self, id: &str, limit: usize) -> Result<Vec<ScheduleRun>> {
        let mut query = self.connection.prepare(
            "SELECT due_ms, at_ms, outcome, issue, note FROM schedule_runs
             WHERE schedule = ?1 ORDER BY due_ms DESC, seq DESC LIMIT ?2",
        )?;
        let rows = query.query_map(params![id, limit as i64], |row| {
            let outcome: String = row.get(2)?;
            Ok(ScheduleRun {
                due_ms: row.get::<_, i64>(0)?.unsigned_abs(),
                at_ms: row.get::<_, i64>(1)?.unsigned_abs(),
                outcome: RunOutcome::parse(&outcome).ok_or_else(|| {
                    rusqlite::Error::FromSqlConversionFailure(
                        2,
                        rusqlite::types::Type::Text,
                        format!("no outcome is called {outcome}").into(),
                    )
                })?,
                issue: row.get(3)?,
                note: row.get(4)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    /// Enable or pause a schedule. Enabling allows the times from `now_ms` on
    /// and none before it, so a time that passed while it was paused or
    /// before it was kept never runs.
    pub fn set_schedule_enabled(&mut self, id: &str, enabled: bool, now_ms: u64) -> Result<()> {
        // A pause also invalidates a tidy between delivery and starting.
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if enabled {
            // Not the whole row: a paused schedule's prompt can be large.
            let timed: Option<(String, String)> = tx
                .query_row(
                    "SELECT timezone, cadence FROM schedules WHERE id = ?1",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            if let Some((timezone, cadence)) = timed {
                let cadence: Cadence = serde_json::from_str(&cadence).map_err(Error::storage)?;
                crate::schedule_time::refuse_past(&timezone, &cadence, now_ms)
                    .map_err(|past| Error::new(Code::Refused, past))?;
            }
        }
        let changed = tx.execute(
            "UPDATE schedules SET enabled = ?2, cursor_ms = ?3
             WHERE id = ?1 AND enabled != ?2",
            params![id, enabled, now_ms as i64],
        )?;
        if changed != 1 {
            return Err(Error::new(
                Code::Refused,
                if enabled {
                    "The schedule is already enabled"
                } else {
                    "The schedule is already paused"
                },
            ));
        }
        // Enabling or pausing allows the times from now on; a tick held for
        // an earlier time is not one of them.
        tx.execute("DELETE FROM schedule_ticks WHERE schedule = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    /// Change what a schedule says. Work it already queued is not touched. A
    /// new timetable allows the times from `now_ms` on, as enabling does.
    pub fn edit_schedule(&mut self, id: &str, edit: ScheduleEdit, now_ms: u64) -> Result<()> {
        if let Some(refusal) = tsumugi_model::refuse_edit(&edit) {
            return Err(Error::new(Code::Invalid, refusal));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let kept = transaction
            .query_row(
                &format!("SELECT {COLUMNS} FROM schedules s WHERE s.id = ?1"),
                [id],
                schedule_row,
            )
            .optional()?;
        let Some((kept, _)) = kept else {
            return Err(Error::new(Code::NotFound, "The schedule is gone"));
        };
        if let ScheduleTarget::Bot { mode, .. } = kept.target {
            if edit.dir.is_some() {
                return Err(Error::new(
                    Code::Invalid,
                    "A bot schedule uses the bot's location",
                ));
            }
            if mode == BotScheduleMode::Chat && matches!(edit.profile, Some(Some(_))) {
                return Err(Error::new(
                    Code::Invalid,
                    "A bot's Home Chat uses the bot's profile",
                ));
            }
        }
        let new_cadence = edit.cadence.as_ref().map(json).transpose()?;
        let retimed = edit
            .timezone
            .as_ref()
            .is_some_and(|zone| *zone != kept.timezone)
            || edit.cadence.as_ref().is_some_and(|c| *c != kept.cadence);
        let cadence = edit.cadence.as_ref().unwrap_or(&kept.cadence);
        if matches!(kept.target, ScheduleTarget::Tidy { .. })
            && matches!(cadence, Cadence::Once { .. })
        {
            return Err(Error::new(Code::Invalid, tsumugi_model::TIDY_REPEATS));
        }
        if retimed {
            let timezone = edit.timezone.as_ref().unwrap_or(&kept.timezone);
            crate::schedule_time::refuse_past(timezone, cadence, now_ms)
                .map_err(|past| Error::new(Code::Invalid, past))?;
        }
        if let Some(name) = &edit.name {
            transaction.execute(
                "UPDATE schedules SET name = ?2 WHERE id = ?1",
                params![id, name.trim()],
            )?;
        }
        if let Some(prompt) = &edit.prompt {
            transaction.execute(
                "UPDATE schedules SET prompt = ?2 WHERE id = ?1",
                params![id, prompt],
            )?;
        }
        if let Some(dir) = &edit.dir {
            transaction.execute(
                "UPDATE schedules SET dir = ?2 WHERE id = ?1",
                params![id, dir.to_string_lossy()],
            )?;
        }
        if let Some(profile) = &edit.profile {
            transaction.execute(
                "UPDATE schedules SET profile = ?2 WHERE id = ?1",
                params![id, profile],
            )?;
        }
        if let Some(grace) = edit.grace_minutes {
            transaction.execute(
                "UPDATE schedules SET grace_minutes = ?2 WHERE id = ?1",
                params![id, grace],
            )?;
        }
        if let Some(zone) = &edit.timezone {
            transaction.execute(
                "UPDATE schedules SET timezone = ?2 WHERE id = ?1",
                params![id, zone],
            )?;
        }
        if let Some(cadence) = &new_cadence {
            transaction.execute(
                "UPDATE schedules SET cadence = ?2 WHERE id = ?1",
                params![id, cadence],
            )?;
        }
        if retimed {
            transaction.execute(
                "UPDATE schedules SET cursor_ms = MAX(cursor_ms, ?2) WHERE id = ?1",
                params![id, now_ms as i64],
            )?;
            transaction.execute("DELETE FROM schedule_ticks WHERE schedule = ?1", [id])?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Remove a schedule and what it remembers of its times. The issues it
    /// queued are ordinary issues, and stay as they are, work in progress
    /// included.
    pub fn delete_schedule(&mut self, id: &str) -> Result<()> {
        let changed = self
            .connection
            .execute("DELETE FROM schedules WHERE id = ?1", [id])?;
        if changed != 1 {
            return Err(Error::new(Code::NotFound, "The schedule is gone"));
        }
        Ok(())
    }

    /// Settle the time `due_ms` at which the enabled schedule `id` was due,
    /// seen at `now_ms`, and say how it ended; none when that time, or a later
    /// one, was settled before or the schedule is not enabled. `ready` says
    /// whether the schedule can run here and now, and what to put right if
    /// not.
    pub fn settle_schedule(
        &mut self,
        id: &str,
        due_ms: u64,
        now_ms: u64,
        ready: std::result::Result<(), String>,
    ) -> Result<Option<ScheduleRun>> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found = transaction
            .query_row(
                &format!("SELECT {COLUMNS} FROM schedules s WHERE s.id = ?1"),
                [id],
                schedule_row,
            )
            .optional()?;
        let Some((schedule, cursor)) = found else {
            return Ok(None);
        };
        if !schedule.enabled || cursor >= due_ms || !schedule.target.queues_issue() {
            return Ok(None);
        }
        let destination = queue_destination(&transaction, &schedule)?;
        if matches!(destination, QueueDestination::Gone) {
            let run = pause_gone(&transaction, id, now_ms, bot_gone(&schedule))?;
            transaction.commit()?;
            return Ok(Some(run));
        }
        let late = now_ms.saturating_sub(due_ms);
        let grace = u64::from(schedule.grace_minutes) * 60_000;
        let (outcome, note) = if late > grace {
            (
                RunOutcome::SkippedMissed,
                Some(format!(
                    "Due {} min before the host saw it; a schedule runs a missed time only within {} min",
                    late / 60_000,
                    schedule.grace_minutes
                )),
            )
        } else {
            decide(&transaction, &schedule, &destination, ready)?
        };
        let issue = (outcome == RunOutcome::Queued)
            .then(|| queue_issue(&transaction, &schedule, destination))
            .transpose()?;
        let run = ScheduleRun {
            due_ms,
            at_ms: now_ms,
            outcome,
            issue,
            note,
        };
        record(&transaction, &schedule.id, &run)?;
        if run.issue.is_some() {
            await_report(&transaction, &schedule, &run, None)?;
        }
        transaction.execute(
            "UPDATE schedules SET cursor_ms = ?2 WHERE id = ?1",
            params![schedule.id, due_ms as i64],
        )?;
        retire_once(&transaction, &schedule, run.outcome, now_ms)?;
        transaction.commit()?;
        Ok(Some(run))
    }

    /// Queue the schedule's request now, enabled or not: the user asked.
    /// Refused, with why, when it cannot be queued; it is the next time the
    /// schedule is due that is left alone.
    pub fn run_schedule_now(
        &mut self,
        id: &str,
        now_ms: u64,
        ready: std::result::Result<(), String>,
    ) -> Result<ScheduleRun> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found = transaction
            .query_row(
                &format!("SELECT {COLUMNS} FROM schedules s WHERE s.id = ?1"),
                [id],
                schedule_row,
            )
            .optional()?;
        let Some((schedule, _)) = found else {
            return Err(Error::new(Code::NotFound, "The schedule is gone"));
        };
        if !schedule.target.queues_issue() {
            return Err(Error::new(Code::Invalid, "This schedule holds ticks"));
        }
        let destination = queue_destination(&transaction, &schedule)?;
        if matches!(destination, QueueDestination::Gone) {
            let note = bot_gone(&schedule);
            pause_gone(&transaction, id, now_ms, note.clone())?;
            transaction.commit()?;
            return Err(Error::new(Code::NotFound, note));
        }
        let (outcome, note) = decide(&transaction, &schedule, &destination, ready)?;
        if outcome != RunOutcome::Queued {
            return Err(Error::new(
                if outcome == RunOutcome::SkippedBusy {
                    Code::Refused
                } else {
                    Code::Invalid
                },
                note.unwrap_or_default(),
            ));
        }
        let issue = queue_issue(&transaction, &schedule, destination)?;
        let run = ScheduleRun {
            due_ms: now_ms,
            at_ms: now_ms,
            outcome,
            issue: Some(issue),
            note: Some("Run by the user".into()),
        };
        record(&transaction, &schedule.id, &run)?;
        await_report(&transaction, &schedule, &run, None)?;
        retire_once(&transaction, &schedule, run.outcome, now_ms)?;
        transaction.commit()?;
        Ok(run)
    }

    /// The schedules that wake a session and have something to look at: the
    /// enabled ones, and a paused one holding a tick the user asked for. Each
    /// comes with the latest time it was settled for.
    pub fn tick_schedules(&self) -> Result<Vec<(Schedule, u64)>> {
        self.read_schedules(&format!(
            "(s.enabled=1 OR s.id IN (SELECT schedule FROM schedule_ticks)) AND NOT {QUEUES_ISSUE}"
        ))
    }

    /// Hold a tick for the session of the schedule `id` now, enabled or not:
    /// the user asked. It is handed over as any held tick is, once the session
    /// waits for input.
    pub fn hold_tick(&mut self, id: &str, now_ms: u64) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (schedule, _) = transaction
            .query_row(
                &format!("SELECT {COLUMNS} FROM schedules s WHERE s.id = ?1"),
                [id],
                schedule_row,
            )
            .optional()?
            .ok_or_else(|| Error::new(Code::NotFound, "The schedule is gone"))?;
        match &schedule.target {
            ScheduleTarget::Session { code } => {
                if live_session(&transaction, code)?.is_none() {
                    return Err(Error::new(Code::Invalid, gone(&schedule, code)));
                }
            }
            ScheduleTarget::Tidy { bot }
            | ScheduleTarget::Bot {
                bot,
                mode: BotScheduleMode::Chat,
            } => {
                let Some((_, archived)) = bot_project(&transaction, bot)? else {
                    let note = bot_gone(&schedule);
                    pause_gone(&transaction, id, now_ms, note.clone())?;
                    transaction.commit()?;
                    return Err(Error::new(Code::NotFound, note));
                };
                if archived {
                    return Err(Error::new(Code::Refused, ARCHIVED));
                }
            }
            _ => {
                return Err(Error::new(
                    Code::Invalid,
                    "This schedule queues requests; it has no session to tick",
                ));
            }
        }
        if schedule.held_ms.is_some() {
            return Err(Error::new(
                Code::Refused,
                "A tick of this schedule already waits for the session to wait for input",
            ));
        }
        transaction.execute(
            "INSERT OR REPLACE INTO schedule_ticks (schedule, held_ms) VALUES (?1, ?2)",
            params![id, now_ms as i64],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Look at the schedule `id` that wakes a session, at `now_ms`, with the
    /// time `due_ms` it newly came due, if it did. A time that comes due is
    /// held as the one tick that waits for the session, in place of any held
    /// before it; the tick is handed to the session once `waits` says that it
    /// waits for input, and no tick is added while the last one has not
    /// reached it. A schedule whose session ended pauses itself. Says how the
    /// time was settled when it was, and none otherwise.
    pub fn settle_tick(
        &mut self,
        id: &str,
        due_ms: Option<u64>,
        now_ms: u64,
        waits: &dyn Fn(SessionId) -> bool,
    ) -> Result<Option<ScheduleRun>> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found = transaction
            .query_row(
                &format!("SELECT {COLUMNS} FROM schedules s WHERE s.id = ?1"),
                [id],
                schedule_row,
            )
            .optional()?;
        let Some((schedule, cursor)) = found else {
            return Ok(None);
        };
        let ScheduleTarget::Session { code } = &schedule.target else {
            return Ok(None);
        };
        if !schedule.enabled && schedule.held_ms.is_none() {
            return Ok(None);
        }
        let Some(recipient) = live_session(&transaction, code)? else {
            // A one-time wake-up holds for a session that sleeps, which the
            // host wakes to take it.
            if matches!(schedule.cadence, Cadence::Once { .. })
                && sleeping_session(&transaction, code)?.is_some()
            {
                let held = (due_ms, now_ms);
                let settled =
                    settle_held(&transaction, &schedule, cursor, held, false, |_| Ok(()))?.0;
                transaction.commit()?;
                return Ok(settled);
            }
            let note = gone(&schedule, code);
            let run = pause_gone(&transaction, id, now_ms, note)?;
            transaction.commit()?;
            return Ok(Some(run));
        };
        let ready = waits(recipient.id) && !tick_waits(&transaction, recipient.id)?;
        let settled = settle_held(
            &transaction,
            &schedule,
            cursor,
            (due_ms, now_ms),
            ready,
            |t| insert_tick(t, recipient.id, &tick_body(&schedule), false).map(|_| ()),
        )?
        .0;
        transaction.commit()?;
        Ok(settled)
    }

    /// Settle a chat tick and return the time still held, if any. The caller
    /// supplies a recipient only when the bot's Home Chat can take a turn.
    pub fn settle_bot_chat(
        &mut self,
        id: &str,
        due_ms: Option<u64>,
        now_ms: u64,
        recipient: Option<SessionId>,
    ) -> Result<(Option<ScheduleRun>, Option<u64>)> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found = transaction
            .query_row(
                &format!("SELECT {COLUMNS} FROM schedules s WHERE s.id = ?1"),
                [id],
                schedule_row,
            )
            .optional()?;
        let Some((schedule, cursor)) = found else {
            return Ok((None, None));
        };
        let ScheduleTarget::Bot {
            bot: _,
            mode: BotScheduleMode::Chat,
        } = &schedule.target
        else {
            return Ok((None, None));
        };
        if !schedule.enabled && schedule.held_ms.is_none() {
            return Ok((None, None));
        }
        let recipient = match recipient {
            Some(id) if !tick_waits(&transaction, id)? => {
                super::session(&transaction, id)?.filter(|record| !record.ended)
            }
            _ => None,
        };
        let mut chat = None;
        let settled = settle_held(
            &transaction,
            &schedule,
            cursor,
            (due_ms, now_ms),
            recipient.is_some(),
            |t| {
                let recipient = recipient
                    .as_ref()
                    .expect("only a ready Home Chat receives a tick");
                let tick = insert_tick(
                    t,
                    recipient.id,
                    &bot_tick_body(&schedule, now_ms),
                    crate::bots::scheduled_prompt_uses_terminal(recipient),
                )?;
                chat = Some((recipient.id, tick.to_string()));
                Ok(())
            },
        )?;
        if let Some(run) = &settled.0
            && run.outcome == RunOutcome::Delivered
        {
            await_report(&transaction, &schedule, run, chat)?;
        }
        transaction.commit()?;
        Ok(settled)
    }

    /// Live recipients of scheduled prompts that need terminal input.
    pub fn pending_bot_prompts(&self) -> Result<BTreeSet<String>> {
        let mut query = self.connection.prepare_cached(
            "SELECT s.id FROM sessions s WHERE s.ended=0 AND EXISTS (
                SELECT 1 FROM messages m WHERE m.recipient=s.id AND m.delivered=0 AND m.kind='bot_prompt'
             )"
        )?;
        Ok(query
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Claim before typing. If the terminal host cannot confirm what it
    /// typed, a repeat might start a second turn.
    pub fn take_bot_prompt(&mut self, id: SessionId) -> Result<Option<Message>> {
        self.connection
            .query_row(
                &format!(
                    "UPDATE messages SET delivered = 1
                 WHERE id = (SELECT id FROM messages
                             WHERE recipient = ?1 AND delivered = 0 AND kind = 'bot_prompt'
                             ORDER BY seq LIMIT 1)
                   AND EXISTS (SELECT 1 FROM sessions WHERE id = ?1 AND ended = 0)
                 RETURNING {MESSAGE_COLUMNS}"
                ),
                [id.to_string()],
                read_message,
            )
            .optional()?
            .transpose()
    }

    /// Record that the Home Chat or the sleeping session a held tick waits for
    /// could not be started, only if that tick is still held.
    pub fn fail_held_tick(
        &mut self,
        id: &str,
        due_ms: u64,
        at_ms: u64,
        note: String,
    ) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if transaction.execute(
            "DELETE FROM schedule_ticks WHERE schedule = ?1 AND held_ms = ?2",
            params![id, due_ms as i64],
        )? == 1
        {
            record(
                &transaction,
                id,
                &ScheduleRun {
                    due_ms,
                    at_ms,
                    outcome: RunOutcome::Failed,
                    issue: None,
                    note: Some(note),
                },
            )?;
            let (schedule, _) = transaction.query_row(
                &format!("SELECT {COLUMNS} FROM schedules s WHERE s.id = ?1"),
                [id],
                schedule_row,
            )?;
            retire_once(&transaction, &schedule, RunOutcome::Failed, at_ms)?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Record that the time the schedule `id` just handed over could not be
    /// carried out, and why.
    pub fn fail_schedule_run(
        &mut self,
        id: &str,
        run: &ScheduleRun,
        now_ms: u64,
        note: String,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE schedule_runs SET outcome=?4, at_ms=?5, note=?6
             WHERE schedule=?1 AND due_ms=?2 AND at_ms=?3 AND outcome='delivered'",
            params![
                id,
                run.due_ms as i64,
                run.at_ms as i64,
                RunOutcome::Failed.word(),
                now_ms as i64,
                note
            ],
        )?;
        Ok(())
    }

    /// Say on the time the schedule `id` just handed over why nothing came of
    /// it, when that is no failure.
    pub fn note_schedule_run(&mut self, id: &str, run: &ScheduleRun, note: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE schedule_runs SET note=?4
             WHERE schedule=?1 AND due_ms=?2 AND at_ms=?3 AND outcome='delivered'",
            params![id, run.due_ms as i64, run.at_ms as i64, note],
        )?;
        Ok(())
    }

    pub fn hold_tidy(&mut self, id: &str, run: &ScheduleRun) -> Result<()> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let removed = tx.execute(
            "DELETE FROM schedule_runs WHERE schedule=?1 AND due_ms=?2 AND at_ms=?3 AND outcome='delivered'",
            params![id, run.due_ms as i64, run.at_ms as i64])?;
        if removed != 0 {
            tx.execute(
                "INSERT OR IGNORE INTO schedule_ticks (schedule, held_ms)
                SELECT id, ?2 FROM schedules WHERE id=?1 AND cursor_ms<=?2
                  AND NOT EXISTS (SELECT 1 FROM schedule_runs WHERE schedule=?1 AND due_ms>?2)",
                params![id, run.due_ms as i64],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The one-time schedules that wake `target`, waiting or kept with why
    /// they could not.
    pub fn wake_ups(&self, target: &ScheduleTarget) -> Result<Vec<Schedule>> {
        let mut all = self.read_schedules("json_extract(s.cadence,'$.kind') = 'once'")?;
        all.retain(|(schedule, _)| schedule.target == *target);
        for (schedule, _) in &mut all {
            schedule.last = self.schedule_runs(&schedule.id, 1)?.into_iter().next();
        }
        Ok(all.into_iter().map(|(schedule, _)| schedule).collect())
    }

    /// The session that sleeps under `code`, for a tick to wake.
    pub fn asleep(&self, code: &str) -> Result<Option<SessionId>> {
        sleeping_session(&self.connection, code)
    }

    /// The schedules that tidy the memory of the bot of `bot`.
    pub fn tidy_schedules(&self, bot: &str) -> Result<Vec<Schedule>> {
        Ok(self
            .numbered_schedules()?
            .into_iter()
            .map(|(_, schedule)| schedule)
            .filter(|schedule| matches!(&schedule.target, ScheduleTarget::Tidy { bot: of } if of == bot))
            .collect())
    }

    /// Look at the schedule `id` that tidies a bot's memory, at `now_ms`, with
    /// the time `due_ms` it newly came due, if it did. `bot_free` says whether
    /// the bot it names can be tidied now: none when the bot is gone, which
    /// pauses the schedule. A time that comes due is held as one tidy until
    /// the bot is free; says how it was settled when it was, which is when the
    /// caller is to start the tidy for a [`RunOutcome::Delivered`] one.
    pub fn settle_tidy(
        &mut self,
        id: &str,
        due_ms: Option<u64>,
        now_ms: u64,
        bot_free: &dyn Fn(&str) -> Option<bool>,
    ) -> Result<Option<ScheduleRun>> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found = transaction
            .query_row(
                &format!("SELECT {COLUMNS} FROM schedules s WHERE s.id = ?1"),
                [id],
                schedule_row,
            )
            .optional()?;
        let Some((schedule, cursor)) = found else {
            return Ok(None);
        };
        let ScheduleTarget::Tidy { bot } = &schedule.target else {
            return Ok(None);
        };
        if !schedule.enabled && schedule.held_ms.is_none() {
            return Ok(None);
        }
        let Some(free) = bot_free(bot) else {
            let run = pause_gone(&transaction, id, now_ms, bot_gone(&schedule))?;
            transaction.commit()?;
            return Ok(Some(run));
        };
        let settled = settle_held(
            &transaction,
            &schedule,
            cursor,
            (due_ms, now_ms),
            free,
            |_| Ok(()),
        )?
        .0;
        transaction.commit()?;
        Ok(settled)
    }
}

/// Pause the schedule `id` whose target is gone, and record why.
fn pause_gone(
    transaction: &rusqlite::Transaction<'_>,
    id: &str,
    now_ms: u64,
    note: String,
) -> Result<ScheduleRun> {
    transaction.execute("UPDATE schedules SET enabled = 0 WHERE id = ?1", [id])?;
    transaction.execute("DELETE FROM schedule_ticks WHERE schedule = ?1", [id])?;
    let run = ScheduleRun {
        due_ms: now_ms,
        at_ms: now_ms,
        outcome: RunOutcome::Failed,
        issue: None,
        note: Some(note),
    };
    record(transaction, id, &run)?;
    Ok(run)
}

const ARCHIVED: &str = "This project is archived and takes no scheduled bot work";

/// Retire a one-time schedule as its time is settled, in the same transaction,
/// so a host that stops can neither run it again nor lose it undelivered.
/// Handed over or queued, it goes; otherwise, once no time is left to it, it is
/// kept paused to show what became of it.
fn retire_once(
    transaction: &rusqlite::Transaction<'_>,
    schedule: &Schedule,
    outcome: RunOutcome,
    now_ms: u64,
) -> Result<()> {
    if !matches!(schedule.cadence, Cadence::Once { .. }) {
        return Ok(());
    }
    if matches!(outcome, RunOutcome::Delivered | RunOutcome::Queued) {
        transaction.execute("DELETE FROM schedules WHERE id = ?1", [&schedule.id])?;
    } else if crate::schedule_time::next_after(&schedule.timezone, &schedule.cadence, now_ms)
        .is_none()
    {
        transaction.execute(
            "UPDATE schedules SET enabled = 0 WHERE id = ?1",
            [&schedule.id],
        )?;
        transaction.execute(
            "DELETE FROM schedule_ticks WHERE schedule = ?1",
            [&schedule.id],
        )?;
    }
    Ok(())
}

/// The held-tick rule schedules that wait for their target
/// follow: a time that comes due is held as the one tick in place of any
/// held before it, handed over by `deliver` once `ready`, and a time missed
/// past the grace is skipped. Says how a time was settled when one was.
fn settle_held(
    transaction: &rusqlite::Transaction<'_>,
    schedule: &Schedule,
    cursor: u64,
    (due_ms, now_ms): (Option<u64>, u64),
    ready: bool,
    deliver: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<()>,
) -> Result<(Option<ScheduleRun>, Option<u64>)> {
    let id = schedule.id.as_str();
    let archived = match &schedule.target {
        ScheduleTarget::Bot { bot, .. } | ScheduleTarget::Tidy { bot } => {
            let Some((_, archived)) = bot_project(transaction, bot)? else {
                let run = pause_gone(transaction, id, now_ms, bot_gone(schedule))?;
                return Ok((Some(run), None));
            };
            archived
        }
        _ => false,
    };
    let mut held = schedule.held_ms;
    let mut settled = None;
    if let Some(due) = due_ms.filter(|due| schedule.enabled && cursor < *due) {
        transaction.execute(
            "UPDATE schedules SET cursor_ms = ?2 WHERE id = ?1",
            params![id, due as i64],
        )?;
        held = Some(due);
    }
    if let Some(due) = held {
        let late = now_ms.saturating_sub(due);
        let minutes = late / 60_000;
        let expired = late > u64::from(schedule.grace_minutes) * 60_000;
        if archived || expired || ready {
            let (outcome, note) = if archived {
                (RunOutcome::Failed, Some(ARCHIVED.into()))
            } else if expired {
                (
                    RunOutcome::SkippedMissed,
                    Some(format!(
                        "Due {minutes} min ago, past the grace of {} min",
                        schedule.grace_minutes
                    )),
                )
            } else {
                deliver(transaction)?;
                (
                    RunOutcome::Delivered,
                    (minutes > 0).then(|| format!("Held {minutes} min until its target was free")),
                )
            };
            let run = ScheduleRun {
                due_ms: due,
                at_ms: now_ms,
                outcome,
                issue: None,
                note,
            };
            record(transaction, id, &run)?;
            retire_once(transaction, schedule, run.outcome, now_ms)?;
            settled = Some(run);
            held = None;
        }
    }
    if held != schedule.held_ms {
        match held {
            Some(ms) => transaction.execute(
                "INSERT OR REPLACE INTO schedule_ticks (schedule, held_ms) VALUES (?1, ?2)",
                params![id, ms as i64],
            )?,
            None => transaction.execute("DELETE FROM schedule_ticks WHERE schedule = ?1", [id])?,
        };
    }
    Ok((settled, held))
}

fn schedule_row(row: &Row<'_>) -> rusqlite::Result<(Schedule, u64)> {
    let bad = |at: usize, error: serde_json::Error| {
        rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, Box::new(error))
    };
    let cadence: String = row.get(7)?;
    let target: String = row.get(8)?;
    let schedule = Schedule {
        id: row.get(0)?,
        number: row.get::<_, i64>(1)?.unsigned_abs(),
        name: row.get(2)?,
        prompt: row.get(3)?,
        dir: std::path::PathBuf::from(row.get::<_, String>(4)?),
        profile: row.get(5)?,
        timezone: row.get(6)?,
        cadence: serde_json::from_str(&cadence).map_err(|e| bad(7, e))?,
        target: serde_json::from_str(&target).map_err(|e| bad(8, e))?,
        enabled: row.get(9)?,
        grace_minutes: row.get(10)?,
        next_ms: None,
        last: None,
        held_ms: row.get::<_, Option<i64>>(12)?.map(i64::unsigned_abs),
    };
    Ok((schedule, row.get::<_, i64>(11)?.unsigned_abs()))
}

fn json<T: serde::Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|e| Error::new(Code::Invalid, e.to_string()))
}

/// The session a schedule wakes, if it has not ended.
fn live_session(connection: &rusqlite::Connection, code: &str) -> Result<Option<super::Session>> {
    Ok(connection
        .query_row(
            &format!(
                "SELECT {} FROM sessions WHERE code = ?1 ORDER BY rowid DESC LIMIT 1",
                super::SESSION_COLUMNS
            ),
            [code],
            super::read_session,
        )
        .optional()?
        .transpose()?
        .filter(|session| !session.ended))
}

/// The session of `code`, if it was stopped to sleep.
fn sleeping_session(connection: &rusqlite::Connection, code: &str) -> Result<Option<SessionId>> {
    Ok(connection
        .query_row(
            &format!(
                "SELECT {} FROM sessions WHERE code = ?1 ORDER BY rowid DESC LIMIT 1",
                super::SESSION_COLUMNS
            ),
            [code],
            super::read_session,
        )
        .optional()?
        .transpose()?
        .filter(|session| session.rest == Some(Rest::Hibernated))
        .map(|session| session.id))
}

/// What to put right when the session a schedule wakes is gone.
fn gone(schedule: &Schedule, code: &str) -> String {
    format!(
        "The session {code} has ended, so the schedule is paused; once it runs again, enable the schedule with `tsumugi schedule edit {} --enabled`",
        schedule.number
    )
}

/// Whether a tick has not yet reached `recipient`.
fn tick_waits(connection: &rusqlite::Connection, recipient: SessionId) -> Result<bool> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM messages WHERE recipient = ?1 AND kind IN ('tick', 'bot_prompt') AND delivered = 0)",
        [recipient.to_string()],
        |row| row.get(0),
    )?)
}

/// What the session is handed when the schedule ticks it.
fn tick_body(schedule: &Schedule) -> String {
    format!(
        "schedule_tick\nschedule: #{} {}\n\n{}",
        schedule.number, schedule.name, schedule.prompt
    )
}

fn bot_gone(schedule: &Schedule) -> String {
    format!(
        "The bot is gone, so the schedule is paused; delete it with `tsumugi schedule remove {}`",
        schedule.number
    )
}

fn bot_tick_body(schedule: &Schedule, now_ms: u64) -> String {
    format!(
        "schedule_tick\nschedule: #{} {}\nschedule_run: #{} {now_ms}\n\nThis is a scheduled run. Keep only durable lessons under your normal memory rules. If the run finds something worth keeping, put a note in memory/journal/schedule-{}.md in your bot home. Then end your turn with the report itself, whole and in Markdown: the user reads those last words on their own, apart from this conversation.\n\n{}",
        schedule.number, schedule.name, schedule.number, schedule.number, schedule.prompt
    )
}

fn bot_project(connection: &rusqlite::Connection, bot: &str) -> Result<Option<(String, bool)>> {
    Ok(connection.query_row(
        "SELECT p.id, p.archived FROM bots b JOIN projects p ON p.id = b.project WHERE b.id = ?1",
        [bot],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional()?)
}

enum QueueDestination<'a> {
    Directory,
    Project {
        project: String,
        bot: &'a str,
        archived: bool,
    },
    Gone,
}

fn queue_destination<'a>(
    transaction: &rusqlite::Transaction<'_>,
    schedule: &'a Schedule,
) -> Result<QueueDestination<'a>> {
    let ScheduleTarget::Bot { bot, .. } = &schedule.target else {
        return Ok(QueueDestination::Directory);
    };
    Ok(match bot_project(transaction, bot)? {
        Some((project, archived)) => QueueDestination::Project {
            project,
            bot,
            archived,
        },
        None => QueueDestination::Gone,
    })
}

/// Whether the request can be queued now, and if not, why.
fn decide(
    transaction: &rusqlite::Transaction<'_>,
    schedule: &Schedule,
    destination: &QueueDestination<'_>,
    ready: std::result::Result<(), String>,
) -> Result<(RunOutcome, Option<String>)> {
    if let Err(problem) = ready {
        return Ok((RunOutcome::Failed, Some(problem)));
    }
    let unfinished: bool = transaction.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM schedule_issues o JOIN local_issues i ON i.id = o.issue
                 WHERE o.schedule = ?1 AND i.state IN {UNFINISHED})"
        ),
        [&schedule.id],
        |row| row.get(0),
    )?;
    if unfinished {
        return Ok((
            RunOutcome::SkippedBusy,
            Some("The previous request of this schedule has not ended".into()),
        ));
    }
    if matches!(
        destination,
        QueueDestination::Project { archived: true, .. }
    ) {
        return Ok((
            RunOutcome::Failed,
            Some("This project is archived and takes no new task".into()),
        ));
    }
    Ok((RunOutcome::Queued, None))
}

/// Queue the issue and record its origin in the same transaction as the run.
fn queue_issue(
    transaction: &rusqlite::Transaction<'_>,
    schedule: &Schedule,
    destination: QueueDestination<'_>,
) -> Result<String> {
    let id = SessionId::new().to_string();
    let directory_profile = match destination {
        QueueDestination::Directory => {
            transaction.execute(
                "INSERT INTO local_issues (id, dir, title, body, state) VALUES (?1, ?2, ?3, ?4, 'queued')",
                params![id, schedule.dir.to_string_lossy(), schedule.name, schedule.prompt],
            )?;
            schedule.profile.as_deref()
        }
        QueueDestination::Project { project, bot, .. } => {
            let task = NewLocalIssue {
                dir: crate::projects::task_folder(&project, &id),
                id: id.clone(),
                title: schedule
                    .name
                    .chars()
                    .take(tsumugi_model::project::TASK_TITLE_CHARS)
                    .collect(),
                body: schedule.prompt.clone(),
                project: Some(project),
                priority: Default::default(),
                after: Vec::new(),
                bot: Some(bot.to_owned()),
            };
            let worker = TryAs {
                profile: schedule.profile.clone(),
                model: None,
                effort: None,
            };
            super::issues::insert_issue(
                transaction,
                &task,
                &[],
                Some((TryAs::default(), worker)),
                None,
            )?;
            None
        }
        QueueDestination::Gone => return Err(Error::new(Code::NotFound, bot_gone(schedule))),
    };
    transaction.execute(
        "INSERT INTO schedule_issues (issue, schedule, profile) VALUES (?1, ?2, ?3)",
        params![id, schedule.id, directory_profile],
    )?;
    Ok(id)
}

fn record(
    transaction: &rusqlite::Transaction<'_>,
    schedule: &str,
    run: &ScheduleRun,
) -> Result<()> {
    transaction.execute(
        "INSERT INTO schedule_runs (schedule, due_ms, at_ms, outcome, issue, note)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            schedule,
            run.due_ms as i64,
            run.at_ms as i64,
            run.outcome.word(),
            run.issue,
            run.note
        ],
    )?;
    transaction.execute(
        "DELETE FROM schedule_runs WHERE schedule = ?1 AND seq NOT IN
         (SELECT seq FROM schedule_runs WHERE schedule = ?1 ORDER BY due_ms DESC, seq DESC LIMIT ?2)",
        params![schedule, KEPT_RUNS],
    )?;
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::*;
    use tsumugi_model::{
        Cadence, DEFAULT_GRACE_MINUTES, LocalIssueState as State, NewSchedule, RunOutcome,
        ScheduleEdit, ScheduleTarget,
    };

    pub(in super::super) fn store() -> (tempfile::TempDir, Store) {
        crate::delegation::store::tests::prepared("delegation/state.sqlite3")
    }

    const MINUTE: u64 = 60_000;
    const HOUR: u64 = 60 * MINUTE;

    fn new(name: &str) -> NewSchedule {
        NewSchedule {
            id: SessionId::new().to_string(),
            name: name.into(),
            prompt: "Triage new issues".into(),
            dir: std::env::temp_dir().join("scheduled"),
            profile: Some("work".into()),
            timezone: "UTC".into(),
            cadence: Cadence::Daily { hour: 9, minute: 0 },
            target: ScheduleTarget::Queue,
            grace_minutes: DEFAULT_GRACE_MINUTES,
        }
    }

    pub(in super::super) fn enabled(store: &mut Store, name: &str, now: u64) -> String {
        let schedule = new(name);
        let id = schedule.id.clone();
        store.add_schedule(schedule).unwrap();
        store.set_schedule_enabled(&id, true, now).unwrap();
        id
    }

    pub(in super::super) fn ready() -> std::result::Result<(), String> {
        Ok(())
    }

    #[test]
    fn polling_does_not_read_the_body_of_a_paused_schedule() {
        let (_directory, mut store) = store();
        store.add_schedule(new("Paused")).unwrap();
        let (id, _) = ticking(&mut store, 0);
        store.set_schedule_enabled(&id, false, 1).unwrap();
        // A blob cannot be read as a prompt.
        store
            .connection
            .execute("UPDATE schedules SET prompt=x'ff'", [])
            .unwrap();
        assert!(store.numbered_schedules().is_err());
        assert!(store.due_schedules().unwrap().is_empty());
        assert!(store.tick_schedules().unwrap().is_empty());
    }

    #[test]
    fn polling_reads_only_its_targets_without_their_last_run() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let task = bot_schedule(&mut store, tsumugi_model::BotScheduleMode::Task);
        let chat = bot_schedule(&mut store, tsumugi_model::BotScheduleMode::Chat);
        store.settle_schedule(&task, 1, 1, ready()).unwrap();
        let due = store.due_schedules().unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].0.id, task);
        assert!(due[0].0.last.is_none());
        assert!(store.schedule_named(&task).unwrap().1.last.is_some());
        let ticks = store.tick_schedules().unwrap();
        assert_eq!(ticks.len(), 1);
        assert_eq!(ticks[0].0.id, chat);
    }

    #[test]
    fn a_schedule_is_kept_disabled_and_never_queues_anything_by_itself() {
        let (_directory, mut store) = store();
        let schedule = new("Triage");
        let id = schedule.id.clone();
        store.add_schedule(schedule.clone()).unwrap();
        store.add_schedule(schedule).unwrap();
        let (number, kept) = store.schedule_named(&id).unwrap();
        assert!(!kept.enabled && kept.next_ms.is_none() && kept.last.is_none());
        assert_eq!(number, 1);
        assert_eq!(store.numbered_schedules().unwrap().len(), 1);
        // Nothing is due while it is disabled, whatever its times.
        assert!(store.due_schedules().unwrap().is_empty());
        assert_eq!(
            store
                .settle_schedule(&id, 5 * HOUR, 5 * HOUR, ready())
                .unwrap(),
            None
        );
        assert!(store.local_issues().unwrap().is_empty());
    }

    #[test]
    fn an_identity_cannot_hold_two_definitions() {
        let (_directory, mut store) = store();
        let schedule = new("Triage");
        store.add_schedule(schedule.clone()).unwrap();
        let mut other = schedule;
        other.prompt = "Something else".into();
        assert!(store.add_schedule(other).is_err());
    }

    #[test]
    fn a_time_that_comes_due_queues_an_ordinary_issue_that_names_its_schedule() {
        let (_directory, mut store) = store();
        let id = enabled(&mut store, "Triage", 0);
        let run = store
            .settle_schedule(&id, 9 * HOUR, 9 * HOUR + MINUTE, ready())
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Queued);
        let issues = store.local_issues().unwrap();
        assert_eq!(issues.len(), 1);
        let issue = &issues[0];
        assert_eq!(Some(&issue.id), run.issue.as_ref());
        assert_eq!(issue.state, State::Queued);
        assert_eq!(issue.schedule.as_deref(), Some(id.as_str()));
        assert_eq!(
            (issue.title.as_str(), issue.body.as_str()),
            ("Triage", "Triage new issues")
        );
        assert_eq!(
            store
                .local_issue_launch(&issue.id)
                .unwrap()
                .profile
                .as_deref(),
            Some("work")
        );
        // The directory's queue then takes it as any other issue.
        assert_eq!(store.claim_local_issues().unwrap().len(), 1);
    }

    #[test]
    fn a_time_is_settled_once_however_often_or_by_however_many_hosts_it_is_seen() {
        let (directory, mut one) = store();
        let mut also_one =
            Store::open(&directory.path().join("one.sqlite3")).unwrap_or_else(|_| {
                panic!("the same database opens twice");
            });
        let id = enabled(&mut one, "Triage", 0);
        assert!(
            one.settle_schedule(&id, 9 * HOUR, 9 * HOUR, ready())
                .unwrap()
                .is_some()
        );
        assert_eq!(
            also_one
                .settle_schedule(&id, 9 * HOUR, 9 * HOUR + 1, ready())
                .unwrap(),
            None
        );
        assert_eq!(
            one.settle_schedule(&id, 9 * HOUR, 9 * HOUR + 2, ready())
                .unwrap(),
            None
        );
        // An earlier time that was seen late is not settled behind a later one.
        assert_eq!(
            one.settle_schedule(&id, 8 * HOUR, 9 * HOUR + 3, ready())
                .unwrap(),
            None
        );
        assert_eq!(one.local_issues().unwrap().len(), 1);
    }

    #[test]
    fn enabling_allows_the_times_from_then_on_and_none_before() {
        let (_directory, mut store) = store();
        let id = enabled(&mut store, "Triage", 10 * HOUR);
        assert_eq!(
            store
                .settle_schedule(&id, 9 * HOUR, 10 * HOUR, ready())
                .unwrap(),
            None,
            "a time before it was enabled never runs"
        );
        assert!(
            store
                .settle_schedule(&id, 33 * HOUR, 33 * HOUR, ready())
                .unwrap()
                .is_some()
        );
        // Pausing and enabling again forgets what passed in between.
        store.set_schedule_enabled(&id, false, 34 * HOUR).unwrap();
        store.set_schedule_enabled(&id, true, 60 * HOUR).unwrap();
        assert_eq!(
            store
                .settle_schedule(&id, 57 * HOUR, 60 * HOUR, ready())
                .unwrap(),
            None
        );
    }

    #[test]
    fn a_time_missed_by_more_than_the_grace_is_skipped_and_recorded() {
        let (_directory, mut store) = store();
        let id = enabled(&mut store, "Triage", 0);
        let late = 9 * HOUR + u64::from(DEFAULT_GRACE_MINUTES) * MINUTE + 1;
        let run = store
            .settle_schedule(&id, 9 * HOUR, late, ready())
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::SkippedMissed);
        assert!(run.issue.is_none() && run.note.is_some());
        assert!(store.local_issues().unwrap().is_empty());
        // At the edge of the grace it still runs.
        let run = store
            .settle_schedule(
                &id,
                33 * HOUR,
                33 * HOUR + u64::from(DEFAULT_GRACE_MINUTES) * MINUTE,
                ready(),
            )
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Queued);
    }

    #[test]
    fn a_request_still_unfinished_keeps_the_next_time_from_adding_another() {
        let (_directory, mut store) = store();
        let id = enabled(&mut store, "Triage", 0);
        let first = store
            .settle_schedule(&id, 9 * HOUR, 9 * HOUR, ready())
            .unwrap()
            .unwrap();
        assert_eq!(first.outcome, RunOutcome::Queued);
        // Waiting in the queue, working, or waiting on the user all count.
        for (state, at) in [
            ("queued", 33),
            ("starting", 57),
            ("running", 81),
            ("waiting", 105),
        ] {
            store
                .connection
                .execute("UPDATE local_issues SET state = ?1", [state])
                .unwrap();
            let run = store
                .settle_schedule(&id, at * HOUR, at * HOUR, ready())
                .unwrap()
                .unwrap();
            assert_eq!(run.outcome, RunOutcome::SkippedBusy, "{state}");
        }
        assert_eq!(
            store.local_issues().unwrap().len(),
            1,
            "the queue did not grow"
        );
        // Once it ends, the next time queues again.
        store
            .connection
            .execute("UPDATE local_issues SET state = 'done'", [])
            .unwrap();
        let run = store
            .settle_schedule(&id, 129 * HOUR, 129 * HOUR, ready())
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Queued);
        assert_eq!(store.local_issues().unwrap().len(), 2);
    }

    #[test]
    fn a_schedule_that_cannot_run_here_says_what_to_put_right_and_keeps_its_timetable() {
        let (_directory, mut store) = store();
        let id = enabled(&mut store, "Triage", 0);
        let run = store
            .settle_schedule(
                &id,
                9 * HOUR,
                9 * HOUR,
                Err("Profile `work` is not defined".into()),
            )
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Failed);
        assert_eq!(run.note.as_deref(), Some("Profile `work` is not defined"));
        assert!(store.local_issues().unwrap().is_empty());
        let (_, kept) = store.schedule_named(&id).unwrap();
        assert!(kept.enabled, "the next time is still tried");
        assert_eq!(kept.last.unwrap().outcome, RunOutcome::Failed);
    }

    /// A session, and a schedule enabled at `now` that ticks it every 30 minutes.
    pub(in super::super) fn ticking(store: &mut Store, now: u64) -> (String, SessionId) {
        let session = store
            .register(crate::delegation::store::NewSession {
                parent: None,
                agent: tsumugi_model::Agent::Claude,
                profile: tsumugi_model::profile::ProfileId::builtin(tsumugi_model::Agent::Claude),
                home: None,
                name: "supervisor".into(),
                cwd: "/repo".into(),
                launch: crate::settings::Settings::default(),
                model: None,
                permissions: tsumugi_model::AgentPermissions::Default,
                started_ms: 1,
                name_given: false,
                code: None,
            })
            .unwrap();
        let mut schedule = new("Supervise");
        schedule.cadence = Cadence::Every { minutes: 30 };
        let code = store
            .session(session.0)
            .unwrap()
            .unwrap()
            .code
            .as_str()
            .to_owned();
        schedule.dir.clear();
        schedule.profile = None;
        schedule.target = ScheduleTarget::Session { code };
        let id = schedule.id.clone();
        store.add_schedule(schedule).unwrap();
        store.set_schedule_enabled(&id, true, now).unwrap();
        (id, session.0)
    }

    fn waiting(_: SessionId) -> bool {
        true
    }

    fn working(_: SessionId) -> bool {
        false
    }

    fn pending(store: &mut Store, session: SessionId) -> Vec<String> {
        let mut bodies = Vec::new();
        while let Some(message) = store.next_undelivered(session).unwrap() {
            assert_eq!(message.sender, None, "a tick is from no session");
            store.delivered(message.id).unwrap();
            bodies.push(message.body);
        }
        bodies
    }

    /// A schedule enabled at `now` that tidies the bot `bot` every 30 minutes.
    fn tidying(store: &mut Store, bot: &str, now: u64) -> String {
        let mut schedule = new("Tidy");
        schedule.cadence = Cadence::Every { minutes: 30 };
        schedule.target = ScheduleTarget::Tidy { bot: bot.into() };
        let id = schedule.id.clone();
        store.add_schedule(schedule).unwrap();
        store.set_schedule_enabled(&id, true, now).unwrap();
        id
    }

    fn free(_: &str) -> Option<bool> {
        Some(true)
    }

    fn busy(_: &str) -> Option<bool> {
        Some(false)
    }

    fn gone_bot(_: &str) -> Option<bool> {
        None
    }

    #[test]
    fn archived_projects_refuse_bot_ticks_and_resume_at_the_next_due_time() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let (_, chat) = ticking(&mut store, 0);
        let home = bot_schedule(&mut store, tsumugi_model::BotScheduleMode::Chat);
        let tidy = tidying(&mut store, "b1", 0);
        let due = 30 * MINUTE;
        for id in [&home, &tidy] {
            store.hold_tick(id, MINUTE).unwrap();
        }
        store.archive_project("p1", true).unwrap();
        for now in [due, due + 1] {
            store
                .settle_bot_chat(&home, Some(due), now, Some(chat))
                .unwrap();
            store.settle_tidy(&tidy, Some(due), now, &free).unwrap();
        }
        assert!(pending(&mut store, chat).is_empty());
        for id in [&home, &tidy] {
            let runs = store.schedule_runs(id, 10).unwrap();
            assert_eq!(runs.len(), 1);
            assert_eq!(runs[0].due_ms, due);
            assert_eq!(runs[0].outcome, RunOutcome::Failed);
            assert_eq!(store.schedule_named(id).unwrap().1.held_ms, None);
            assert!(
                store
                    .hold_tick(id, due + 2)
                    .is_err_and(|e| e.code == Code::Refused)
            );
        }
        store.archive_project("p1", false).unwrap();
        assert_eq!(
            store
                .settle_bot_chat(&home, Some(due), due + 3, Some(chat))
                .unwrap(),
            (None, None)
        );
        assert_eq!(
            store.settle_tidy(&tidy, Some(due), due + 3, &free).unwrap(),
            None
        );
        let next = due * 2;
        assert_eq!(
            store
                .settle_bot_chat(&home, Some(next), next, Some(chat))
                .unwrap()
                .0
                .unwrap()
                .outcome,
            RunOutcome::Delivered
        );
        assert_eq!(
            store
                .settle_tidy(&tidy, Some(next), next, &free)
                .unwrap()
                .unwrap()
                .outcome,
            RunOutcome::Delivered
        );
    }

    #[test]
    fn a_held_tick_expires_before_delivery() {
        check_expiry(None);
    }

    #[test]
    fn a_missed_time_replaces_an_older_held_tick() {
        check_expiry(Some(60 * MINUTE));
    }

    fn check_expiry(next: Option<u64>) {
        let (_directory, mut store) = store();
        let (id, session) = ticking(&mut store, 0);
        let first = 30 * MINUTE;
        store
            .settle_tick(&id, Some(first), first, &working)
            .unwrap();
        let due = next.unwrap_or(first);
        let late = due + u64::from(DEFAULT_GRACE_MINUTES) * MINUTE + 1;
        let run = store
            .settle_tick(&id, next, late, &waiting)
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::SkippedMissed);
        assert_eq!(run.due_ms, due);
        assert_eq!(store.schedule_runs(&id, 10).unwrap().len(), 1);
        assert_eq!(store.schedule_named(&id).unwrap().1.held_ms, None);
        assert!(pending(&mut store, session).is_empty());
    }

    #[test]
    fn a_failed_tidy_replaces_its_delivery() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let id = tidying(&mut store, "b1", 0);
        let due = 30 * MINUTE;
        let run = store
            .settle_tidy(&id, Some(due), due + 1, &free)
            .unwrap()
            .unwrap();
        store
            .fail_schedule_run(&id, &run, due + 2, "Cannot start".into())
            .unwrap();
        let runs = store.schedule_runs(&id, 10).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].outcome, RunOutcome::Failed);
        assert_eq!(runs[0].due_ms, due);
    }

    #[test]
    fn a_manual_tidy_returns_to_hold_even_while_paused() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let id = tidying(&mut store, "b1", 0);
        store.set_schedule_enabled(&id, false, 1).unwrap();
        store.hold_tick(&id, 2).unwrap();
        let run = store.settle_tidy(&id, None, 3, &free).unwrap().unwrap();
        store.hold_tidy(&id, &run).unwrap();
        assert_eq!(store.schedule_named(&id).unwrap().1.held_ms, Some(2));
        let retry = store.settle_tidy(&id, None, 4, &free).unwrap().unwrap();
        assert_eq!(retry.due_ms, 2);
        store.set_schedule_enabled(&id, true, 5).unwrap();
        store.hold_tidy(&id, &retry).unwrap();
        assert_eq!(store.schedule_named(&id).unwrap().1.held_ms, None);
    }

    #[test]
    fn a_busy_tidy_cannot_displace_a_newer_run_or_undo_a_pause() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let id = tidying(&mut store, "b1", 0);
        store.hold_tick(&id, 1).unwrap();
        let first = store.settle_tidy(&id, None, 2, &free).unwrap().unwrap();
        store.hold_tick(&id, 3).unwrap();
        let second = store.settle_tidy(&id, None, 4, &free).unwrap().unwrap();
        store.hold_tidy(&id, &first).unwrap();
        assert_eq!(store.schedule_named(&id).unwrap().1.held_ms, None);
        store.set_schedule_enabled(&id, false, 5).unwrap();
        store.hold_tidy(&id, &second).unwrap();
        assert_eq!(store.schedule_named(&id).unwrap().1.held_ms, None);
    }

    #[test]
    fn a_tidy_that_finds_a_busy_chat_at_start_returns_to_hold_until_free() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let id = tidying(&mut store, "b1", 0);
        let due = 30 * MINUTE;
        let run = store
            .settle_tidy(&id, Some(due), due, &free)
            .unwrap()
            .unwrap();
        store.hold_tidy(&id, &run).unwrap();
        assert!(store.schedule_runs(&id, 10).unwrap().is_empty());
        assert_eq!(store.settle_tidy(&id, None, due + 1, &busy).unwrap(), None);
        assert_eq!(
            store
                .settle_tidy(&id, None, due + 2, &free)
                .unwrap()
                .unwrap()
                .due_ms,
            due
        );
        assert_eq!(store.schedule_runs(&id, 10).unwrap().len(), 1);
    }

    #[test]
    fn a_tidy_due_while_its_bot_is_free_is_started_once_and_queues_nothing() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let id = tidying(&mut store, "b1", 0);
        let run = store
            .settle_tidy(&id, Some(30 * MINUTE), 30 * MINUTE, &free)
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Delivered);
        assert!(run.issue.is_none() && store.local_issues().unwrap().is_empty());
        assert_eq!(
            store
                .settle_tidy(&id, Some(30 * MINUTE), 31 * MINUTE, &free)
                .unwrap(),
            None,
            "a time is settled once"
        );
        assert_eq!(
            store.settle_tidy(&id, None, 32 * MINUTE, &free).unwrap(),
            None
        );
    }

    #[test]
    fn a_tidy_due_while_its_bot_is_busy_is_held_as_one_until_the_bot_is_free() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let id = tidying(&mut store, "b1", 0);
        for step in 1..=3 {
            let at = step * 30 * MINUTE;
            assert_eq!(store.settle_tidy(&id, Some(at), at, &busy).unwrap(), None);
        }
        let (_, held) = store.schedule_named(&id).unwrap();
        assert_eq!(held.held_ms, Some(90 * MINUTE));
        let run = store
            .settle_tidy(&id, None, 100 * MINUTE, &free)
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Delivered);
        assert_eq!(run.due_ms, 90 * MINUTE);
        assert_eq!(
            store.settle_tidy(&id, None, 110 * MINUTE, &free).unwrap(),
            None
        );
    }

    #[test]
    fn a_tidy_missed_past_the_grace_is_skipped_and_a_gone_bot_pauses_the_schedule() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let id = tidying(&mut store, "b1", 0);
        let late = 30 * MINUTE + u64::from(DEFAULT_GRACE_MINUTES) * MINUTE + MINUTE;
        let run = store
            .settle_tidy(&id, Some(30 * MINUTE), late, &free)
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::SkippedMissed);
        let run = store
            .settle_tidy(&id, None, late + MINUTE, &gone_bot)
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Failed);
        let (_, kept) = store.schedule_named(&id).unwrap();
        assert!(!kept.enabled, "the schedule is paused");
        assert!(run.note.unwrap().contains("gone"));
    }

    #[test]
    fn a_tidy_schedule_is_never_queued_as_an_issue() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let id = tidying(&mut store, "b1", 0);
        assert!(
            store
                .run_schedule_now(&id, MINUTE, Ok(()))
                .is_err_and(|e| e.code == Code::Invalid)
        );
        assert_eq!(
            store.settle_schedule(&id, MINUTE, MINUTE, Ok(())).unwrap(),
            None
        );
        store.hold_tick(&id, MINUTE).unwrap();
        let (_, held) = store.schedule_named(&id).unwrap();
        assert_eq!(held.held_ms, Some(MINUTE), "run now holds a tidy");
    }

    pub(in super::super) fn bot_schedule(
        store: &mut Store,
        mode: tsumugi_model::BotScheduleMode,
    ) -> String {
        let mut schedule = new("Look around the project's repositories");
        schedule.target = ScheduleTarget::Bot {
            bot: "b1".into(),
            mode,
        };
        schedule.dir = if mode == tsumugi_model::BotScheduleMode::Chat {
            std::path::PathBuf::new()
        } else {
            schedule.dir
        };
        schedule.profile = (mode == tsumugi_model::BotScheduleMode::Task).then(|| "work".into());
        let id = schedule.id.clone();
        store.add_schedule(schedule).unwrap();
        store.set_schedule_enabled(&id, true, 0).unwrap();
        id
    }

    pub(in super::super) fn make_bot(store: &mut Store) {
        store.create_project("p1", "Project", "").unwrap();
        store
            .create_bot("b1", "p1", "Reviewer", "", None, None)
            .unwrap();
    }

    #[test]
    fn a_bot_chat_tick_is_delivered_once_and_names_the_schedule_and_its_journal() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let (_, chat) = ticking(&mut store, 0);
        let id = bot_schedule(&mut store, tsumugi_model::BotScheduleMode::Chat);
        let due = 30 * MINUTE;
        let (run, held) = store
            .settle_bot_chat(&id, Some(due), due, Some(chat))
            .unwrap();
        assert_eq!(run.unwrap().outcome, RunOutcome::Delivered);
        assert_eq!(held, None);
        assert_eq!(
            store
                .settle_bot_chat(&id, Some(due), due, Some(chat))
                .unwrap(),
            (None, None)
        );
        let messages = pending(&mut store, chat);
        let number = store.schedule_named(&id).unwrap().0;
        assert_eq!(messages.len(), 1);
        assert!(messages[0].contains(&format!("#{number} Look around")));
        assert!(messages[0].contains(&format!("memory/journal/schedule-{number}.md")));
        assert!(messages[0].contains("Triage new issues"));
        assert!(messages[0].contains("end your turn with the report itself"));
        assert!(store.local_issues().unwrap().is_empty());
    }

    #[test]
    fn a_bot_chat_that_needs_terminal_input_keeps_the_scheduled_prompt_outside_the_inbox() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let (_, chat) = ticking(&mut store, 0);
        store
            .connection
            .execute(
                "UPDATE sessions SET agent = 'opencode' WHERE id = ?1",
                [chat.to_string()],
            )
            .unwrap();
        let id = bot_schedule(&mut store, tsumugi_model::BotScheduleMode::Chat);
        let due = 30 * MINUTE;
        store
            .settle_bot_chat(&id, Some(due), due, Some(chat))
            .unwrap();
        assert!(store.next_undelivered(chat).unwrap().is_none());
        assert!(store.take_next(chat).unwrap().is_none());
        assert!(
            store
                .pending_bot_prompts()
                .unwrap()
                .contains(&chat.to_string())
        );
        let prompt = store.take_bot_prompt(chat).unwrap().unwrap();
        assert!(prompt.body.contains("This is a scheduled run"));
        assert!(store.take_bot_prompt(chat).unwrap().is_none());
        store.requeue(prompt.id).unwrap();
        assert_eq!(store.take_bot_prompt(chat).unwrap().unwrap().id, prompt.id);
    }

    #[test]
    fn a_busy_bot_chat_holds_one_tick_across_a_restart() {
        let (directory, mut store) = store();
        make_bot(&mut store);
        let (_, chat) = ticking(&mut store, 0);
        let id = bot_schedule(&mut store, tsumugi_model::BotScheduleMode::Chat);
        for due in [30 * MINUTE, 60 * MINUTE, 90 * MINUTE] {
            assert_eq!(
                store.settle_bot_chat(&id, Some(due), due, None).unwrap(),
                (None, Some(due))
            );
        }
        assert!(pending(&mut store, chat).is_empty());
        drop(store);
        let mut store = Store::open(&directory.path().join("delegation/state.sqlite3")).unwrap();
        let (_, kept) = store.schedule_named(&id).unwrap();
        assert_eq!(kept.held_ms, Some(90 * MINUTE));
        let due = 100 * MINUTE;
        let (run, held) = store.settle_bot_chat(&id, None, due, Some(chat)).unwrap();
        assert_eq!(held, None);
        assert_eq!(run.unwrap().due_ms, 90 * MINUTE);
        assert_eq!(pending(&mut store, chat).len(), 1);
    }

    #[test]
    fn a_missed_bot_chat_tick_is_skipped_and_a_missing_bot_pauses_the_schedule() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let id = bot_schedule(&mut store, tsumugi_model::BotScheduleMode::Chat);
        let due = 30 * MINUTE;
        let late = due + (u64::from(DEFAULT_GRACE_MINUTES) + 1) * MINUTE;
        let (run, held) = store.settle_bot_chat(&id, Some(due), late, None).unwrap();
        assert_eq!(run.unwrap().outcome, RunOutcome::SkippedMissed);
        assert_eq!(held, None);
        store
            .connection
            .execute("DELETE FROM bots WHERE id = 'b1'", [])
            .unwrap();
        let (run, held) = store
            .settle_bot_chat(&id, None, late + MINUTE, None)
            .unwrap();
        let run = run.unwrap();
        assert_eq!(held, None);
        assert_eq!(run.outcome, RunOutcome::Failed);
        assert!(run.note.unwrap().contains("gone"));
        assert!(!store.schedule_named(&id).unwrap().1.enabled);
    }

    #[test]
    fn a_bot_chat_schedule_run_by_hand_holds_a_tick_without_queueing_an_issue() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let id = bot_schedule(&mut store, tsumugi_model::BotScheduleMode::Chat);
        let (_, chat) = ticking(&mut store, 0);
        store.set_schedule_enabled(&id, false, 0).unwrap();
        assert!(store.run_schedule_now(&id, MINUTE, Ok(())).is_err());
        store.hold_tick(&id, MINUTE).unwrap();
        assert!(store.hold_tick(&id, MINUTE + 1).is_err());
        assert_eq!(
            store
                .settle_bot_chat(&id, None, MINUTE, Some(chat))
                .unwrap()
                .0
                .unwrap()
                .outcome,
            RunOutcome::Delivered
        );
        assert_eq!(pending(&mut store, chat).len(), 1);
        assert!(store.local_issues().unwrap().is_empty());
    }

    #[test]
    fn a_bot_task_schedule_queues_only_one_unfinished_bot_led_project_task() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let id = bot_schedule(&mut store, tsumugi_model::BotScheduleMode::Task);
        let run = store
            .settle_schedule(&id, MINUTE, MINUTE, Ok(()))
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Queued);
        let task_id = run.issue.unwrap();
        let (_, issue) = store.local_issue_named(&task_id).unwrap();
        assert_eq!(issue.project.as_deref(), Some("p1"));
        assert_eq!(issue.bot.as_deref(), Some("b1"));
        assert_eq!(issue.schedule.as_deref(), Some(id.as_str()));
        assert_eq!(issue.dir, crate::projects::task_folder("p1", &task_id));
        assert_eq!(issue.title, "Look around the project's");
        assert_eq!(issue.body, "Triage new issues");
        assert_eq!(
            store.local_issue_launch(&task_id).unwrap(),
            Default::default()
        );
        let worker: String = store
            .connection
            .query_row(
                "SELECT profile FROM task_worker_launches WHERE issue = ?1",
                [&task_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(worker, "work");
        let later = 2 * MINUTE;
        let skipped = store
            .settle_schedule(&id, later, later, Ok(()))
            .unwrap()
            .unwrap();
        assert_eq!(skipped.outcome, RunOutcome::SkippedBusy);
        assert_eq!(store.local_issues().unwrap().len(), 1);
    }

    #[test]
    fn a_bot_task_schedule_run_by_hand_queues_a_project_task_and_pauses_if_the_bot_is_gone() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let id = bot_schedule(&mut store, tsumugi_model::BotScheduleMode::Task);
        store.set_schedule_enabled(&id, false, 0).unwrap();
        let run = store.run_schedule_now(&id, MINUTE, Ok(())).unwrap();
        let issue = store.local_issue_named(&run.issue.unwrap()).unwrap().1;
        assert_eq!(issue.project.as_deref(), Some("p1"));
        assert_eq!(issue.bot.as_deref(), Some("b1"));
        assert!(store.run_schedule_now(&id, MINUTE + 1, Ok(())).is_err());
        store
            .connection
            .execute("DELETE FROM bots WHERE id = 'b1'", [])
            .unwrap();
        assert!(store.run_schedule_now(&id, MINUTE + 2, Ok(())).is_err());
        let (_, schedule) = store.schedule_named(&id).unwrap();
        assert!(!schedule.enabled);
        assert!(schedule.last.unwrap().note.unwrap().contains("gone"));
        assert_eq!(store.local_issues().unwrap().len(), 1);
    }

    #[test]
    fn deleting_a_bot_removes_its_chat_task_and_tidy_schedules() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let chat = bot_schedule(&mut store, tsumugi_model::BotScheduleMode::Chat);
        let task = bot_schedule(&mut store, tsumugi_model::BotScheduleMode::Task);
        let tidy = tidying(&mut store, "b1", 0);
        let other = enabled(&mut store, "Other", 0);
        store.delete_bot("b1").unwrap();
        for id in [chat, task, tidy] {
            assert!(store.schedule_named(&id).is_err());
        }
        assert!(store.schedule_named(&other).is_ok());
    }

    #[test]
    fn a_tick_due_while_the_session_waits_for_input_is_handed_to_it_once() {
        let (_directory, mut store) = store();
        let (id, session) = ticking(&mut store, 0);
        let run = store
            .settle_tick(&id, Some(30 * MINUTE), 30 * MINUTE, &waiting)
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Delivered);
        assert_eq!(run.due_ms, 30 * MINUTE);
        assert!(run.issue.is_none());
        // Looking again, at the same time or later, adds nothing.
        assert_eq!(
            store.settle_tick(&id, None, 31 * MINUTE, &waiting).unwrap(),
            None
        );
        assert_eq!(
            store
                .settle_tick(&id, Some(30 * MINUTE), 31 * MINUTE, &waiting)
                .unwrap(),
            None
        );
        let told = pending(&mut store, session);
        assert_eq!(told.len(), 1);
        assert!(told[0].contains("Triage new issues"), "{}", told[0]);
        assert!(store.local_issues().unwrap().is_empty());
        let (_, kept) = store.schedule_named(&id).unwrap();
        assert_eq!(kept.last.unwrap().outcome, RunOutcome::Delivered);
        assert_eq!(kept.held_ms, None);
    }

    #[test]
    fn the_times_due_during_a_long_turn_are_held_as_one_tick_and_delivered_when_it_ends() {
        let (_directory, mut store) = store();
        let (id, session) = ticking(&mut store, 0);
        for step in 1..=5 {
            let at = step * 30 * MINUTE;
            assert_eq!(
                store.settle_tick(&id, Some(at), at, &working).unwrap(),
                None
            );
        }
        assert!(pending(&mut store, session).is_empty());
        let (_, held) = store.schedule_named(&id).unwrap();
        assert_eq!(held.held_ms, Some(150 * MINUTE));
        // The turn ends: one tick comes, for however many were due.
        let run = store
            .settle_tick(&id, None, 160 * MINUTE, &waiting)
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Delivered);
        assert_eq!(run.due_ms, 150 * MINUTE);
        assert_eq!(pending(&mut store, session).len(), 1);
        assert_eq!(
            store
                .settle_tick(&id, None, 170 * MINUTE, &waiting)
                .unwrap(),
            None
        );
    }

    #[test]
    fn a_tick_is_not_added_while_the_last_one_has_not_reached_the_session() {
        let (_directory, mut store) = store();
        let (id, session) = ticking(&mut store, 0);
        store
            .settle_tick(&id, Some(30 * MINUTE), 30 * MINUTE, &waiting)
            .unwrap();
        // Not taken yet: the next time is held, and nothing piles up behind it.
        assert_eq!(
            store
                .settle_tick(&id, Some(60 * MINUTE), 60 * MINUTE, &waiting)
                .unwrap(),
            None
        );
        let (_, kept) = store.schedule_named(&id).unwrap();
        assert_eq!(kept.held_ms, Some(60 * MINUTE));
        assert_eq!(pending(&mut store, session).len(), 1);
        // Once it was taken, the held one is delivered.
        assert!(
            store
                .settle_tick(&id, None, 61 * MINUTE, &waiting)
                .unwrap()
                .is_some()
        );
        assert_eq!(pending(&mut store, session).len(), 1);
    }

    #[test]
    fn a_restarted_host_neither_loses_a_held_tick_nor_delivers_one_twice() {
        let (directory, mut store) = store();
        let (id, session) = ticking(&mut store, 0);
        store
            .settle_tick(&id, Some(30 * MINUTE), 30 * MINUTE, &working)
            .unwrap();
        drop(store);
        let mut again = Store::open(&directory.path().join("delegation/state.sqlite3")).unwrap();
        // The same time seen again by the new host is not held a second time.
        assert_eq!(
            again
                .settle_tick(&id, Some(30 * MINUTE), 31 * MINUTE, &working)
                .unwrap(),
            None
        );
        assert!(
            again
                .settle_tick(&id, None, 32 * MINUTE, &waiting)
                .unwrap()
                .is_some()
        );
        // Two hosts that look at the same moment deliver it once.
        let mut other = Store::open(&directory.path().join("delegation/state.sqlite3")).unwrap();
        assert_eq!(
            other.settle_tick(&id, None, 32 * MINUTE, &waiting).unwrap(),
            None
        );
        assert_eq!(pending(&mut again, session).len(), 1);
    }

    #[test]
    fn a_time_missed_past_the_grace_is_skipped_and_never_held() {
        let (_directory, mut store) = store();
        let (id, session) = ticking(&mut store, 0);
        let run = store
            .settle_tick(&id, Some(HOUR), 14 * HOUR, &waiting)
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::SkippedMissed);
        assert!(pending(&mut store, session).is_empty());
        assert_eq!(store.schedule_named(&id).unwrap().1.held_ms, None);
    }

    #[test]
    fn saving_a_schedule_after_the_selected_session_ends_is_refused() {
        let (_directory, mut store) = store();
        let (id, session) = ticking(&mut store, 0);
        let (_, kept) = store.schedule_named(&id).unwrap();
        store.end(session).unwrap();
        let mut schedule = new("Wake");
        schedule.dir.clear();
        schedule.profile = None;
        schedule.target = kept.target;
        assert!(
            store
                .add_schedule(schedule)
                .unwrap_err()
                .message
                .contains("no longer running")
        );
    }

    #[test]
    fn a_schedule_whose_session_ended_is_paused_and_says_so() {
        let (_directory, mut store) = store();
        let (id, session) = ticking(&mut store, 0);
        store
            .settle_tick(&id, Some(30 * MINUTE), 30 * MINUTE, &working)
            .unwrap();
        store.end(session).unwrap();
        let run = store
            .settle_tick(&id, Some(60 * MINUTE), 60 * MINUTE, &waiting)
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Failed);
        assert!(run.note.unwrap().contains("ended"));
        let (_, kept) = store.schedule_named(&id).unwrap();
        assert!(!kept.enabled, "the schedule pauses itself");
        assert_eq!(kept.held_ms, None);
        assert!(store.next_undelivered(session).unwrap().is_none());
    }

    #[test]
    fn pausing_or_changing_the_timetable_drops_a_held_tick_and_enabling_brings_none_back() {
        let (_directory, mut store) = store();
        let (id, session) = ticking(&mut store, 0);
        store
            .settle_tick(&id, Some(30 * MINUTE), 30 * MINUTE, &working)
            .unwrap();
        store.set_schedule_enabled(&id, false, HOUR).unwrap();
        assert_eq!(store.schedule_named(&id).unwrap().1.held_ms, None);
        store.set_schedule_enabled(&id, true, 2 * HOUR).unwrap();
        assert_eq!(
            store.settle_tick(&id, None, 3 * HOUR, &waiting).unwrap(),
            None
        );
        store
            .settle_tick(&id, Some(150 * MINUTE), 150 * MINUTE, &working)
            .unwrap();
        store
            .edit_schedule(
                &id,
                ScheduleEdit {
                    cadence: Some(Cadence::Every { minutes: 60 }),
                    ..Default::default()
                },
                3 * HOUR,
            )
            .unwrap();
        assert_eq!(store.schedule_named(&id).unwrap().1.held_ms, None);
        assert!(pending(&mut store, session).is_empty());
    }

    #[test]
    fn running_a_tick_by_hand_holds_it_for_the_session_even_while_paused() {
        let (_directory, mut store) = store();
        let (id, session) = ticking(&mut store, 0);
        store.set_schedule_enabled(&id, false, HOUR).unwrap();
        store.hold_tick(&id, 2 * HOUR).unwrap();
        assert_eq!(store.schedule_named(&id).unwrap().1.held_ms, Some(2 * HOUR));
        // Asking again while one is held is refused, as for a queued request.
        assert!(store.hold_tick(&id, 2 * HOUR).is_err());
        // It is handed over when the session waits, though the schedule is paused.
        assert_eq!(store.tick_schedules().unwrap().len(), 1);
        assert_eq!(
            store.settle_tick(&id, None, 3 * HOUR, &working).unwrap(),
            None
        );
        let run = store
            .settle_tick(&id, None, 3 * HOUR, &waiting)
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Delivered);
        assert_eq!(pending(&mut store, session).len(), 1);
        assert!(store.tick_schedules().unwrap().is_empty());
    }

    #[test]
    fn deleting_a_tick_schedule_leaves_the_sessions_it_woke_and_their_workers_alone() {
        let (_directory, mut store) = store();
        let (id, session) = ticking(&mut store, 0);
        let worker = store
            .register(crate::delegation::store::NewSession {
                parent: Some(session),
                agent: tsumugi_model::Agent::Claude,
                profile: tsumugi_model::profile::ProfileId::builtin(tsumugi_model::Agent::Claude),
                home: None,
                name: "worker".into(),
                cwd: "/repo".into(),
                launch: crate::settings::Settings::default(),
                model: None,
                permissions: tsumugi_model::AgentPermissions::Default,
                started_ms: 1,
                name_given: false,
                code: None,
            })
            .unwrap()
            .0;
        store.supervise(worker).unwrap();
        store.delete_schedule(&id).unwrap();
        assert!(!store.session(worker).unwrap().unwrap().ended);
        assert!(!store.session(session).unwrap().unwrap().ended);
        // The worker is still the supervisor's: its report reaches it.
        store.report_done(worker, "succeeded", "done", &[]).unwrap();
    }

    #[test]
    fn changing_or_deleting_a_schedule_leaves_the_work_it_queued_alone() {
        let (_directory, mut store) = store();
        let id = enabled(&mut store, "Triage", 0);
        store
            .settle_schedule(&id, 9 * HOUR, 9 * HOUR, ready())
            .unwrap();
        let issue = store.local_issues().unwrap().remove(0);
        store.claim_local_issues().unwrap();
        store
            .connection
            .execute("UPDATE local_issues SET state = 'running'", [])
            .unwrap();
        store
            .edit_schedule(
                &id,
                ScheduleEdit {
                    prompt: Some("Another prompt".into()),
                    name: Some("Renamed".into()),
                    ..Default::default()
                },
                10 * HOUR,
            )
            .unwrap();
        let kept = store.local_issues().unwrap().remove(0);
        assert_eq!(
            (kept.title.as_str(), kept.state),
            ("Triage", State::Running)
        );
        assert_eq!(kept.body, issue.body);
        store.delete_schedule(&id).unwrap();
        let kept = store.local_issues().unwrap().remove(0);
        assert_eq!(kept.state, State::Running);
        assert!(store.numbered_schedules().unwrap().is_empty());
        assert!(store.schedule_runs(&id, 10).unwrap().is_empty());
    }

    #[test]
    fn a_new_timetable_allows_the_times_from_then_on_and_other_changes_do_not() {
        let (_directory, mut store) = store();
        let id = enabled(&mut store, "Triage", 0);
        store
            .edit_schedule(
                &id,
                ScheduleEdit {
                    name: Some("Renamed".into()),
                    ..Default::default()
                },
                20 * HOUR,
            )
            .unwrap();
        assert!(
            store
                .settle_schedule(&id, 9 * HOUR, 21 * HOUR, ready())
                .unwrap()
                .is_some(),
            "a rename keeps the times already allowed"
        );
        store
            .edit_schedule(
                &id,
                ScheduleEdit {
                    cadence: Some(Cadence::Daily { hour: 7, minute: 0 }),
                    ..Default::default()
                },
                40 * HOUR,
            )
            .unwrap();
        assert_eq!(
            store
                .settle_schedule(&id, 31 * HOUR, 41 * HOUR, ready())
                .unwrap(),
            None,
            "a time from before the change is not run"
        );
        let (_, kept) = store.schedule_named(&id).unwrap();
        assert_eq!(kept.cadence, Cadence::Daily { hour: 7, minute: 0 });
        assert_eq!(kept.name, "Renamed");
    }

    #[test]
    fn running_now_queues_a_request_enabled_or_not_unless_the_last_one_is_unfinished() {
        let (_directory, mut store) = store();
        let schedule = new("Triage");
        let id = schedule.id.clone();
        store.add_schedule(schedule).unwrap();
        let run = store.run_schedule_now(&id, 5 * HOUR, ready()).unwrap();
        assert_eq!(run.outcome, RunOutcome::Queued);
        assert_eq!(store.local_issues().unwrap().len(), 1);
        let refused = store.run_schedule_now(&id, 6 * HOUR, ready()).unwrap_err();
        assert_eq!(refused.code, Code::Refused);
        store
            .connection
            .execute("UPDATE local_issues SET state = 'done'", [])
            .unwrap();
        let refused = store
            .run_schedule_now(&id, 7 * HOUR, Err("The directory is gone".into()))
            .unwrap_err();
        assert!(refused.message.contains("directory"));
        assert_eq!(store.local_issues().unwrap().len(), 1);
    }

    #[test]
    fn only_the_latest_times_are_remembered_and_the_newest_is_shown_as_the_last() {
        let (_directory, mut store) = store();
        let id = enabled(&mut store, "Triage", 0);
        for day in 1..=60u64 {
            store
                .settle_schedule(&id, day * 24 * HOUR, day * 24 * HOUR, Err("down".into()))
                .unwrap();
        }
        assert_eq!(store.schedule_runs(&id, 1000).unwrap().len(), 50);
        let (_, kept) = store.schedule_named(&id).unwrap();
        assert_eq!(kept.last.unwrap().due_ms, 60 * 24 * HOUR);
    }

    #[test]
    fn a_schedule_is_named_by_its_number_or_the_start_of_its_id() {
        let (_directory, mut store) = store();
        let one = new("One");
        let two = new("Two");
        let (one_id, two_id) = (one.id.clone(), two.id.clone());
        store.add_schedule(one).unwrap();
        store.add_schedule(two).unwrap();
        assert_eq!(store.schedule_named("#2").unwrap().1.id, two_id);
        assert_eq!(store.schedule_named(&one_id[..12]).unwrap().0, 1);
        assert_eq!(store.schedule_named("zz").unwrap_err().code, Code::NotFound);
        store.delete_schedule(&two_id).unwrap();
        store.add_schedule(new("Three")).unwrap();
        assert_eq!(
            store.schedule_named("3").unwrap().1.name,
            "Three",
            "a number is not handed on"
        );
    }

    #[test]
    fn a_database_from_before_schedules_gains_them_without_losing_issues() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("old.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let issue = tsumugi_model::NewLocalIssue {
            project: None,
            id: SessionId::new().to_string(),
            dir: std::env::temp_dir(),
            title: "Kept".into(),
            body: "Body".into(),
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
        };
        store.add_local_issue(issue).unwrap();
        drop(store);
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "DROP TABLE schedule_issues; DROP TABLE schedule_runs; DROP TABLE schedules;
                 PRAGMA user_version = 14;",
            )
            .unwrap();
        drop(connection);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.local_issues().unwrap()[0].title, "Kept");
        store.add_schedule(new("Triage")).unwrap();
    }

    /// 1970-01-02 09:00 UTC, when the one-time schedules here are due.
    const ONCE_DUE: u64 = 33 * HOUR;

    /// A one-time schedule due at [`ONCE_DUE`] for `target`, enabled at `now`.
    fn one_time(store: &mut Store, target: ScheduleTarget, now: u64) -> String {
        let mut schedule = new("Wake");
        schedule.cadence = Cadence::once("1970-01-02 09:00").unwrap();
        if target != ScheduleTarget::Queue {
            schedule.dir.clear();
            schedule.profile = None;
        }
        schedule.target = target;
        let id = schedule.id.clone();
        store.add_schedule(schedule).unwrap();
        store.set_schedule_enabled(&id, true, now).unwrap();
        id
    }

    /// A session that runs, with the schedule target of its code.
    fn running_session(store: &mut Store) -> (SessionId, ScheduleTarget) {
        let (tick, session) = ticking(store, 0);
        store.delete_schedule(&tick).unwrap();
        let record = store.session(session).unwrap().unwrap();
        let code = record.code.as_str().to_owned();
        (session, ScheduleTarget::Session { code })
    }

    fn chat_of_b1() -> ScheduleTarget {
        ScheduleTarget::Bot {
            bot: "b1".into(),
            mode: tsumugi_model::BotScheduleMode::Chat,
        }
    }

    fn kept(store: &Store) -> Vec<String> {
        let all = store.numbered_schedules().unwrap();
        all.into_iter().map(|(_, schedule)| schedule.id).collect()
    }

    #[test]
    fn a_one_time_schedule_goes_away_once_its_tick_is_delivered_and_a_restarted_host_delivers_nothing_again()
     {
        let (directory, mut store) = store();
        let (session, target) = running_session(&mut store);
        let id = one_time(&mut store, target, 0);
        let run = store
            .settle_tick(&id, Some(ONCE_DUE), ONCE_DUE, &waiting)
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Delivered);
        assert!(kept(&store).is_empty());
        drop(store);
        let mut again = Store::open(&directory.path().join("delegation/state.sqlite3")).unwrap();
        assert!(again.tick_schedules().unwrap().is_empty());
        assert_eq!(
            again
                .settle_tick(&id, Some(ONCE_DUE), ONCE_DUE + MINUTE, &waiting)
                .unwrap(),
            None
        );
        assert_eq!(pending(&mut again, session).len(), 1);
    }

    #[test]
    fn a_one_time_schedule_held_for_a_busy_bot_is_delivered_once_when_its_turn_ends() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let (chat, _) = running_session(&mut store);
        let id = one_time(&mut store, chat_of_b1(), 0);
        assert_eq!(
            store
                .settle_bot_chat(&id, Some(ONCE_DUE), ONCE_DUE, None)
                .unwrap(),
            (None, Some(ONCE_DUE))
        );
        let (run, held) = store
            .settle_bot_chat(&id, None, ONCE_DUE + HOUR, Some(chat))
            .unwrap();
        assert_eq!(run.unwrap().outcome, RunOutcome::Delivered);
        assert_eq!(held, None);
        assert!(kept(&store).is_empty());
        assert_eq!(
            store
                .settle_bot_chat(&id, None, ONCE_DUE + 2 * HOUR, Some(chat))
                .unwrap(),
            (None, None)
        );
        let messages = pending(&mut store, chat);
        assert_eq!(messages.len(), 1);
        assert!(messages[0].contains("Triage new issues"));
    }

    #[test]
    fn a_one_time_schedule_that_queues_an_issue_goes_away_and_leaves_the_issue() {
        let (_directory, mut store) = store();
        let id = one_time(&mut store, ScheduleTarget::Queue, 0);
        let run = store
            .settle_schedule(&id, ONCE_DUE, ONCE_DUE, ready())
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Queued);
        assert!(kept(&store).is_empty());
        let issues = store.local_issues().unwrap();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].schedule.as_deref(), Some(id.as_str()));
        let launch = store.local_issue_launch(&issues[0].id).unwrap();
        assert_eq!(launch.profile.as_deref(), Some("work"));
    }

    #[test]
    fn a_one_time_schedule_missed_past_its_grace_stays_paused_and_says_it_was_missed() {
        let (_directory, mut store) = store();
        make_bot(&mut store);
        let queue = one_time(&mut store, ScheduleTarget::Queue, 0);
        let chat = one_time(&mut store, chat_of_b1(), 0);
        let late = ONCE_DUE + u64::from(DEFAULT_GRACE_MINUTES) * MINUTE + 1;
        store
            .settle_schedule(&queue, ONCE_DUE, late, ready())
            .unwrap();
        store
            .settle_bot_chat(&chat, Some(ONCE_DUE), late, None)
            .unwrap();
        for id in [&queue, &chat] {
            let (_, schedule) = store.schedule_named(id).unwrap();
            assert!(!schedule.enabled);
            assert_eq!(schedule.held_ms, None);
            assert_eq!(schedule.last.unwrap().outcome, RunOutcome::SkippedMissed);
        }
        assert!(store.local_issues().unwrap().is_empty());
    }

    #[test]
    fn a_one_time_schedule_cannot_be_enabled_or_moved_to_a_time_that_has_passed() {
        let (_directory, mut store) = store();
        let id = one_time(&mut store, ScheduleTarget::Queue, 0);
        store.set_schedule_enabled(&id, false, HOUR).unwrap();
        assert!(store.set_schedule_enabled(&id, true, ONCE_DUE).is_err());
        let at = |when: &str| ScheduleEdit {
            cadence: Some(Cadence::once(when).unwrap()),
            ..Default::default()
        };
        assert!(
            store
                .edit_schedule(&id, at("1970-01-01 01:00"), 2 * HOUR)
                .is_err()
        );
        store
            .edit_schedule(&id, at("1970-01-03 09:00"), 2 * HOUR)
            .unwrap();
        store.set_schedule_enabled(&id, true, ONCE_DUE).unwrap();
        let tidy = tidying(&mut store, "b1", 0);
        assert!(
            store
                .edit_schedule(&tidy, at("1970-01-03 09:00"), 2 * HOUR)
                .is_err()
        );
    }

    #[test]
    fn a_one_time_schedule_waits_for_a_sleeping_session_and_pauses_for_one_that_ended() {
        let (_directory, mut store) = store();
        let (session, target) = running_session(&mut store);
        let ScheduleTarget::Session { code } = target.clone() else {
            unreachable!()
        };
        let id = one_time(&mut store, target, 0);
        store.hibernate(session).unwrap();
        assert_eq!(store.asleep(&code).unwrap(), Some(session));
        assert_eq!(
            store
                .settle_tick(&id, Some(ONCE_DUE), ONCE_DUE, &waiting)
                .unwrap(),
            None
        );
        let (_, schedule) = store.schedule_named(&id).unwrap();
        assert!(schedule.enabled);
        assert_eq!(schedule.held_ms, Some(ONCE_DUE));

        let (other, target) = running_session(&mut store);
        let gone = one_time(&mut store, target, 0);
        store.end(other).unwrap();
        let run = store
            .settle_tick(&gone, None, HOUR, &waiting)
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, RunOutcome::Failed);
        assert!(!store.schedule_named(&gone).unwrap().1.enabled);
    }
}
