//! Schedules: the environment's in the issue sheet and a bot's in its own
//! sheet. Both list what each runs and when, how its last time ended and the
//! switch that allows it to run, and make new ones with the same form.
use dioxus::prelude::*;
use tsumugi_core::host::Link;
use tsumugi_core::schedules::{Draft, MODES, TRIGGERS, mode_label};
pub(crate) use tsumugi_core::schedules::{Owner, of_bot};
use tsumugi_model::{NewSchedule, Schedule, ScheduleTarget, time};
use tsumugi_protocol::{Answer, Ask, BOT_SCHEDULE};

use crate::components::{Button, ConfirmInline};

/// What an interval schedule takes, as [`Draft::schedule`] holds it to.
const INTERVAL_RANGE: &str = "5 minutes to 24 hours";

/// Whether the work host of `link` takes schedules that address a bot.
pub(crate) fn addresses_bots(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= BOT_SCHEDULE)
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
                "Schedules are saved paused. Choose the directory queue or a running session. Make bot schedules in the bot's sheet."
            }
            ScheduleEditor { environment: environment.clone(), schedules, owner: Owner::Directory(dir) }
        }
    }
}

fn destinations(tree: &tsumugi_model::Tree) -> Vec<(String, String)> {
    tree.sessions()
        .filter(|(_, session)| session.rest.is_none())
        .filter_map(|(_, session)| Some((session.code.as_ref()?.to_string(), session.name.clone())))
        .collect()
}

/// What the listed schedules have under way, apart from the form's.
#[derive(Debug, Default)]
struct Rows {
    /// The schedule whose deletion is being asked about.
    asking: Option<String>,
    changing: bool,
    /// The schedule whose change failed, and why.
    failed: Option<(String, String)>,
}

impl Rows {
    fn ask_delete(&mut self, id: String) {
        self.failed = None;
        self.asking = Some(id);
    }

    fn keep(&mut self) {
        self.asking = None;
    }

    /// Whether a change may be sent: one at a time.
    fn start(&mut self) -> bool {
        if self.changing {
            return false;
        }
        self.changing = true;
        self.failed = None;
        true
    }

    fn finish(&mut self, id: String, failed: Option<String>) {
        self.changing = false;
        if self.asking.as_ref() == Some(&id) {
            self.asking = None;
        }
        self.failed = failed.map(|text| (id, text));
    }
}

