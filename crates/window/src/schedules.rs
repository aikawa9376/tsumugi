//! Schedules: the environment's in the issue sheet and a bot's in its own
//! sheet. Both list what each runs and when, how its last time ended and the
//! switch that allows it to run, and make new ones with the same form.
use dioxus::prelude::*;
use tsumugi_core::host::Link;
use tsumugi_model::{
    BotScheduleMode, Cadence, NewSchedule, Schedule, ScheduleTarget, SessionId, time,
};
use tsumugi_protocol::{Answer, Ask, BOT_SCHEDULE};

use crate::components::Button;

/// What the schedules a form makes are for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Owner {
    /// The local issues of this working directory.
    Directory(String),
    /// The bot of this id.
    Bot(String),
}

/// What is typed into the form.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Draft {
    id: String,
    name: String,
    prompt: String,
    trigger: String,
    at: String,
    days: String,
    zone: String,
    mode: BotScheduleMode,
}

impl Draft {
    fn new() -> Self {
        Self {
            id: SessionId::new().to_string(),
            name: String::new(),
            prompt: String::new(),
            trigger: "daily".to_owned(),
            at: "09:00".to_owned(),
            days: String::new(),
            zone: String::new(),
            mode: BotScheduleMode::default(),
        }
    }

    /// The draft for the schedule after this one, which keeps when it runs.
    fn next(self) -> Self {
        Self {
            id: SessionId::new().to_string(),
            name: String::new(),
            prompt: String::new(),
            ..self
        }
    }

    fn is_ready(&self, owner: &Owner) -> bool {
        let placed = match owner {
            Owner::Directory(dir) => !dir.trim().is_empty(),
            Owner::Bot(_) => true,
        };
        placed && !self.name.trim().is_empty() && !self.prompt.trim().is_empty()
    }

    fn schedule(&self, owner: &Owner) -> Result<NewSchedule, String> {
        // A bot schedule gets its location from the bot.
        let (dir, target) = match owner {
            Owner::Directory(dir) => (dir.clone(), ScheduleTarget::Queue),
            Owner::Bot(bot) => (
                String::new(),
                ScheduleTarget::Bot {
                    bot: bot.clone(),
                    mode: self.mode,
                },
            ),
        };
        Ok(NewSchedule {
            id: self.id.clone(),
            name: self.name.clone(),
            prompt: self.prompt.clone(),
            dir: dir.into(),
            profile: None,
            timezone: self.zone.trim().to_owned(),
            cadence: Cadence::compose(&self.trigger, &self.at, &self.days)?,
            target,
            grace_minutes: tsumugi_model::DEFAULT_GRACE_MINUTES,
        })
    }
}

/// Whether the work host of `link` takes schedules that address a bot.
pub(crate) fn addresses_bots(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= BOT_SCHEDULE)
}

/// The schedules that wake `bot` or queue a task for it, each with where it
/// does the work.
pub(crate) fn of_bot(schedules: &[Schedule], bot: &str) -> Vec<(Schedule, String)> {
    schedules
        .iter()
        .filter_map(|schedule| {
            let mode = schedule.target.bot_mode(bot)?;
            Some((schedule.clone(), mode_label(mode).to_owned()))
        })
        .collect()
}

fn mode_label(mode: BotScheduleMode) -> &'static str {
    match mode {
        BotScheduleMode::Chat => "Home Chat",
        BotScheduleMode::Task => "Project task",
    }
}

#[component]
pub(crate) fn Schedules(
    environment: tsumugi_model::EnvironmentId,
    schedules: Vec<Schedule>,
    dir: String,
) -> Element {
    let app = use_context::<crate::bridge::AppCtx>();
    let hosts = app.hosts.read();
    let projects = tsumugi_core::tree::listed_projects(hosts.work(&environment));
    let schedules: Vec<_> = schedules
        .into_iter()
        .map(|schedule| {
            let place = target_label(&schedule, projects);
            (schedule, place)
        })
        .collect();
    rsx! {
        section { class: "sheet-part",
            h3 { class: "sheet-heading", "Schedules" }
            p { class: "adding-note",
                "Schedules are saved paused. Make a bot's in the bot's own sheet, and a session's with `tsumugi schedule create --session`."
            }
            ScheduleEditor { environment: environment.clone(), schedules, owner: Owner::Directory(dir) }
        }
    }
}

