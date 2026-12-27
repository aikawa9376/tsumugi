//! The schedules the work host runs by itself, even while no window is open.
use tsumugi_model::{
    BotScheduleMode, NewSchedule, RunOutcome, Schedule, ScheduleEdit, ScheduleRun, ScheduleTarget,
    SessionId, State,
};
use tsumugi_protocol::{Answer, TreeChange};

use crate::delegation::Error;
use crate::delegation::app::{root, with_store};
use crate::delegation::store::Store;
use crate::watch::Watched;

/// Every schedule, as the host last settled it, with when each enabled one is
/// next due.
pub(crate) fn listed(store: &Store, now_ms: u64) -> crate::delegation::Result<Vec<Schedule>> {
    Ok(store
        .numbered_schedules()?
        .into_iter()
        .map(|(_, mut schedule)| {
            schedule.next_ms = schedule
                .enabled
                .then(|| {
                    crate::schedule_time::next_after(&schedule.timezone, &schedule.cadence, now_ms)
                })
                .flatten();
            schedule
        })
        .collect())
}

pub(crate) async fn publish(watched: &Watched) -> Result<(), String> {
    publish_at(watched, tsumugi_model::time::now_ms()).await
}

pub(crate) async fn publish_at(watched: &Watched, now: u64) -> Result<(), String> {
    let (schedules, reports) = with_store(&root(), move |store| {
        Ok((listed(store, now)?, store.reports()?))
    })
    .await
    .map_err(|e| e.to_string())?;
    watched.record([TreeChange::Schedules { schedules, reports }]);
    Ok(())
}

/// Settle every time that came due by `now_ms`: each queues its request as an
/// issue, or is skipped, and is recorded either way so that it is not seen
/// again. `ready` says whether a schedule can run here, and what to put right
/// if not.
pub(crate) fn fire_due(
    store: &mut Store,
    now_ms: u64,
    ready: &dyn Fn(&Schedule) -> Result<(), String>,
) -> crate::delegation::Result<Vec<(Schedule, ScheduleRun)>> {
    let mut settled = Vec::new();
    for (schedule, cursor) in store.due_schedules()? {
        let Some(due) =
            crate::schedule_time::latest_in(&schedule.timezone, &schedule.cadence, cursor, now_ms)
        else {
            continue;
        };
        if let Some(run) = store.settle_schedule(&schedule.id, due, now_ms, ready(&schedule))? {
            settled.push((schedule, run));
        }
    }
    Ok(settled)
}

#[derive(Default)]
struct Wake {
    runs: Vec<(Schedule, ScheduleRun)>,
    open: Vec<(String, String, u64)>,
    prompts: Vec<(SessionId, String, tsumugi_model::Agent)>,
}