/// Why `answer` says a change was not made.
fn refusal(answer: Answer) -> Option<String> {
    match answer {
        Answer::Done => None,
        Answer::Failed { text } | Answer::Unconfirmed { text } => Some(text),
        _ => Some("The work host did not confirm the schedule change".into()),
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
    let sessions: Vec<_> = if folds {
        Vec::new()
    } else {
        let hosts = app.hosts.read();
        destinations(tsumugi_core::tree::listed(hosts.work(&environment)))
    };
    let mut open = use_signal(|| !folds);
    let mut draft = use_signal(Draft::default);
    let mut saving = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut rows = use_signal(Rows::default);
    let save = {
        let environment = environment.clone();
        EventHandler::new(move |new: NewSchedule| {
            if saving() {
                return;
            }
            saving.set(true);
            error.set(None);
            let answer = app.ask_in(&environment, Ask::SaveSchedule(new));
            spawn(async move {
                match refusal(answer.await) {
                    None => {
                        let next = draft.peek().clone().next();
                        draft.set(next);
                        open.set(!folds);
                    }
                    text => error.set(text),
                }
                saving.set(false);
            });
        })
    };
    let picture_environment = environment.clone();
    let change = EventHandler::new(move |(id, ask): (String, Ask)| {
        if !rows.write().start() {
            return;
        }
        let answer = app.ask_in(&environment, ask);
        spawn(async move {
            let failed = refusal(answer.await);
            rows.write().finish(id, failed);
        });
    });
    rsx! {
        EditorBody {
            environment: picture_environment,
            schedules, owner, sessions, open, draft, saving: saving(), error, rows,
            onsave: save,
            onchange: change,
        }
    }
}

#[component]
fn EditorBody(
    environment: tsumugi_model::EnvironmentId,
    schedules: Vec<(Schedule, String)>,
    owner: Owner,
    sessions: Vec<(String, String)>,
    mut open: Signal<bool>,
    draft: Signal<Draft>,
    saving: bool,
    mut error: Signal<Option<String>>,
    rows: Signal<Rows>,
    onsave: EventHandler<NewSchedule>,
    onchange: EventHandler<(String, Ask)>,
) -> Element {
    let folds = matches!(owner, Owner::Bot(_));
    let now = time::now_ms();
    rsx! {
        div { class: "local-issues-list",
            if schedules.is_empty() { p { class: "adding-note", "No schedules yet." } }
            for (schedule , place) in schedules {
                ScheduleRow { key: "{schedule.id}", environment: environment.clone(), place, schedule, now, rows, onchange }
            }
        }
        if open() {
            ScheduleForm { owner, sessions, draft, busy: saving, error,
                oncancel: folds.then(|| EventHandler::new(move |()| {
                    error.set(None);
                    open.set(false);
                })),
                onsave,
            }
        } else {
            div { class: "form-actions",
                Button { disabled: saving, onclick: move |_| { error.set(None); open.set(true); }, "New schedule…" }
            }
        }
    }
}

#[component]
fn ScheduleForm(
    owner: Owner,
    sessions: Vec<(String, String)>,
    draft: Signal<Draft>,
    busy: bool,
    error: Signal<Option<String>>,
    oncancel: Option<EventHandler<()>>,
    onsave: EventHandler<NewSchedule>,
) -> Element {
    let mut selected_code = use_signal(String::new);
    let selected = selected_code();
    let running = sessions.iter().any(|(code, _)| code == &selected);
    let owner = if matches!(owner, Owner::Directory(_)) && !selected.is_empty() {
        Owner::Session {
            code: selected.clone(),
            running,
        }
    } else {
        owner
    };
    // The issue sheet can stay open below a bot's: their fields differ in id.
    let prefix = match owner {
        Owner::Directory(_) | Owner::Session { .. } => "schedule",
        Owner::Bot(_) => "bot-schedule",
    };
    let field_key = move |event: Event<KeyboardData>| {
        if event.key() != Key::Escape {
            event.stop_propagation();
        }
    };
    let typed = draft();
    let save = if busy { "Saving…" } else { "Save schedule" };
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
            } else {
                label { r#for: "{prefix}-target", "Runs in" }
                select { id: "{prefix}-target", class: "form-field", value: "{selected}", disabled: busy,
                    onchange: move |e| {
                        selected_code.set(e.value());
                        error.set(None);
                    },
                    option { value: "", selected: selected.is_empty(), "Directory queue" }
                    if !selected.is_empty() && !running {
                        option { value: "{selected}", selected: true, disabled: true, "{selected} (no longer running)" }
                    }
                    for (code, name) in sessions {
                        option { key: "{code}", value: "{code}", selected: selected == code, "{name} ({code})" }
                    }
                }
            }
            div { class: "schedule-when",
                select { class: "form-field", aria_label: "Trigger", value: "{typed.trigger}", disabled: busy,
                    onchange: move |e| draft.write().trigger = e.value(),
                    for word in TRIGGERS {
                        option { value: word, selected: typed.trigger == word, "{word}" }
                    }
                }
                if typed.trigger == "every" {
                    input { class: "form-field", aria_label: "Interval in minutes or hours", placeholder: "30, 30m or 2h",
                        value: "{typed.every}", disabled: busy, oninput: move |e| draft.write().every = e.value() }
                } else {
                    input { class: "form-field", aria_label: "Time (HH:MM; minutes only when hourly)", placeholder: "09:00",
                        value: "{typed.at}", disabled: busy, oninput: move |e| draft.write().at = e.value() }
                    if typed.trigger == "weekly" {
                        input { class: "form-field", aria_label: "Days", placeholder: "mon,thu",
                            value: "{typed.days}", disabled: busy, oninput: move |e| draft.write().days = e.value() }
                    }
                    input { class: "form-field", aria_label: "Time zone", placeholder: "this machine's zone",
                        value: "{typed.zone}", disabled: busy, oninput: move |e| draft.write().zone = e.value() }
                }
            }
            if typed.trigger == "every" { p { class: "adding-note", "{INTERVAL_RANGE}" } }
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
                    "{save}"
                }
            }
        }
    }
}

