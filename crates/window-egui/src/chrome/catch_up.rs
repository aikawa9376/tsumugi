//! What waits on the user and what happened since they last said they saw it.
use super::picker::PAD;
use crate::theme::ScrollExt;
use crate::{emoji, sidebar::Draw, theme::Theme};
use eframe::egui::{self, Color32, FontId, Role, Sense, WidgetInfo, text::LayoutJob, vec2};
use tsumugi_core::{
    catch_up::{Destination, Listing, Status, event_destination},
    msg::Msg,
    picker::either,
    pull_change, standing, tone,
};
use tsumugi_model::{
    Key,
    catch_up::{Event, EventKind, Group, PullFreshness, QuestionKind},
    time::{ago, now_ms},
};

type Part = (String, Color32);

struct Row {
    id: egui::Id,
    target: Option<Destination>,
    name: String,
    about: Vec<Part>,
    /// What was said, below it.
    said: Option<String>,
}

pub fn show(ui: &mut egui::Ui, list: &Listing, draw: &mut Draw<'_>) {
    let state = draw.state;
    let link = state.link_in(&list.environment);
    let connection = link.and_then(|link| link.catch_up_connection());
    if connection != list.connection {
        draw.out.push(Msg::CatchUpConnection {
            view: list.view,
            connection,
        });
    }
    let quiet = draw.theme.quiet;
    let groups = list.groups(state.view.hosts.work(&list.environment));
    let failed = matches!(list.status, Status::Failed(_));
    super::picker::inset(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Catch Up").font(crate::theme::bold(16.)));
            ui.colored_label(quiet, state.name(&list.environment));
            if let Some(at) = list.last_fetch_ms {
                ui.colored_label(quiet, format!("· fetched {}", when(at)));
            }
        });
        if let Some(text) = status(list, groups.is_empty()) {
            let ink = if failed {
                ui.visuals().error_fg_color
            } else {
                quiet
            };
            ui.colored_label(ink, text);
        }
        if let Some(snapshot) = &list.snapshot {
            let since = match snapshot.acknowledged_at_ms {
                _ if snapshot.checkpoint == 0 => {
                    format!("Coverage began {}", when(snapshot.coverage_started_at_ms))
                }
                Some(at) => format!("Since last confirmation {}", when(at)),
                None => format!("Since confirmation #{}", snapshot.checkpoint),
            };
            ui.colored_label(quiet, since + &counts(&groups));
            if let Some(lost) = snapshot.lost_through {
                let text = format!(
                    "Missing activity #{}–#{} through {}",
                    snapshot.checkpoint + 1,
                    lost.sequence,
                    when(lost.at_ms)
                );
                ui.colored_label(ui.visuals().warn_fg_color, text);
            }
        }
    });
    ui.add_space(4.);
    let height = (ui.ctx().content_rect().height() - 48.).clamp(240., 680.) - 176.;
    egui::ScrollArea::vertical()
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, false])
        .content_margin(super::picker::LIST_MARGIN)
        .show_scroll(ui, draw.theme, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            let _selection = crate::motion::Selection::new(
                ui,
                "catch-up",
                egui::Id::unique((&list.environment, &list.list.query)),
                draw.state.view.config.settings.smooth_selection,
            );
            let mut at = 0;
            for group in groups {
                let project = group.project.as_ref();
                let project = project.map_or("Other work", |p| p.name.as_str()).to_owned();
                ui.add_space(8.);
                ui.label(egui::RichText::new(project).font(crate::theme::bold(12.)));
                for row in rows(group, list, draw) {
                    let on = row.target.is_some() && at == list.list.cursor;
                    let clicked = paint(ui, &row, at, on, draw.theme);
                    let Some(target) = row.target else { continue };
                    at += 1;
                    if clicked {
                        draw.out.push(Msg::CatchUpOpenDestination(target));
                    }
                }
            }
        });
    ui.separator();
    super::picker::inset(ui, |ui| {
        ui.horizontal(|ui| {
            let again = if failed { "Retry refresh" } else { "Refresh" };
            if crate::forms::parts::compact(ui, draw.theme, again, list.can_refresh()).clicked() {
                draw.out.push(Msg::CatchUpRefresh);
            }
            let shown = list.confirmation();
            let pressed = crate::forms::parts::button(
                ui,
                draw.theme,
                crate::forms::parts::Weight::Primary,
                "Acknowledge all projects",
                shown.is_some(),
            );
            if let Some(shown) = shown.filter(|_| pressed) {
                draw.out.push(Msg::CatchUpAcknowledge(shown));
            }
        })
    });
}

