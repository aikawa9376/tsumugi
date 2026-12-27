use dioxus::prelude::*;
use tsumugi_core::catch_up::{Connection, Destination, Listing, Status, event_destination};
use tsumugi_core::msg::Msg;
use tsumugi_model::catch_up::{Event as ActivityEvent, EventKind, PullFreshness, QuestionKind};
use tsumugi_model::time::{ago, now_ms};

use crate::bridge::AppCtx;
use crate::components::{Button, Dialog, ListRow};
use crate::icons::Icon;

#[component]
pub(super) fn CatchUp(list: Listing) -> Element {
    let app = use_context::<AppCtx>();
    let environment = list.environment.clone();
    let view = list.view;
    use_future(move || {
        let mut link = app
            .exact_link(&environment)
            .map(|link| link.watch_connection());
        async move {
            if let Some(link) = &mut link {
                loop {
                    let (epoch, support) = *link.borrow_and_update();
                    app.dispatch(Msg::CatchUpConnection {
                        view,
                        connection: support.map(|supported| Connection { epoch, supported }),
                    });
                    if link.changed().await.is_err() {
                        break;
                    }
                }
            }
            app.dispatch(Msg::CatchUpConnection {
                view,
                connection: None,
            });
        }
    });
    use_effect(move || {
        let _ = app.picker.read();
        let _ = app.hosts.read();
        document::eval(
            "document.querySelectorAll('.catch-up time[data-ms]').forEach(t => {
                const at = new Date(Number(t.dataset.ms));
                if (!isNaN(at)) t.textContent = at.toLocaleString();
            });",
        );
    });
    let hosts = app.hosts.read();
    let work = hosts.work(&list.environment);
    let machine = hosts.name(&list.environment);
    let remotes = app.remotes.read();
    let remote = remotes.get(&list.environment);
    let address = remote
        .filter(|remote| remote.host != machine)
        .map(|remote| remote.host.clone());
    let confirmation = list
        .confirmation()
        .filter(|_| remote.is_none_or(|remote| remote.writable));
    let groups = list.groups(work);
    let mut counts = [0; 7];
    let previous: usize = groups
        .iter()
        .map(|group| group.previous_replies.len())
        .sum();
    let reports: usize = groups.iter().map(|group| group.reports.len()).sum();
    let lessons: usize = groups.iter().map(|group| group.lessons.len()).sum();
    for group in &groups {
        counts[0] += group.questions.len();
        for event in &group.events {
            let category = match event.kind {
                EventKind::IssueCreated
                    if event.issue.as_ref().is_some_and(|issue| issue.project_task) =>
                {
                    2
                }
                EventKind::IssueCreated => 1,
                EventKind::TaskCompleted => 3,
                EventKind::TaskFailed => 4,
                EventKind::SessionFailed => 5,
                EventKind::PullReady => 6,
            };
            counts[category] += 1;
        }
    }
    let [questions, issues, tasks, completed, failed, sessions, pulls] = counts;
    let status = match &list.status {
        Status::Initial => "Waiting for a connection",
        Status::Loading => "Loading Catch Up…",
        Status::Unsupported => "This work machine does not support Catch Up",
        Status::Stale => "Snapshot is stale. Refresh to review current activity.",
        Status::Failed(error) => error,
        Status::Acknowledging(_) => "Confirming acknowledgment…",
        Status::Acknowledged { more: true } => {
            "Acknowledged. Newer activity is pending. Refresh to review it."
        }
        Status::Acknowledged { more: false } => "Activity acknowledged",
        Status::Ready
            if groups.is_empty()
                && list
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.lost_through.is_none()) =>
        {
            "No current questions or activity in this period"
        }
        Status::Ready => "",
    };
    let mut at = 0;
    rsx! {
        Dialog { kind: "picker-dialog catch-up", icon: Icon::Bell, title: "Catch Up",
            onclose: move |_| app.dispatch(Msg::PickerClose),
            div { class: "catch-up-body", tabindex: "0",
                onmounted: move |event: MountedEvent| async move { let _ = event.data().set_focus(true).await; },
                onkeydown: move |event: Event<KeyboardData>| {
                    if let Some(key) = crate::keys::of_field(&event) {
                        event.prevent_default();
                        event.stop_propagation();
                        if key.ctrl && !key.alt && !key.meta && key.key == "a" {
                            if let Some(shown) = confirmation {
                                app.dispatch(Msg::CatchUpAcknowledge(shown));
                            }
                        } else {
                            app.dispatch(Msg::PickerKey(key));
                        }
                    }
                },
                div { class: "catch-up-summary", role: "status",
                    crate::pull_comments::FailedChecks { environment:list.environment.clone() }
                    div { strong { "{machine}" }
                        if let Some(address) = address { " · {address}" }
                        if list.connection.is_none() { " · Offline" }
                    }
                    if let Some(last) = list.last_fetch_ms {
                        div { "Last fetched " When { at: last } }
                    }
                    if !status.is_empty() {
                        div { class: if matches!(list.status, Status::Failed(_)) { "catch-up-error" } else { "" }, "{status}" }
                    }
                    if let Some(snapshot) = &list.snapshot {
                        div {
                            if snapshot.checkpoint == 0 { "Coverage began " When { at: snapshot.coverage_started_at_ms } }
                            else if let Some(start) = snapshot.acknowledged_at_ms { "Since last confirmation " When { at: start } }
                            else { "Since confirmation #{snapshot.checkpoint} (time unavailable)" }
                            if let Some(end) = snapshot.snapshot_at_ms.or(list.last_fetch_ms) {
                                " through " When { at: end }
                            }
                        }
                        if let Some(lost) = snapshot.lost_through {
                            div { "Missing activity #{snapshot.checkpoint + 1}–#{lost.sequence} through " When { at: lost.at_ms } }
                        }
                        div { "{questions} questions · {lessons} lessons · {reports} reports · {previous} previous replies · {issues} new issues · {tasks} new tasks · {completed} completed tasks · {failed} failed tasks · {sessions} failed sessions · {pulls} pulls ready" }
                    }
                }
                div { class: "list-rows",
                    for group in groups {
                        {
                            let project = group.project.as_ref().map_or("Other work", |project| project.name.as_str());
                            let key = group.project.as_ref().map_or("", |project| project.id.as_str());
                            rsx! {
                                section { key: "{key}",
                                    h3 { "{project}" }
                                    for question in group.questions {
                                        {
                                            let row = at;
                                            at += 1;
                                            let reason = match question.kind {
                                                QuestionKind::Dialog { wait } => wait.to_string(),
                                                QuestionKind::Reply => "Awaiting a reply".into(),
                                            };
                                            let name = question.name;
                                            let id = question.session;
                                            rsx! { ListRow { key: "question-{id}", selected: row == list.list.cursor,
                                                onclick: move |_| app.dispatch(Msg::CatchUpOpenDestination(Destination::Question(id.clone()))),
                                                span { class: "list-row-name", "{name}" }
                                                span { class: "list-row-meta", "{reason}" }
                                            } }
                                        }
                                    }
                                    for lesson in group.lessons {
                                        {
                                            let row = at;
                                            at += 1;
                                            rsx! { LessonRow { key: "lesson-{lesson.id}", lesson, environment: list.environment.clone(), selected: row == list.list.cursor } }
                                        }
                                    }
                                    for report in group.reports {
                                        {
                                            let row = at;
                                            at += 1;
                                            let said = report.bot.as_ref().map_or_else(|| "Report".to_owned(), |bot| format!("Report · {bot}"));
                                            rsx! { ListRow { key: "report-{report.id}", selected: row == list.list.cursor,
                                                onclick: {
                                                    let report = report.clone();
                                                    move |_| app.dispatch(Msg::CatchUpOpenDestination(Destination::Report(Box::new(report.clone()))))
                                                },
                                                span { class: "list-row-name",
                                                    "{report.title}"
                                                    span { class: "catch-up-detail", "{said} · " When { at: report.at_ms } }
                                                }
                                            } }
                                        }
                                    }
                                    for reply in group.previous_replies {
                                        {
                                            let row = at;
                                            at += 1;
                                            let target = Destination::Previous(reply.code.clone(), Box::new(reply.past.clone()));
                                            let expanded = list.expanded.as_ref() == Some(&reply.code);
                                            rsx! {
                                                crate::details::PreviousRow {
                                                    key: "previous-{reply.code}",
                                                    reply: reply.clone(),
                                                    expanded, selected: row == list.list.cursor, named: true,
                                                    onclick: move |_| app.dispatch(Msg::CatchUpOpenDestination(target.clone())),
                                                }
                                            }
                                        }
                                    }
                                    for event in group.events {
                                        {
                                            let target = event_destination(&event, work);
                                            let selected = target.is_some() && at == list.list.cursor;
                                            at += usize::from(target.is_some());
                                            rsx! { Activity { key: "{event.sequence}", event, target, selected } }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "dialog-actions",
                    Button { disabled: !list.can_refresh(), onclick: move |_| app.dispatch(Msg::CatchUpRefresh),
                        if matches!(list.status, Status::Failed(_)) { "Retry refresh" } else { "Refresh" }
                    }
                    Button { kind: "primary", disabled: confirmation.is_none(),
                        onclick: move |_| {
                            if let Some(shown) = confirmation {
                                app.dispatch(Msg::CatchUpAcknowledge(shown));
                            }
                        },
                        "Acknowledge all projects"
                    }
                }
                super::PickerKeys {}
            }
        }
    }
}

/// A lesson candidate: saved where it was recommended or dismissed from its
/// row, and opened to be reworded.
#[component]
fn LessonRow(
    lesson: tsumugi_model::Lesson,
    environment: tsumugi_model::EnvironmentId,
    selected: bool,
) -> Element {
    let app = use_context::<AppCtx>();
    let mut busy = use_signal(|| false);
    let place = crate::lesson_sheet::places(&lesson)
        .into_iter()
        .find(|(place, _)| *place == lesson.destination)
        .map_or_else(|| lesson.destination.label().to_owned(), |(_, label)| label);
    let settle = {
        let (environment, lesson) = (environment.clone(), lesson.clone());
        move |save: bool| {
            let (environment, lesson) = (environment.clone(), lesson.clone());
            busy.set(true);
            spawn(async move {
                let written = save.then(|| {
                    (
                        lesson.title.clone(),
                        lesson.lesson.clone(),
                        lesson.destination,
                    )
                });
                if let Err(why) =
                    crate::lesson_sheet::settle(app, environment, &lesson, written).await
                {
                    app.dispatch(Msg::Notice(why));
                }
                busy.set(false);
            });
        }
    };
    let (mut save, mut dismiss) = (settle.clone(), settle);
    rsx! {
        ListRow { selected,
            onclick: {
                let lesson = lesson.clone();
                move |_| app.dispatch(Msg::CatchUpOpenDestination(Destination::Lesson(Box::new(lesson.clone()))))
            },
            span { class: "list-row-name",
                "{lesson.title}"
                span { class: "catch-up-detail", "Lesson · {lesson.source()} · to {place} · " When { at: lesson.at_ms } }
                span { class: "catch-up-detail catch-up-report", "{lesson.lesson}" }
            }
            span { class: "catch-up-lesson-actions",
                onclick: move |event| event.stop_propagation(),
                Button { disabled: busy(), onclick: move |_| dismiss(false), "Dismiss" }
                Button { kind: "primary", disabled: busy(), onclick: move |_| save(true), "Save" }
            }
        }
    }
}

#[component]
fn When(at: u64) -> Element {
    rsx! { time { "data-ms": "{at}", "{ago(now_ms().saturating_sub(at))}" } }
}

#[component]
fn Activity(event: ActivityEvent, target: Option<Destination>, selected: bool) -> Element {
    let app = use_context::<AppCtx>();
    let kind = match event.kind {
        EventKind::IssueCreated if event.issue.as_ref().is_some_and(|issue| issue.project_task) => {
            "Task created"
        }
        EventKind::IssueCreated => "Issue created",
        EventKind::TaskCompleted => "Task completed",
        EventKind::TaskFailed => "Task failed",
        EventKind::SessionFailed => "Session failed",
        EventKind::PullReady => "Pull ready for review",
    };
    let run = event.trigger.clone();
    let ended = event.kind != EventKind::IssueCreated;
    let mut freshness = None;
    let mut ended_since_fetch = false;
    // Each state is its word and the class it is drawn in.
    let idle = |word| (word, "idle");
    let issue_state = |state: tsumugi_model::LocalIssueState| {
        (
            state.word(),
            tsumugi_core::tone::local_issue_state(state).class(),
        )
    };
    let stage = |stage| {
        (
            tsumugi_core::pull_change::stage_label(stage),
            tsumugi_core::tone::pull_stage(stage).class(),
        )
    };
    let (title, before, now) = if let Some(issue) = event.issue {
        (
            format!("#{} {}", issue.number, issue.title),
            issue_state(issue.state_at_event),
            issue.current_state.map_or(idle("removed"), issue_state),
        )
    } else if let Some(session) = event.session {
        ended_since_fetch =
            !matches!(target, Some(Destination::Session(_))) && session.current_state.is_some();
        (
            session.name,
            ("failed", "fail"),
            session
                .current_state
                .as_ref()
                .map_or(idle("ended"), |state| {
                    let standing = tsumugi_core::standing::of_state(state);
                    (standing.word, standing.tone.class())
                }),
        )
    } else if let Some(pull) = event.pull {
        freshness = Some(pull.freshness);
        (
            format!("{}#{} {}", pull.key.repository, pull.key.number, pull.title),
            stage(pull.stage_at_event),
            pull.current_stage.map_or(idle("unknown"), stage),
        )
    } else {
        (kind.into(), idle("unknown"), idle("unknown"))
    };
    let details = rsx! {
        span { class: "list-row-name",
            "{title}"
            span { class: "catch-up-detail", "{kind} · " When { at: event.at_ms } " · Then "
                span { class: "tone-text {before.1}", "{before.0}" }
                " · At fetch "
                span { class: "tone-text {now.1}", "{now.0}" }
                if ended_since_fetch { " · Session ended since" }
            }
            if let Some(run) = run {
                TriggerRun { run, ended }
            }
            if let Some(freshness) = freshness {
                span { class: "catch-up-detail",
                    match freshness {
                        PullFreshness::Observed { at_ms } => rsx! { "Last observed " When { at: at_ms } },
                        PullFreshness::Failed { at_ms, last_success_at_ms } => rsx! {
                            "Observation failed " When { at: at_ms }
                            if let Some(last) = last_success_at_ms { " · Last observed " When { at: last } }
                        },
                        PullFreshness::Unobserved => rsx! { "Observation time unavailable" },
                    }
                }
            }
        }
    };
    if let Some(target) = target {
        rsx! { ListRow { selected,
            onclick: move |_| app.dispatch(Msg::CatchUpOpenDestination(target.clone())),
            {details}
        } }
    } else {
        rsx! { ListRow { kind: "dim", {details} } }
    }
}

/// The event that started a task, its pull request to open, and what the bot
/// found once the task `ended`.
#[component]
fn TriggerRun(run: tsumugi_model::TriggerRun, ended: bool) -> Element {
    let app = use_context::<AppCtx>();
    let pull = tsumugi_core::catch_up::run_destination(&run);
    rsx! {
        span { class: "catch-up-detail",
            "{run.line()} · {run.mode.label()} · "
            a { href: "{run.url}", tabindex: "-1",
                onclick: move |event| {
                    event.prevent_default();
                    // The row itself opens the task.
                    event.stop_propagation();
                    app.dispatch(Msg::CatchUpOpenDestination(pull.clone()));
                },
                "{run.url}"
            }
        }
        if let Some(told) = run.told(ended) {
            span { class: "catch-up-detail catch-up-report", "{told}" }
        }
    }
}