#[component]
fn ScheduleRow(
    environment: tsumugi_model::EnvironmentId,
    schedule: Schedule,
    place: String,
    now: u64,
    mut rows: Signal<Rows>,
    onchange: EventHandler<(String, Ask)>,
) -> Element {
    let (state, tone) = state(&schedule);
    let (toggle_id, run_id, ask_id, delete_id) = (
        schedule.id.clone(),
        schedule.id.clone(),
        schedule.id.clone(),
        schedule.id.clone(),
    );
    let enable = !schedule.enabled;
    let (busy, asking, failed) = {
        let rows = rows.read();
        (
            rows.changing,
            rows.asking.as_ref() == Some(&schedule.id),
            rows.failed
                .as_ref()
                .filter(|(id, _)| *id == schedule.id)
                .map(|(_, text)| text.clone()),
        )
    };
    rsx! {
        div { class: "local-issue schedule",
            div { class: "schedule-head",
                if let ScheduleTarget::Bot { bot, .. } = &schedule.target {
                    SchedulePicture { environment: environment.clone(), id: bot.clone() }
                }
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
                    onclick: move |_| onchange.call((toggle_id.clone(), Ask::SetScheduleEnabled { id: toggle_id.clone(), enabled: enable })),
                    if enable { "Enable" } else { "Pause" }
                }
                Button { kind: "compact", disabled: busy,
                    onclick: move |_| onchange.call((run_id.clone(), Ask::RunSchedule { id: run_id.clone() })), "Run now" }
                Button { kind: "danger compact", disabled: busy,
                    onclick: move |_| rows.write().ask_delete(ask_id.clone()), "Delete schedule" }
            }
            if let Some(text) = failed { p { class: "adding-error", role: "alert", "{text}" } }
            if asking {
                ConfirmInline {
                    question: "Delete {schedule.name}?",
                    confirm: "Delete",
                    keep: "Cancel",
                    busy,
                    onconfirm: move |()| onchange.call((delete_id.clone(), Ask::DeleteSchedule { id: delete_id.clone() })),
                    onkeep: move |()| rows.write().keep(),
                    p { class: "settings-agent-note",
                        "Its times are no longer run. Issues it already queued are left alone."
                    }
                }
            }
        }
    }
}