/// The rows of `schedules`, each with where it does its work, and the form
/// that makes another for `owner`. In a bot's sheet the form opens on demand.
#[component]
pub(crate) fn ScheduleEditor(
    environment: tsumugi_model::EnvironmentId,
    schedules: Vec<(Schedule, String)>,
    owner: Owner,
) -> Element {
    let app = use_context::<crate::bridge::AppCtx>();
    let folds = matches!(owner, Owner::Bot(_));
    let mut open = use_signal(|| !folds);
    let mut draft = use_signal(Draft::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mutate = EventHandler::new(move |(ask, created): (Ask, bool)| {
        if busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        let answer = app.ask_in(&environment, ask);
        spawn(async move {
            match answer.await {
                Answer::Done => {
                    if created {
                        let next = draft.peek().clone().next();
                        draft.set(next);
                        open.set(!folds);
                    }
                }
                Answer::Failed { text } | Answer::Unconfirmed { text } => error.set(Some(text)),
                _ => error.set(Some(
                    "The work host did not confirm the schedule change".into(),
                )),
            }
            busy.set(false);
        });
    });
    let now = time::now_ms();
    rsx! {
        div { class: "local-issues-list",
            if schedules.is_empty() { p { class: "adding-note", "No schedules yet." } }
            for (schedule , place) in schedules {
                ScheduleRow { key: "{schedule.id}", place, schedule, now, busy: busy(), mutate }
            }
        }
        if open() {
            ScheduleForm { owner, draft, busy: busy(), error,
                oncancel: folds.then(|| EventHandler::new(move |()| {
                    error.set(None);
                    open.set(false);
                })),
                onsave: move |new| mutate.call((Ask::SaveSchedule(new), true)),
            }
        } else {
            if let Some(text) = error() { p { class: "adding-error", role: "alert", "{text}" } }
            div { class: "form-actions",
                Button { disabled: busy(), onclick: move |_| { error.set(None); open.set(true); }, "New schedule…" }
            }
        }
    }
}

#[component]
fn ScheduleForm(
    owner: Owner,
    draft: Signal<Draft>,
    busy: bool,
    error: Signal<Option<String>>,
    oncancel: Option<EventHandler<()>>,
    onsave: EventHandler<NewSchedule>,
) -> Element {
    // The issue sheet can stay open below a bot's: their fields differ in id.
    let prefix = match owner {
        Owner::Directory(_) => "schedule",
        Owner::Bot(_) => "bot-schedule",
    };
    let field_key = move |event: Event<KeyboardData>| {
        if event.key() != Key::Escape {
            event.stop_propagation();
        }
    };
    let typed = draft();
    let ready = typed.is_ready(&owner);
    rsx! {
        div { class: "form", onkeydown: field_key,
            label { r#for: "{prefix}-name", "Schedule name" }
            input { id: "{prefix}-name", class: "form-field", value: "{typed.name}", disabled: busy,
                oninput: move |e| draft.write().name = e.value() }
            label { r#for: "{prefix}-prompt", "Prompt" }
            textarea { id: "{prefix}-prompt", class: "form-field", value: "{typed.prompt}", disabled: busy,
                rows: 3, oninput: move |e| draft.write().prompt = e.value() }
            if matches!(owner, Owner::Bot(_)) {
                label { r#for: "{prefix}-mode", "Runs as" }
                select { id: "{prefix}-mode", class: "form-field", value: "{typed.mode.word()}", disabled: busy,
                    onchange: move |e| {
                        let chosen = e.value();
                        if let Some(mode) = MODES.into_iter().find(|mode| mode.word() == chosen) {
                            draft.write().mode = mode;
                        }
                    },
                    for mode in MODES {
                        option { key: "{mode.word()}", value: "{mode.word()}", selected: typed.mode == mode, "{mode_label(mode)}" }
                    }
                }
            }
            div { class: "schedule-when",
                select { class: "form-field", aria_label: "Trigger", value: "{typed.trigger}", disabled: busy,
                    onchange: move |e| draft.write().trigger = e.value(),
                    for word in ["hourly", "daily", "weekdays", "weekly"] {
                        option { value: word, selected: typed.trigger == word, "{word}" }
                    }
                }
                input { class: "form-field", aria_label: "Time (HH:MM; minutes only when hourly)", placeholder: "09:00",
                    value: "{typed.at}", disabled: busy, oninput: move |e| draft.write().at = e.value() }
                if typed.trigger == "weekly" {
                    input { class: "form-field", aria_label: "Days", placeholder: "mon,thu",
                        value: "{typed.days}", disabled: busy, oninput: move |e| draft.write().days = e.value() }
                }
                input { class: "form-field", aria_label: "Time zone", placeholder: "this machine's zone",
                    value: "{typed.zone}", disabled: busy, oninput: move |e| draft.write().zone = e.value() }
            }
            if let Some(text) = error() { p { class: "adding-error", role: "alert", "{text}" } }
            div { class: "form-actions",
                if let Some(cancel) = oncancel {
                    Button { disabled: busy, onclick: move |_| cancel.call(()), "Cancel" }
                }
                Button { kind: "primary", disabled: busy || !ready,
                    onclick: move |_| match draft.peek().schedule(&owner) {
                        Ok(new) => onsave.call(new),
                        Err(text) => error.set(Some(text)),
                    },
                    if busy { "Saving…" } else { "Save schedule" }
                }
            }
        }
    }
}

const MODES: [BotScheduleMode; 2] = [BotScheduleMode::Chat, BotScheduleMode::Task];

#[component]
fn ScheduleRow(
    schedule: Schedule,
    place: String,
    now: u64,
    busy: bool,
    mutate: EventHandler<(Ask, bool)>,
) -> Element {
    let (state, tone) = state(&schedule);
    let (toggle_id, run_id, delete_id) = (
        schedule.id.clone(),
        schedule.id.clone(),
        schedule.id.clone(),
    );
    let enable = !schedule.enabled;
    rsx! {
        div { class: "local-issue schedule",
            div { class: "schedule-head",
                span { class: "local-issue-title", "{schedule.name}" }
                span { class: "local-issue-state {tone}", "{state}" }
            }
            div { class: "local-issue-directory",
                "{schedule.cadence.describe()} · {schedule.timezone} · {place}"
            }
            {timing(&schedule, now)}
            div { class: "form-actions",
                Button { kind: "compact", disabled: busy,
                    title: if enable { "Allow the times from now on" } else { "Pause; times that pass are not run" },
                    onclick: move |_| mutate.call((Ask::SetScheduleEnabled { id: toggle_id.clone(), enabled: enable }, false)),
                    if enable { "Enable" } else { "Pause" }
                }
                Button { kind: "compact", disabled: busy, onclick: move |_| mutate.call((Ask::RunSchedule { id: run_id.clone() }, false)), "Run now" }
                Button { kind: "danger compact", disabled: busy,
                    onclick: move |_| mutate.call((Ask::DeleteSchedule { id: delete_id.clone() }, false)), "Delete schedule" }
            }
        }
    }
}

fn target_label(schedule: &Schedule, projects: &[tsumugi_model::project::Project]) -> String {
    match &schedule.target {
        ScheduleTarget::Queue => schedule.dir.display().to_string(),
        ScheduleTarget::Session { code } => format!("wakes session {code}"),
        ScheduleTarget::Tidy { .. } => "tidies a bot's memory".to_owned(),
        ScheduleTarget::Bot { bot, mode } => {
            let name = projects
                .iter()
                .flat_map(|project| &project.bots)
                .find(|found| found.id == *bot)
                .map_or(bot.as_str(), |found| &found.name);
            format!("bot {name} ({})", mode.word())
        }
    }
}

/// A schedule's state: its word and the class it is drawn in.
fn state(schedule: &Schedule) -> (&'static str, &'static str) {
    let (word, tone) = tsumugi_core::tone::schedule(schedule.enabled);
    (word, tone.class())
}

fn timing(schedule: &Schedule, now: u64) -> Element {
    let next = schedule
        .next_ms
        .map(|ms| time::until(ms.saturating_sub(now)));
    let last = schedule.last.as_ref().map(|run| {
        (
            time::ago(now.saturating_sub(run.due_ms)),
            run.outcome.word().replace('_', " "),
            tsumugi_core::tone::run_outcome(run.outcome).class(),
            run.note
                .as_ref()
                .map(|n| format!(" · {n}"))
                .unwrap_or_default(),
        )
    });
    let held = schedule.held_ms.map(|ms| time::ago(now.saturating_sub(ms)));
    rsx! {
        if let Some(next) = next { div { class: "schedule-next", "Next {next}" } }
        if let Some((ago, outcome, tone, note)) = last {
            div { class: "schedule-last", "Last {ago} · "
                span { class: "tone-text {tone}", "{outcome}" }
                "{note}"
            }
        }
        if let Some(held) = held { div { class: "schedule-last", "Tick held since {held}" } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Draft {
        Draft {
            name: "Triage".into(),
            prompt: "Look at the open reviews".into(),
            ..Draft::new()
        }
    }

    fn kept(id: &str, target: ScheduleTarget) -> Schedule {
        Schedule {
            id: id.into(),
            number: 1,
            name: id.into(),
            prompt: String::new(),
            dir: "/r".into(),
            profile: None,
            timezone: "UTC".into(),
            cadence: Cadence::Daily { hour: 9, minute: 0 },
            target,
            enabled: false,
            grace_minutes: 0,
            next_ms: None,
            last: None,
            held_ms: None,
        }
    }

    #[test]
    fn the_form_makes_a_schedule_for_the_bot_in_its_home_chat_or_as_a_project_task() {
        let owner = Owner::Bot("b".into());
        assert!(draft().is_ready(&owner));
        for mode in MODES {
            let new = Draft { mode, ..draft() }.schedule(&owner).unwrap();
            assert_eq!(
                new.target,
                ScheduleTarget::Bot {
                    bot: "b".into(),
                    mode
                }
            );
            assert!(new.dir.as_os_str().is_empty(), "the bot has the location");
            assert_eq!(tsumugi_model::refuse_schedule(&new), None);
        }
    }

    #[test]
    fn the_form_of_the_issue_sheet_queues_in_its_directory_whatever_the_mode() {
        let owner = Owner::Directory("/r".into());
        let new = Draft {
            mode: BotScheduleMode::Task,
            ..draft()
        }
        .schedule(&owner)
        .unwrap();
        assert_eq!(new.target, ScheduleTarget::Queue);
        assert_eq!(new.dir, std::path::Path::new("/r"));
        assert!(!draft().is_ready(&Owner::Directory(" ".into())));
    }

    #[test]
    fn a_time_or_day_that_cannot_be_read_makes_no_schedule_in_either_sheet() {
        for owner in [Owner::Directory("/r".into()), Owner::Bot("b".into())] {
            let at = Draft {
                at: "9 o'clock".into(),
                ..draft()
            };
            assert!(at.schedule(&owner).is_err());
            let days = Draft {
                trigger: "weekly".into(),
                days: "someday".into(),
                ..draft()
            };
            assert!(days.schedule(&owner).is_err());
        }
    }

    #[test]
    fn a_bots_sheet_lists_only_the_schedules_that_give_that_bot_work() {
        let bot = |bot: &str, mode| ScheduleTarget::Bot {
            bot: bot.into(),
            mode,
        };
        let all = [
            kept("queue", ScheduleTarget::Queue),
            kept("chat", bot("b", BotScheduleMode::Chat)),
            kept("other", bot("c", BotScheduleMode::Chat)),
            kept("tidy", ScheduleTarget::Tidy { bot: "b".into() }),
            kept("task", bot("b", BotScheduleMode::Task)),
        ];
        let listed: Vec<_> = of_bot(&all, "b")
            .into_iter()
            .map(|(schedule, place)| (schedule.id, place))
            .collect();
        assert_eq!(
            listed,
            [
                ("chat".to_owned(), "Home Chat".to_owned()),
                ("task".to_owned(), "Project task".to_owned())
            ]
        );
    }

    #[test]
    fn the_next_draft_is_another_schedule_that_keeps_when_it_runs() {
        let first = Draft {
            at: "18:30".into(),
            ..draft()
        };
        let next = first.clone().next();
        assert_ne!(next.id, first.id);
        assert_eq!((next.name.as_str(), next.prompt.as_str()), ("", ""));
        assert_eq!(next.at, "18:30");
    }

    #[test]
    fn bot_schedules_are_offered_only_where_the_work_host_reads_their_target() {
        let ready = |version| Link::Ready { version };
        assert!(addresses_bots(Some(&ready(BOT_SCHEDULE))));
        assert!(!addresses_bots(Some(&ready(
            tsumugi_protocol::REVIEW_MOBILE
        ))));
        assert!(!addresses_bots(None));
    }
}