/// What `key` does here: Ctrl+Shift+L or Ctrl+a says that all shown was seen.
pub fn press(list: &Listing, key: Key) -> Option<Msg> {
    if either(&key, "a", "l") {
        return list.confirmation().map(Msg::CatchUpAcknowledge);
    }
    Some(Msg::PickerKey(key))
}

fn when(at: u64) -> String {
    ago(now_ms().saturating_sub(at))
}

fn status(list: &Listing, none: bool) -> Option<&str> {
    Some(match &list.status {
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
            if none
                && list
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.lost_through.is_none()) =>
        {
            "No current questions or activity in this period"
        }
        Status::Ready => return None,
    })
}

fn counts(groups: &[Group]) -> String {
    let sum = |of: fn(&Group) -> usize| groups.iter().map(of).sum::<usize>();
    [
        (sum(|g| g.questions.len()), "questions"),
        (sum(|g| g.lessons.len()), "lessons"),
        (sum(|g| g.reports.len()), "reports"),
        (sum(|g| g.previous_replies.len()), "previous replies"),
        (sum(|g| g.events.len()), "events"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!(" · {n} {what}"))
    .collect()
}

/// The rows of a group, in the order the core counts them.
fn rows(group: Group, list: &Listing, draw: &Draw<'_>) -> Vec<Row> {
    let theme = draw.theme;
    let quiet = theme.quiet;
    let work = draw.state.view.hosts.work(&list.environment);
    let mut rows = Vec::new();
    for question in group.questions {
        let reason = match question.kind {
            QuestionKind::Dialog { wait } => wait.to_string(),
            QuestionKind::Reply => "Awaiting a reply".into(),
        };
        rows.push(Row {
            id: egui::Id::unique(("question", &question.session)),
            target: Some(Destination::Question(question.session)),
            name: question.name,
            about: vec![(reason, theme.tone(standing::Tone::Attention))],
            said: None,
        });
    }
    for lesson in group.lessons {
        rows.push(Row {
            id: egui::Id::unique(("lesson", lesson.id)),
            name: lesson.title.clone(),
            about: vec![(
                format!("Lesson · {} · {}", lesson.source(), when(lesson.at_ms)),
                quiet,
            )],
            said: Some(lesson.lesson.clone()),
            target: Some(Destination::Lesson(Box::new(lesson))),
        });
    }
    for report in group.reports {
        let by = report.bot.as_ref();
        let by = by.map_or_else(|| "Report".to_owned(), |bot| format!("Report · {bot}"));
        rows.push(Row {
            id: egui::Id::unique(("report", report.id)),
            name: report.title.clone(),
            about: vec![(format!("{by} · {}", when(report.at_ms)), quiet)],
            said: None,
            target: Some(Destination::Report(Box::new(report))),
        });
    }
    for reply in group.previous_replies {
        let whole = list.expanded.as_ref() == Some(&reply.code);
        let text = reply.text.lines().filter(|l| !l.trim().is_empty());
        let shown = if whole { usize::MAX } else { 2 };
        rows.push(Row {
            id: egui::Id::unique(("previous", &reply.code)),
            name: reply.bot.clone(),
            about: vec![(
                format!("{} · {}", reply.heading(), when(reply.at_ms)),
                quiet,
            )],
            said: Some(text.take(shown).collect::<Vec<_>>().join("\n")),
            target: Some(Destination::Previous(reply.code)),
        });
    }
    for event in group.events {
        let target = event_destination(&event, work);
        rows.push(activity(event, target, theme));
    }
    rows
}

fn activity(event: Event, target: Option<Destination>, theme: &Theme) -> Row {
    let quiet = theme.quiet;
    let kind = match event.kind {
        EventKind::IssueCreated if event.issue.as_ref().is_some_and(|i| i.project_task) => {
            "Task created"
        }
        EventKind::IssueCreated => "Issue created",
        EventKind::TaskCompleted => "Task completed",
        EventKind::TaskFailed => "Task failed",
        EventKind::SessionFailed => "Session failed",
        EventKind::PullReady => "Pull ready for review",
    };
    let word = |word: &str, tone| (word.to_owned(), theme.tone(tone));
    let plain = |text: &str| (text.to_owned(), quiet);
    let mut last = String::new();
    let (name, before, now) = if let Some(issue) = event.issue {
        let of = |state: tsumugi_model::LocalIssueState| {
            word(state.word(), tone::local_issue_state(state))
        };
        (
            format!("#{} {}", issue.number, issue.title),
            of(issue.state_at_event),
            issue.current_state.map_or(plain("removed"), of),
        )
    } else if let Some(session) = event.session {
        let now = session.current_state.as_ref().map(|state| {
            let standing = standing::of_state(state);
            word(standing.word, standing.tone)
        });
        if now.is_some() && !matches!(target, Some(Destination::Session(_))) {
            last = " · Session ended since".into();
        }
        (
            session.name,
            word("failed", standing::Tone::Error),
            now.unwrap_or(plain("ended")),
        )
    } else if let Some(pull) = event.pull {
        let of = |stage| word(pull_change::stage_label(stage), tone::pull_stage(stage));
        last = match pull.freshness {
            PullFreshness::Observed { at_ms } => format!(" · Last observed {}", when(at_ms)),
            PullFreshness::Failed { at_ms, .. } => {
                format!(" · Observation failed {}", when(at_ms))
            }
            PullFreshness::Unobserved => " · Observation time unavailable".into(),
        };
        (
            format!("{}#{} {}", pull.key.repository, pull.key.number, pull.title),
            of(pull.stage_at_event),
            pull.current_stage.map_or(plain("unknown"), of),
        )
    } else {
        (kind.into(), plain("unknown"), plain("unknown"))
    };
    let run = event.trigger.as_ref();
    let said = run.map(|run| {
        let told = run.told(event.kind != EventKind::IssueCreated);
        let line = format!("{} · {}", run.line(), run.mode.label());
        told.map_or(line.clone(), |told| format!("{line}\n{told}"))
    });
    let mut about = vec![plain(&format!("{kind} · {} · Then ", when(event.at_ms)))];
    about.extend([before, plain(" · At fetch "), now, plain(&last)]);
    Row {
        id: egui::Id::unique(("event", event.sequence)),
        target,
        name,
        about,
        said,
    }
}

/// Draws a row, dim when it leads nowhere; whether it was clicked.
fn paint(ui: &mut egui::Ui, row: &Row, at: usize, on: bool, theme: &Theme) -> bool {
    let leads = row.target.is_some();
    let ink = if leads {
        ui.visuals().text_color()
    } else {
        theme.quiet
    };
    let mut job = LayoutJob::default();
    job.wrap.max_width = ui.available_width() - PAD * 2.;
    let mut say = |text: &str, size: f32, ink| {
        let format = egui::text::TextFormat::simple(FontId::proportional(size), ink);
        job.append(text, 0., format);
    };
    say(&emoji::plain(&row.name), 13., ink);
    say("\n", 13., ink);
    for (text, ink) in &row.about {
        say(text, 12., *ink);
    }
    if let Some(said) = &row.said {
        say("\n", 12., ink);
        say(&emoji::plain(said), 12., ink);
    }
    let galley = ui.painter().layout_job(job);
    let size = vec2(ui.available_width(), galley.size().y + 12.);
    let sense = if leads {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, leads, on, &row.name));
    if on {
        crate::motion::Selection::row(ui, row.id, rect, theme.var("--select"), 6, None);
    } else if leads && response.hovered() {
        ui.painter().rect_filled(rect, 6, theme.var("--track"));
    }
    let id = egui::Id::unique("catch-up-cursor");
    if on && ui.data(|d| d.get_temp::<usize>(id)) != Some(at) {
        ui.data_mut(|d| d.insert_temp(id, at));
        ui.scroll_to_rect(rect, None);
    }
    ui.painter().galley(rect.min + vec2(PAD, 6.), galley, ink);
    response.clicked()
}

#[test]
fn both_acknowledging_keys_are_taken_and_ctrl_l_is_left_to_the_core() {
    let mut state = tsumugi_core::state::ViewState::default();
    tsumugi_core::update::step(&mut state, Msg::CatchUpOpen);
    let Some(tsumugi_core::picker::Picking::CatchUp(list)) = &state.picker.open else {
        panic!("Catch Up is not open");
    };
    let held = |name: &str| Key::new(name).ctrl();
    // With nothing shown to acknowledge, an acknowledging key asks nothing.
    assert!(press(list, held("a")).is_none());
    assert!(press(list, held("L").shift()).is_none());
    assert!(matches!(press(list, held("l")), Some(Msg::PickerKey(_))));
}