#[component]
fn SchedulePicture(environment: tsumugi_model::EnvironmentId, id: String) -> Element {
    let app = use_context::<crate::bridge::AppCtx>();
    let hosts = app.hosts.read();
    let bot = tsumugi_core::tree::listed_projects(hosts.work(&environment))
        .iter()
        .flat_map(|p| &p.bots)
        .find(|b| b.id == id);
    match bot {
        Some(bot) => crate::bot_picture::picture(&environment, bot, crate::bot_picture::ROW),
        None => rsx! {},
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

    #[test]
    fn only_running_sessions_with_codes_are_destinations() {
        use tsumugi_model::testing::{session, tree};
        let listed = tree()
            .session(session("Supervisor").cwd("/r").code("k7f3"))
            .session(session("Old").cwd("/r"))
            .session(
                session("Stopped")
                    .cwd("/r")
                    .code("f9vu")
                    .rest(tsumugi_model::Rest::Exited),
            )
            .build();
        assert_eq!(
            destinations(&listed),
            vec![("k7f3".into(), "Supervisor".into())]
        );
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

    #[derive(Clone, PartialEq, Props)]
    struct Shown {
        trigger: &'static str,
        asking: Option<&'static str>,
        changing: bool,
        failed: Option<(&'static str, &'static str)>,
    }

    const RESTING: Shown = Shown {
        trigger: "daily",
        asking: None,
        changing: false,
        failed: None,
    };

    fn listed(id: &str, name: &str) -> (Schedule, String) {
        let schedule = Schedule {
            id: id.into(),
            number: 1,
            name: name.into(),
            prompt: String::new(),
            dir: "/r".into(),
            profile: None,
            timezone: "UTC".into(),
            cadence: tsumugi_model::Cadence::Daily { hour: 9, minute: 0 },
            target: ScheduleTarget::Queue,
            enabled: false,
            grace_minutes: 0,
            next_ms: None,
            last: None,
            held_ms: None,
        };
        (schedule, "/r".into())
    }

    fn frame(shown: Shown) -> Element {
        let open = use_signal(|| true);
        let draft = use_signal(|| Draft {
            trigger: shown.trigger.into(),
            ..Draft::default()
        });
        let error = use_signal(|| None);
        let rows = use_signal(|| Rows {
            asking: shown.asking.map(str::to_owned),
            changing: shown.changing,
            failed: shown.failed.map(|(id, text)| (id.into(), text.into())),
        });
        rsx! {
            EditorBody {
                environment: tsumugi_model::EnvironmentId::new("test"),
                schedules: vec![listed("s1", "Triage"), listed("s2", "Sweep")],
                owner: Owner::Directory("/r".into()),
                sessions: Vec::new(),
                open, draft, saving: false, error, rows,
                onsave: |_| {},
                onchange: |_| {},
            }
        }
    }

    /// The text the editor draws that its template does not fix.
    fn drawn(shown: Shown) -> String {
        let mut dom = VirtualDom::new_with_props(frame, shown);
        let mut edits = dioxus::core::Mutations::default();
        dom.rebuild(&mut edits);
        format!("{:?}", edits.edits)
    }

    #[test]
    fn deleting_a_schedule_asks_first_and_only_one_row_asks_at_a_time() {
        let mut rows = Rows::default();
        rows.ask_delete("s1".into());
        assert!(!rows.changing, "nothing is sent yet");
        rows.ask_delete("s2".into());
        assert_eq!(rows.asking.as_deref(), Some("s2"));
        rows.keep();
        assert_eq!(rows.asking, None);

        assert!(!drawn(RESTING).contains("Delete Triage?"));
        let asked = drawn(Shown {
            asking: Some("s1"),
            ..RESTING
        });
        assert!(asked.contains("Delete Triage?"), "{asked}");
        assert!(!asked.contains("Delete Sweep?"), "{asked}");
    }

    #[test]
    fn a_rows_change_under_way_leaves_the_forms_button_as_it_was() {
        let mut rows = Rows::default();
        assert!(rows.start());
        assert!(!rows.start(), "one change at a time");
        let drawn = drawn(Shown {
            changing: true,
            ..RESTING
        });
        assert!(drawn.contains("Save schedule"), "{drawn}");
        assert!(!drawn.contains("Saving…"), "{drawn}");
    }

    #[test]
    fn a_rows_failure_is_told_on_the_row_and_not_by_the_form() {
        let mut rows = Rows::default();
        rows.ask_delete("s1".into());
        assert!(rows.start());
        rows.finish("s1".into(), Some("no such schedule".into()));
        assert!(!rows.changing);
        assert_eq!(rows.asking, None);
        assert_eq!(rows.failed, Some(("s1".into(), "no such schedule".into())));

        let drawn = drawn(Shown {
            failed: Some(("s1", "no such schedule")),
            ..RESTING
        });
        assert_eq!(drawn.matches("no such schedule").count(), 1, "{drawn}");
    }

    #[test]
    fn the_interval_field_says_the_range_it_takes() {
        assert!(!drawn(RESTING).contains(INTERVAL_RANGE));
        let every = drawn(Shown {
            trigger: "every",
            ..RESTING
        });
        assert!(every.contains(INTERVAL_RANGE), "{every}");
    }
}