/// Settle held ticks that can reach their target and find the ones that need
/// a Home Chat opened before they can be delivered.
fn wake_due(
    store: &mut Store,
    now_ms: u64,
    shown: &[tsumugi_model::Session],
) -> crate::delegation::Result<Wake> {
    let visible = |id: SessionId| shown.iter().find(|shown| shown.delegation == Some(id));
    let waits = |id| visible(id).is_some_and(|s| matches!(s.state, State::Idle | State::Done));
    let ticks = store.tick_schedules()?;
    let dirs = if ticks.iter().any(|(schedule, _)| {
        matches!(
            schedule.target,
            ScheduleTarget::Tidy { .. } | ScheduleTarget::Bot { .. }
        )
    }) {
        Some(store.running_session_dirs()?)
    } else {
        None
    };
    let running_chat = |bot: &tsumugi_model::bot::Bot| dirs.as_ref()?.first_at(&bot.home);
    let projects = crate::projects::projects_root();
    let bot_of = |store: &Store, id: &str| {
        let mut found = match store.bot(id) {
            Ok(bot) => bot,
            Err(error) if error.code == crate::delegation::Code::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        found.home = tsumugi_model::bot::home(&projects, &found.project, &found.id);
        Ok(Some(found))
    };
    let mut settled = Wake::default();
    for (schedule, cursor) in ticks {
        let due =
            crate::schedule_time::latest_in(&schedule.timezone, &schedule.cadence, cursor, now_ms);
        let run = match &schedule.target {
            ScheduleTarget::Session { .. } => {
                store.settle_tick(&schedule.id, due, now_ms, &waits)?
            }
            ScheduleTarget::Tidy { bot } => {
                let free = bot_of(store, bot.as_str())?
                    .map(|bot| crate::bots::tidy::free(&bot, running_chat(&bot), shown));
                store.settle_tidy(&schedule.id, due, now_ms, &|_| free)?
            }
            ScheduleTarget::Bot {
                bot,
                mode: BotScheduleMode::Chat,
            } => {
                let found = bot_of(store, bot.as_str())?;
                let running = found.as_ref().and_then(running_chat);
                let ready = running.filter(|&id| {
                    visible(id).is_some_and(|s| {
                        crate::bots::chat::settled(&s.state, crate::replies::awaits(&s.id))
                    })
                });
                let (run, held) = store.settle_bot_chat(&schedule.id, due, now_ms, ready)?;
                if let Some(held) = held
                    && running.is_none()
                {
                    settled.open.push((schedule.id.clone(), bot.clone(), held));
                }
                run
            }
            _ => None,
        };
        if let Some(run) = run {
            settled.runs.push((schedule, run));
        }
    }
    settled.find_prompts(shown, || store.pending_bot_prompts())?;
    Ok(settled)
}

impl Wake {
    fn find_prompts(
        &mut self,
        shown: &[tsumugi_model::Session],
        read: impl FnOnce() -> crate::delegation::Result<std::collections::BTreeSet<String>>,
    ) -> crate::delegation::Result<()> {
        let mut recipients = shown
            .iter()
            .filter_map(|session| Some((session.delegation?, session)))
            .filter(|(_, session)| {
                crate::bots::accepts_external_prompt(&session.state)
                    && !crate::replies::awaits(&session.id)
            })
            .peekable();
        if recipients.peek().is_none() {
            return Ok(());
        }
        let pending = read()?;
        for (id, session) in recipients {
            if pending.contains(&id.to_string()) {
                self.prompts.push((id, session.id.clone(), session.agent));
            }
        }
        Ok(())
    }
}

/// Wake the sessions whose schedules are due. What it settles is shown to the
/// windows with the schedules the watch publishes next.
pub(crate) async fn wake(
    watched: &Watched,
    shown: &[tsumugi_model::Session],
) -> Result<(), String> {
    let shown = shown.to_vec();
    let now_ms = tsumugi_model::time::now_ms();
    let settled = with_store(&root(), move |store| wake_due(store, now_ms, &shown))
        .await
        .map_err(|e| e.to_string())?;
    for (id, terminal, agent) in settled.prompts {
        hand_prompt(id, &terminal, agent).await?;
    }
    for (id, bot, held) in settled.open {
        if let Err(error) = crate::bots::open_chat(watched, bot, false, None).await {
            tracing::warn!(schedule = %id, error = %error.message, "cannot open a scheduled Home Chat");
            with_store(&root(), move |store| {
                store.fail_bot_chat_open(&id, held, tsumugi_model::time::now_ms(), error.message)
            })
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    for (schedule, run) in &settled.runs {
        tracing::info!(
            schedule = %schedule.name,
            outcome = run.outcome.word(),
            note = run.note.as_deref().unwrap_or(""),
            "settled a schedule tick"
        );
        if let ScheduleTarget::Tidy { bot } = &schedule.target
            && run.outcome == RunOutcome::Delivered
        {
            let started = crate::bots::tidy::try_start(
                watched,
                bot.clone(),
                None,
                Some((schedule.id.clone(), run.clone())),
                false,
            )
            .await;
            let id = schedule.id.clone();
            let run = run.clone();
            let failure = match started {
                Ok(Ok(_)) => continue,
                Ok(Err(_)) => None,
                Err(error) => {
                    tracing::warn!(schedule = %schedule.name, error = %error.message, "cannot start a scheduled tidy");
                    Some(error.message)
                }
            };
            with_store(&root(), move |store| match failure {
                None => store.hold_tidy(&id, &run),
                Some(note) => {
                    store.fail_schedule_run(&id, &run, tsumugi_model::time::now_ms(), note)
                }
            })
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

async fn hand_prompt(
    id: SessionId,
    terminal: &str,
    agent: tsumugi_model::Agent,
) -> Result<(), String> {
    let Some(message) = with_store(&root(), move |store| store.take_bot_prompt(id))
        .await
        .map_err(|error| error.to_string())?
    else {
        return Ok(());
    };
    let text = tsumugi_model::conversation::incoming::schedule(&message.body);
    match crate::asks::submit_prompt(terminal, agent, &text, &[], None, true).await {
        Ok(Answer::Done) => {}
        Err(error) => {
            tracing::debug!(%error, session = %id, "scheduled prompt is still waiting for input");
            with_store(&root(), move |store| store.requeue(message.id))
                .await
                .map_err(|error| error.to_string())?;
        }
        Ok(answer) => {
            tracing::warn!(?answer, session = %id, "scheduled prompt delivery was unconfirmed")
        }
    }
    Ok(())
}

/// Whether `schedule` can queue a request on this machine now.
pub(crate) fn ready(schedule: &Schedule) -> Result<(), String> {
    if !schedule.target.queues_issue() {
        return Ok(());
    }
    if matches!(schedule.target, ScheduleTarget::Queue) && !schedule.dir.is_dir() {
        return Err(format!(
            "The directory {} is not available on this machine; choose another with `tsumugi schedule edit {} --dir <path>`",
            schedule.dir.display(),
            schedule.number
        ));
    }
    if let Some(profile) = &schedule.profile {
        let known = profile
            .parse::<tsumugi_model::profile::ProfileId>()
            .ok()
            .is_some_and(|id| crate::settings::current().find_profile(&id).is_some());
        if !known {
            return Err(format!(
                "Profile `{profile}` is not defined; choose another with `tsumugi schedule edit {} --profile <name>`, or add it under Settings → Agents",
                schedule.number
            ));
        }
    }
    Ok(())
}

/// Settle what is due now and tell the windows when anything was.
pub(crate) async fn tick(watched: &Watched, now_ms: u64) -> Result<(), String> {
    let settled = with_store(&root(), move |store| fire_due(store, now_ms, &ready))
        .await
        .map_err(|e| e.to_string())?;
    for (schedule, run) in &settled {
        tracing::info!(
            schedule = %schedule.name,
            outcome = run.outcome.word(),
            note = run.note.as_deref().unwrap_or(""),
            "a schedule was due"
        );
    }
    if !settled.is_empty() {
        publish(watched).await?;
        crate::local_issues::publish(watched).await?;
    }
    Ok(())
}

/// Keep `new`, disabled.
pub(crate) async fn save(watched: &Watched, mut new: NewSchedule) -> Result<Answer, String> {
    if new.timezone.trim().is_empty() {
        new.timezone = crate::schedule_time::system_zone();
    }
    crate::schedule_time::zone(&new.timezone)?;
    if matches!(
        new.target,
        ScheduleTarget::Bot { .. } | ScheduleTarget::Session { .. }
    ) {
        new.dir.clear();
    } else {
        new.dir = tsumugi_sys::fs::canonicalize(&new.dir)
            .ok()
            .filter(|dir| dir.is_dir())
            .ok_or_else(|| "Choose an existing working directory on the work machine".to_owned())?;
    }
    changed(watched, move |store, _| store.add_schedule(new)).await
}

pub(crate) async fn edit(
    watched: &Watched,
    id: String,
    mut edit: ScheduleEdit,
) -> Result<Answer, String> {
    if let Some(zone) = &edit.timezone {
        crate::schedule_time::zone(zone)?;
    }
    if let Some(dir) = &mut edit.dir {
        *dir = tsumugi_sys::fs::canonicalize(&*dir)
            .ok()
            .filter(|dir| dir.is_dir())
            .ok_or_else(|| "Choose an existing working directory on the work machine".to_owned())?;
    }
    changed(watched, move |store, now| {
        store.edit_schedule(&id, edit, now)
    })
    .await
}

/// Enable or pause the schedule: enabling is what allows its times to run.
pub(crate) async fn enable(watched: &Watched, id: String, on: bool) -> Result<Answer, String> {
    changed(watched, move |store, now| {
        store.set_schedule_enabled(&id, on, now)
    })
    .await
}

pub(crate) async fn delete(watched: &Watched, id: String) -> Result<Answer, String> {
    changed(watched, move |store, _| store.delete_schedule(&id)).await
}

/// Queue the schedule's request now, enabled or not; for a schedule that wakes
/// a session, hold a tick for it.
pub(crate) async fn run_now(watched: &Watched, id: String) -> Result<Answer, String> {
    run_by_name(watched, &id)
        .await
        .map(|_| Answer::Done)
        .map_err(|e| e.message)
}

/// The schedule `selector` names, and the run that queued its request; none
/// for a schedule that wakes a session, which holds a tick instead.
pub(crate) async fn run_by_name(
    watched: &Watched,
    selector: &str,
) -> crate::delegation::Result<(Schedule, Option<ScheduleRun>)> {
    let selector = selector.to_owned();
    let done = with_store(&root(), move |store| {
        let (_, schedule) = store.schedule_named(&selector)?;
        let now = tsumugi_model::time::now_ms();
        let run = if schedule.target.queues_issue() {
            store
                .run_schedule_now(&schedule.id, now, ready(&schedule))
                .map(Some)
        } else {
            store.hold_tick(&schedule.id, now).map(|()| None)
        };
        Ok(run.map(|run| (schedule, run)))
    })
    .await?;
    publish(watched).await.map_err(Error::storage)?;
    let done = done?;
    crate::local_issues::publish(watched)
        .await
        .map_err(Error::storage)?;
    watched.relist();
    Ok(done)
}

/// Change the schedules with `change`, given the time it is made at, and tell
/// the windows.
pub(crate) async fn changed(
    watched: &Watched,
    change: impl FnOnce(&mut Store, u64) -> crate::delegation::Result<()> + Send + 'static,
) -> Result<Answer, String> {
    with_store(&root(), move |store| {
        change(store, tsumugi_model::time::now_ms())
    })
    .await
    .map_err(|e| e.to_string())?;
    publish(watched).await?;
    watched.relist();
    Ok(Answer::Done)
}

/// What a schedule says of itself to a command.
pub(crate) fn view(schedule: &Schedule) -> serde_json::Value {
    serde_json::json!({
        "number": schedule.number,
        "id": schedule.id,
        "name": schedule.name,
        "prompt": schedule.prompt,
        "dir": schedule.dir,
        "profile": schedule.profile,
        "timezone": schedule.timezone,
        "cadence": schedule.cadence,
        "target": schedule.target,
        "enabled": schedule.enabled,
        "grace_minutes": schedule.grace_minutes,
        "next_ms": schedule.next_ms,
        "held_ms": schedule.held_ms,
        "last": schedule.last,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::{Cadence, DEFAULT_GRACE_MINUTES, RunOutcome, ScheduleTarget, SessionId};

    const HOUR: u64 = 3_600_000;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("delegation/state.sqlite3")).unwrap();
        (dir, store)
    }

    fn daily(store: &mut Store, zone: &str, hour: u8, now: u64) -> String {
        let new = NewSchedule {
            id: SessionId::new().to_string(),
            name: "Triage".into(),
            prompt: "Triage".into(),
            dir: std::env::temp_dir(),
            profile: None,
            timezone: zone.into(),
            cadence: Cadence::Daily { hour, minute: 0 },
            target: ScheduleTarget::Queue,
            grace_minutes: DEFAULT_GRACE_MINUTES,
        };
        let id = new.id.clone();
        store.add_schedule(new).unwrap();
        store.set_schedule_enabled(&id, true, now).unwrap();
        id
    }

    fn ok(_: &Schedule) -> Result<(), String> {
        Ok(())
    }

    #[test]
    fn each_day_queues_one_request_however_often_the_clock_is_read() {
        let (_dir, mut store) = store();
        // 1970-01-02 00:00 UTC onward.
        let start = 24 * HOUR;
        daily(&mut store, "UTC", 9, start);
        let mut queued = 0;
        // Read every ten minutes for three days.
        let mut now = start;
        while now <= start + 72 * HOUR {
            queued += fire_due(&mut store, now, &ok)
                .unwrap()
                .iter()
                .filter(|(_, run)| run.outcome == RunOutcome::Queued)
                .count();
            // A request that ended frees the schedule for the next day.
            for issue in store.local_issues().unwrap() {
                store.fail_local_issue(&issue.id, "ended").unwrap();
            }
            now += HOUR / 6;
        }
        assert_eq!(queued, 3);
    }

    #[test]
    fn a_restarted_host_picks_up_where_the_last_one_stopped_without_repeating_a_time() {
        let (dir, mut store) = store();
        let start = 24 * HOUR;
        daily(&mut store, "UTC", 9, start);
        let at = start + 10 * HOUR;
        assert_eq!(fire_due(&mut store, at, &ok).unwrap().len(), 1);
        drop(store);
        let mut again = Store::open(&dir.path().join("delegation/state.sqlite3")).unwrap();
        assert!(fire_due(&mut again, at + 1, &ok).unwrap().is_empty());
        assert_eq!(again.local_issues().unwrap().len(), 1);
    }

    #[test]
    fn a_host_down_for_days_runs_the_latest_time_once_if_within_grace_and_skips_it_otherwise() {
        let (_dir, mut store) = store();
        let start = 24 * HOUR;
        daily(&mut store, "UTC", 9, start);
        // Down from day 1 to day 5 at 10:00: the time of day 5, 09:00, is an hour old.
        let back = start + 4 * 24 * HOUR + 10 * HOUR;
        let settled = fire_due(&mut store, back, &ok).unwrap();
        assert_eq!(settled.len(), 1, "the days missed are not run one by one");
        assert_eq!(settled[0].1.outcome, RunOutcome::Queued);
        // Down again until 23:00 the next day: its time is 14 h old, past the 12 h grace.
        let later = start + 5 * 24 * HOUR + 23 * HOUR;
        let settled = fire_due(&mut store, later, &ok).unwrap();
        assert_eq!(settled[0].1.outcome, RunOutcome::SkippedMissed);
    }

    #[test]
    fn the_time_zone_decides_the_day_a_time_falls_on() {
        let (_dir, mut store) = store();
        let start = 24 * HOUR;
        daily(&mut store, "Asia/Tokyo", 9, start);
        // 09:00 in Tokyo is 00:00 UTC, so the first time after `start` (itself
        // 09:00 there) is `start` a day on, and not 09:00 UTC.
        assert!(
            fire_due(&mut store, start + 10 * HOUR, &ok)
                .unwrap()
                .is_empty()
        );
        let settled = fire_due(&mut store, start + 24 * HOUR + HOUR / 2, &ok).unwrap();
        assert_eq!(settled.len(), 1);
        assert_eq!(settled[0].1.due_ms, start + 24 * HOUR);
    }

    #[test]
    fn a_schedule_that_is_not_ready_records_why_and_queues_nothing() {
        let (_dir, mut store) = store();
        let start = 24 * HOUR;
        daily(&mut store, "UTC", 9, start);
        let settled = fire_due(&mut store, start + 10 * HOUR, &|_| {
            Err("The directory is not available".into())
        })
        .unwrap();
        assert_eq!(settled[0].1.outcome, RunOutcome::Failed);
        assert!(store.local_issues().unwrap().is_empty());
    }

    #[test]
    fn a_listing_says_when_each_enabled_schedule_is_next_due_and_none_for_a_paused_one() {
        let (_dir, mut store) = store();
        let start = 24 * HOUR;
        let id = daily(&mut store, "UTC", 9, start);
        let all = listed(&store, start + 10 * HOUR).unwrap();
        assert_eq!(all[0].next_ms, Some(start + 33 * HOUR));
        store.set_schedule_enabled(&id, false, start).unwrap();
        assert_eq!(listed(&store, start).unwrap()[0].next_ms, None);
    }

    /// A supervisor session the tree shows as `state`, and a schedule that
    /// ticks it every 30 minutes, enabled at `now`.
    fn supervised_by_a_tick(
        store: &mut Store,
        state: State,
        now: u64,
    ) -> (
        String,
        tsumugi_model::SessionId,
        Vec<tsumugi_model::Session>,
    ) {
        let (session, _) = store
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
        let code = store
            .session(session)
            .unwrap()
            .unwrap()
            .code
            .as_str()
            .to_owned();
        let new = NewSchedule {
            id: SessionId::new().to_string(),
            name: "Supervise".into(),
            prompt: "Check on your workers".into(),
            dir: std::env::temp_dir(),
            profile: None,
            timezone: "UTC".into(),
            cadence: Cadence::Every { minutes: 30 },
            target: ScheduleTarget::Session { code },
            grace_minutes: DEFAULT_GRACE_MINUTES,
        };
        let id = new.id.clone();
        store.add_schedule(new).unwrap();
        store.set_schedule_enabled(&id, true, now).unwrap();
        (id, session, shown_as(session, state))
    }

    fn shown_as(session: tsumugi_model::SessionId, state: State) -> Vec<tsumugi_model::Session> {
        let mut shown = tsumugi_model::testing::session("supervisor").build();
        shown.delegation = Some(session);
        shown.state = state;
        vec![shown]
    }

    fn heard(store: &mut Store, session: tsumugi_model::SessionId) -> usize {
        let mut count = 0;
        while let Some(message) = store.next_undelivered(session).unwrap() {
            store.delivered(message.id).unwrap();
            count += 1;
        }
        count
    }

    #[test]
    fn a_supervisor_in_a_long_turn_is_ticked_once_when_it_waits_however_often_the_clock_is_read() {
        let (_dir, mut store) = store();
        let start = 24 * HOUR;
        let (_, session, working) = supervised_by_a_tick(&mut store, State::Working, start);
        let idle = shown_as(session, State::Idle);
        let mut ticks = 0;
        // Four hours of work, the clock read every ten minutes: no tick.
        let mut now = start;
        while now <= start + 4 * HOUR {
            wake_due(&mut store, now, &working).unwrap();
            ticks += heard(&mut store, session);
            now += HOUR / 6;
        }
        assert_eq!(ticks, 0);
        // The turn ends; however often it is read, one tick comes.
        for step in 0..6 {
            wake_due(&mut store, now + step * (HOUR / 60), &idle).unwrap();
            ticks += heard(&mut store, session);
        }
        assert_eq!(ticks, 1);
        // And the next time due, a half hour on, brings the next.
        wake_due(&mut store, now + HOUR, &idle).unwrap();
        assert_eq!(heard(&mut store, session), 1);
    }

    #[test]
    fn a_session_the_tree_does_not_show_is_not_ticked() {
        let (_dir, mut store) = store();
        let start = 24 * HOUR;
        let (_, session, _) = supervised_by_a_tick(&mut store, State::Idle, start);
        wake_due(&mut store, start + HOUR, &[]).unwrap();
        assert_eq!(heard(&mut store, session), 0);
    }

    #[test]
    fn a_schedule_that_ticks_a_session_needs_no_directory_or_profile() {
        let mut schedule = Schedule {
            id: "x".into(),
            number: 3,
            name: "n".into(),
            prompt: "p".into(),
            dir: "/no/such/directory/at/all".into(),
            profile: Some("no-such-profile".into()),
            timezone: "UTC".into(),
            cadence: Cadence::Every { minutes: 30 },
            target: ScheduleTarget::Session {
                code: "ab12".into(),
            },
            enabled: true,
            grace_minutes: 10,
            next_ms: None,
            last: None,
            held_ms: None,
        };
        assert_eq!(ready(&schedule), Ok(()));
        schedule.target = ScheduleTarget::Queue;
        assert!(ready(&schedule).is_err());
    }

    #[test]
    fn a_schedule_that_is_missing_its_directory_is_not_ready() {
        let schedule = |dir: &str, profile: Option<&str>| Schedule {
            id: "x".into(),
            number: 3,
            name: "n".into(),
            prompt: "p".into(),
            dir: dir.into(),
            profile: profile.map(Into::into),
            timezone: "UTC".into(),
            cadence: Cadence::Daily { hour: 9, minute: 0 },
            target: ScheduleTarget::Queue,
            enabled: true,
            grace_minutes: 10,
            next_ms: None,
            last: None,
            held_ms: None,
        };
        let error = ready(&schedule("/no/such/directory/at/all", None)).unwrap_err();
        assert!(
            error.contains("not available") && error.contains("edit 3"),
            "{error}"
        );
        let error = ready(&schedule(
            &std::env::temp_dir().to_string_lossy(),
            Some("no-such-profile"),
        ))
        .unwrap_err();
        assert!(
            error.contains("no-such-profile") && error.contains("Settings"),
            "{error}"
        );
        assert_eq!(
            ready(&schedule(&std::env::temp_dir().to_string_lossy(), None)),
            Ok(())
        );
    }

    fn scheduled_bot(store: &mut Store) -> String {
        store.create_project("p1", "Project", "").unwrap();
        store
            .create_bot("b1", "p1", "Reviewer", "", None, None)
            .unwrap();
        let new = NewSchedule {
            id: SessionId::new().to_string(),
            name: "Look around".into(),
            prompt: "Check the queue".into(),
            dir: Default::default(),
            profile: None,
            timezone: "UTC".into(),
            cadence: Cadence::Every { minutes: 30 },
            target: ScheduleTarget::Bot {
                bot: "b1".into(),
                mode: BotScheduleMode::Chat,
            },
            grace_minutes: DEFAULT_GRACE_MINUTES,
        };
        let id = new.id.clone();
        store.add_schedule(new).unwrap();
        store.set_schedule_enabled(&id, true, 0).unwrap();
        id
    }

    fn register_home_chat(store: &mut Store, agent: tsumugi_model::Agent) -> SessionId {
        let home = tsumugi_model::bot::home(&crate::projects::projects_root(), "p1", "b1");
        store
            .register(crate::delegation::store::NewSession {
                parent: None,
                agent,
                profile: tsumugi_model::profile::ProfileId::builtin(agent),
                home: None,
                name: "Reviewer".into(),
                cwd: home,
                launch: crate::settings::Settings::default(),
                model: None,
                permissions: tsumugi_model::AgentPermissions::Default,
                started_ms: 1,
                name_given: true,
                code: None,
            })
            .unwrap()
            .0
    }

    #[test]
    fn a_bot_chat_opens_only_for_a_held_tick_and_waits_for_the_user() {
        let (_dir, mut store) = store();
        let id = scheduled_bot(&mut store);
        assert!(wake_due(&mut store, 0, &[]).unwrap().open.is_empty());
        let due = 30 * 60_000;
        assert_eq!(wake_due(&mut store, due, &[]).unwrap().open.len(), 1);

        let chat = register_home_chat(&mut store, tsumugi_model::Agent::Claude);
        for state in [
            State::Starting,
            State::Working,
            State::Waiting(tsumugi_model::Wait::Input),
        ] {
            let waiting = wake_due(&mut store, due + 1, &shown_as(chat, state)).unwrap();
            assert!(waiting.open.is_empty() && waiting.runs.is_empty());
            assert_eq!(store.schedule_named(&id).unwrap().1.held_ms, Some(due));
        }
        let free = wake_due(&mut store, due + 2, &shown_as(chat, State::Idle)).unwrap();
        assert_eq!(free.runs[0].1.outcome, RunOutcome::Delivered);
        assert_eq!(heard(&mut store, chat), 1);
    }

    #[test]
    fn no_pending_prompts_are_read_without_a_recipient() {
        let working = shown_as(SessionId::new(), State::Working);
        let mut idle = shown_as(SessionId::new(), State::Idle);
        idle[0].delegation = None;
        for shown in [&[][..], &working[..], &idle[..]] {
            Wake::default()
                .find_prompts(shown, || panic!("no session can receive a prompt"))
                .unwrap();
        }
    }

    #[test]
    fn a_scheduled_first_prompt_starts_a_chat_whose_inbox_needs_a_conversation() {
        use tsumugi_model::Agent;

        for agent in [Agent::Codex, Agent::Antigravity] {
            let (_dir, mut store) = store();
            scheduled_bot(&mut store);
            let chat = register_home_chat(&mut store, agent);
            let mut shown = shown_as(chat, State::Idle);
            shown[0].agent = agent;
            let due = 30 * 60_000;
            let first = wake_due(&mut store, due, &shown).unwrap();
            assert_eq!(first.prompts, [(chat, shown[0].id.clone(), agent)]);
            assert!(store.next_undelivered(chat).unwrap().is_none());
            assert!(
                store
                    .take_bot_prompt(chat)
                    .unwrap()
                    .unwrap()
                    .body
                    .contains("Check the queue")
            );

            store.learn_conversation(chat, "conversation").unwrap();
            let next = wake_due(&mut store, 2 * due, &shown).unwrap();
            assert!(next.prompts.is_empty());
            assert_eq!(heard(&mut store, chat), 1);
        }
    }

    #[test]
    fn a_tidy_schedule_starts_a_tidy_for_a_bot_that_exists_and_pauses_for_one_that_is_gone() {
        let (_dir, mut store) = store();
        store.create_project("p1", "EC", "").unwrap();
        store
            .create_bot("b1", "p1", "Reviewer", "", None, None)
            .unwrap();
        let mut ids = Vec::new();
        for bot in ["b1", "gone"] {
            let new = NewSchedule {
                id: SessionId::new().to_string(),
                name: format!("Tidy {bot}"),
                prompt: "Tidy".into(),
                dir: std::env::temp_dir(),
                profile: None,
                timezone: "UTC".into(),
                cadence: Cadence::Every { minutes: 30 },
                target: ScheduleTarget::Tidy { bot: bot.into() },
                grace_minutes: DEFAULT_GRACE_MINUTES,
            };
            ids.push(new.id.clone());
            store.add_schedule(new).unwrap();
            store
                .set_schedule_enabled(ids.last().unwrap(), true, 0)
                .unwrap();
        }
        let settled = wake_due(&mut store, 30 * 60_000, &[]).unwrap();
        let outcome = |name: &str| {
            settled
                .runs
                .iter()
                .find(|(schedule, _)| schedule.name == name)
                .map(|(_, run)| run.outcome)
        };
        assert_eq!(outcome("Tidy b1"), Some(RunOutcome::Delivered));
        assert_eq!(outcome("Tidy gone"), Some(RunOutcome::Failed));
        let (_, gone) = store.schedule_named(&ids[1]).unwrap();
        assert!(!gone.enabled);
    }
}
