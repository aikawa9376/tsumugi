//! Dedicated panels and opened-row views for the right-hand Details panel:
//! session/bot/project heads, turn snapshots (compare + rewind), GitHub cards
//! and lists, readiness checks with actions, host process usage, and opened
//! process/subagent/message/prompt/task views.
use crate::theme::ScrollExt;
use crate::{a11y, client::State, forms::parts, pictures::Portrait, sidebar::Draw, theme};
use eframe::egui::{self, Align2, FontId, RichText, Sense, Ui, pos2, vec2};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_core::{
    actions::Action,
    content::{Area, Tab},
    details::{
        self as d, CheckTone, Component, Entry, Placed, ReadinessAction, TaskDetail, subagent,
    },
    host::Work,
    icons::Icon,
    msg::Msg,
    overlay::confirm,
    tree::nav::Item as NavItem,
};
use tsumugi_model::{
    EnvironmentId, Process, PullState, Session, State as SessionState,
    github::{Item as GhItem, Listing as GhListing, Outcome, PullStage, Review, Thread},
    repository::{Rev, Revision, Spot},
    subagents::{Agent as SubAgent, Standing as SubStanding, Step as SubStep},
    time::{ago, parse_utc},
    timeline::Status as TaskStatus,
};
use tsumugi_protocol::{
    Answer, Ask, HostProcessUsage, ReadinessRead, TurnSnapshot, TurnSnapshotKind, TurnSnapshotsRead,
};

use super::{head, markdown, rows};

/// State for the Turn Snapshots panel (compare & rewind).
#[derive(Default)]
pub(super) struct SnapshotPanel {
    key: Option<(String, PathBuf)>,
    from: Option<u64>,
    to: Option<u64>,
    confirm: Option<u64>,
    pending: Option<mpsc::Receiver<Answer>>,
    feedback: Option<String>,
    pub(super) focus_requested: bool,
}

impl SnapshotPanel {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        session: &Session,
        read: &TurnSnapshotsRead,
        environment: &EnvironmentId,
        now: u64,
        selected: bool,
        base: usize,
    ) {
        let key = (session.id.clone(), read.worktree.clone());
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.from = None;
            self.to = None;
            self.confirm = None;
            self.pending = None;
            self.feedback = None;
        }
        if let Some(rx) = self.pending.take() {
            match rx.try_recv() {
                Ok(Answer::Done) => self.feedback = Some("Turn snapshot applied.".into()),
                Ok(Answer::Failed { text } | Answer::Unconfirmed { text }) => {
                    self.feedback = Some(text);
                }
                Ok(_) => {
                    self.feedback = Some("The work host did not answer the rewind request".into());
                }
                Err(mpsc::TryRecvError::Empty) => self.pending = Some(rx),
                Err(_) => {
                    self.feedback = Some("The work host did not answer the rewind request".into());
                }
            }
        }

        let theme = draw.theme;
        let chosen = |number| read.snapshots.iter().find(|p| Some(p.number) == number);
        let target = chosen(self.to).or_else(|| read.snapshots.last());
        let source = chosen(self.from).or_else(|| read.snapshots.iter().rev().nth(1));

        let (Some(source), Some(target)) = (source, target) else {
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(8, 0))
                .show(ui, |ui| {
                    let said =
                        |text: &str, ink| RichText::new(text).size(12.).color(theme.var(ink));
                    ui.label(said("Turn snapshots", "--text-2"));
                    ui.label(said("No turn snapshots yet", "--text-3"));
                });
            return;
        };

        let head_line = rows::Line {
            name: "Turn snapshots".into(),
            ..rows::Line::default()
        };
        let head_r = head_line.show(ui, draw, selected);
        if head_r.clicked() {
            draw.out
                .extend([Msg::Focus(Area::Details), Msg::DetailsClick(base)]);
        }

        let busy = self.pending.is_some();
        let disabled = busy
            || !matches!(
                session.state,
                SessionState::Idle | SessionState::Done | SessionState::Failed
            );
        let display = |point: &TurnSnapshot| {
            format!(
                "{} · {}",
                snapshot_title(point),
                ago(now.saturating_sub(point.at_ms))
            )
        };
        let target_num = target.number;
        let source_num = source.number;
        let compare = snapshot_comparison(Some(source), Some(target));

        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                ui.label(
                    RichText::new("Compare from")
                        .size(12.)
                        .color(theme.var("--text-3")),
                );
                let mut chosen_from = source_num;
                crate::forms::parts::select(
                    ui, theme, &mut false, ("turn-snap-from", &session.id), &mut chosen_from,
                    read.snapshots.iter().rev().map(|point| (point.number, display(point))),
                );
                if chosen_from != source_num {
                    self.from = Some(chosen_from);
                }

                ui.label(
                    RichText::new("Compare to or rewind to")
                        .size(12.)
                        .color(theme.var("--text-3")),
                );
                let target_id = ui.scope_id().with(("turn-snap-target", &session.id));
                let mut first_target_r: Option<egui::Response> = None;
                egui::ScrollArea::vertical()
                    .id_salt(("turn-snap-list", &session.id))
                    .max_height(120.)
                    .auto_shrink([false, true])
                    .content_margin(theme::compact_scroll_margin(ui.available_width()))
                    .show_scroll(ui, draw.theme, |ui| {
                        for point in read.snapshots.iter().rev() {
                            let is_on = point.number == target_num;
                            let r = rows::Line { name: display(point), ..Default::default() }.show(ui, draw, is_on);
                            a11y::toggle(&r, is_on, &display(point));
                            if is_on && first_target_r.is_none() {
                                first_target_r = Some(r.clone());
                            }
                            if r.clicked() && !is_on {
                                self.to = Some(point.number);
                                self.confirm = None;
                            }
                        }
                    });
                if self.focus_requested {
                    self.focus_requested = false;
                    if let Some(r) = &first_target_r {
                        r.scroll_to_me(Some(egui::Align::Center));
                        r.request_focus();
                    } else {
                        ui.memory_mut(|m| m.request_focus(target_id));
                    }
                }

                if self.confirm == Some(target_num) {
                    ui.label(
                        RichText::new(format!(
                            "Restore the files from {}? Your current files will be saved as a snapshot.",
                            snapshot_title(target)
                        ))
                        .size(12.)
                        .color(theme.var("--wait")),
                    );
                    ui.horizontal(|ui| {
                        let cancel_r = crate::forms::parts::compact(ui, draw.theme, "Cancel", true);
                        a11y::button(&cancel_r, "Cancel rewind");
                        if cancel_r.clicked() {
                            self.confirm = None;
                        }
                        let confirm_r = crate::forms::parts::compact(ui, theme, "Confirm rewind", !disabled);
                        a11y::button(&confirm_r, "Confirm rewind");
                        if confirm_r.clicked() && draw.state.reaches(environment) {
                            let (tx, rx) = mpsc::channel();
                            draw.state.ask_in(
                                environment,
                                Ask::RewindTurn {
                                    session: session.id.clone(),
                                    worktree: read.worktree.clone(),
                                    number: target_num,
                                },
                                move |answer| {
                                    let _ = tx.send(answer);
                                    Vec::new()
                                },
                            );
                            self.pending = Some(rx);
                            self.confirm = None;
                            self.feedback = None;
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        let cmp_r = crate::forms::parts::compact(ui, theme, "Compare", compare.is_some());
                        a11y::button(&cmp_r, "Compare turn snapshots");
                        if cmp_r.clicked()
                            && let Some(spot) = compare
                        {
                            draw.out.push(Msg::OpenDiff {
                                environment: environment.clone(),
                                worktree: read.worktree.clone(),
                                spot,
                                neovim: false,
                                line: None,
                            });
                        }
                        let rewind_tip = if disabled && !busy {
                            "Wait for the agent to finish its turn"
                        } else {
                            "Rewind to the selected snapshot"
                        };
                        let rw_r = crate::forms::parts::compact(ui, theme, "Rewind", !disabled)
                            .on_hover_text(rewind_tip);
                        a11y::button(&rw_r, "Rewind to selected snapshot");
                        if rw_r.clicked() {
                            self.confirm = Some(target_num);
                        }
                    });
                }

                if busy {
                    ui.label(
                        RichText::new("Rewinding worktree…")
                            .size(12.)
                            .color(theme.var("--text-2")),
                    );
                } else if let Some(text) = &self.feedback {
                    ui.label(RichText::new(text).size(12.).color(theme.var("--text-2")));
                }
            });
    }
}

pub(super) fn snapshot_comparison(
    from: Option<&TurnSnapshot>,
    to: Option<&TurnSnapshot>,
) -> Option<Spot> {
    let (from, to) = (from?, to?);
    (from.number != to.number)
        .then(|| Spot::Files(Rev::Range(from.commit.clone(), to.commit.clone())))
}

pub(super) fn snapshot_title(point: &TurnSnapshot) -> String {
    match point.kind {
        TurnSnapshotKind::Start => "Before the first turn".into(),
        TurnSnapshotKind::Turn => format!("Turn snapshot {}", point.number),
        TurnSnapshotKind::BeforeRewind => format!("Before rewind ({})", point.number),
    }
}

/// Cached GitHub thread read for the details panel's GitHub components.
#[derive(Default)]
pub(super) struct GithubCache {
    key: Option<(EnvironmentId, PathBuf, GhListing, u64)>,
    next: Option<Instant>,
    rx: Option<mpsc::Receiver<Answer>>,
    thread: Option<Result<Thread, String>>,
    expanded: bool,
    reviews: (usize, usize),
    viewed: usize,
}

impl GithubCache {
    pub(super) fn get(
        &mut self,
        ctx: &egui::Context,
        state: &State,
        environment: &EnvironmentId,
        root: &Path,
        listing: GhListing,
        number: u64,
    ) -> Option<&Result<Thread, String>> {
        if !state.reaches(environment) {
            return None;
        }
        let key = (environment.clone(), root.to_path_buf(), listing, number);
        let now = Instant::now();
        let changed = self.key.as_ref() != Some(&key);
        if changed {
            self.key = Some(key);
            self.expanded = false;
            self.thread = None;
            self.rx = None;
            self.next = None;
        }
        if self.next.is_none_or(|n| now >= n) && self.rx.is_none() {
            let (tx, rx) = mpsc::channel();
            state.ask_in(
                environment,
                Ask::GitHubThread {
                    repository: root.to_path_buf(),
                    listing,
                    number,
                },
                move |answer| {
                    let _ = tx.send(answer);
                    Vec::new()
                },
            );
            self.rx = Some(rx);
            self.next = Some(now + Duration::from_secs(60));
        }
        if let Some(rx) = self.rx.take() {
            match rx.try_recv() {
                Ok(Answer::Thread { thread }) => {
                    self.reviews = review_counts(&thread);
                    self.viewed = thread.files.iter().filter(|f| f.viewed).count();
                    self.thread = Some(Ok(*thread));
                }
                Ok(Answer::Failed { text }) => {
                    if !matches!(self.thread, Some(Ok(_))) {
                        self.thread = Some(Err(text));
                    }
                }
                Ok(_) => {
                    if !matches!(self.thread, Some(Ok(_))) {
                        self.thread = Some(Err("Could not read GitHub thread".into()));
                    }
                }
                Err(mpsc::TryRecvError::Empty) => self.rx = Some(rx),
                Err(_) => {}
            }
        }
        if let Some(next) = self.next {
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
        self.thread.as_ref()
    }
}

pub(super) fn dismiss_on(label: &str, enabled: bool) -> bool {
    enabled && label == "State"
}

fn session_title(name: &str, bot: Option<&str>) -> String {
    match bot {
        Some(bot) if bot != name => format!("{name} · Bot: {bot}"),
        _ => name.to_owned(),
    }
}

pub(super) fn session_head(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    details: &d::Details,
    work: Option<Work<'_>>,
    now: u64,
    previous: &mut super::extras::Previous,
    // Whether rows of the same part follow.
    rows_below: bool,
) {
    let state = draw.state;
    let shown = &details.shown;
    let Some(s) = d::shown_session(details, work.as_deref()) else {
        let home = (shown.environment == state.hosts.environment)
            .then_some(state.view.picker.home.as_path());
        for fact in d::worktree_facts(details, work, home) {
            rows::fact(ui, draw, fact.label, &fact.value);
        }
        return;
    };
    let bot = work
        .as_deref()
        .and_then(|w| tsumugi_model::bot::running_as(&w.tree.projects, &w.tree.local_issues, s));
    let size = vec2(ui.available_width(), crate::tokens::height::COMPACT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let mut left = rect.left_center() + vec2(crate::tokens::space::BASE, 0.);
    if let Some(bot) = bot {
        let side = tsumugi_window_shared::bot_picture::ROW as f32;
        let mark =
            egui::Rect::from_center_size(left + vec2(side / 2., 0.), egui::Vec2::splat(side));
        draw.pictures.portrait(
            ui,
            state,
            &Portrait::new(&shown.environment, bot),
            draw.theme,
            mark,
        );
        left.x += side + crate::tokens::space::BASE;
    }
    draw.pictures.emoji.line(
        ui.painter(),
        left,
        &s.name,
        theme::bold(13.),
        draw.theme.var("--text"),
        (rect.right() - left.x).max(0.),
    );
    let title = session_title(&s.name, bot.map(|b| b.name.as_str()));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &title));
    response.on_hover_text(title);
    let stats = d::stats(details, work).unwrap_or_default();
    let operation = d::branch(details, work).and_then(|b| b.operation);
    let replies = tsumugi_core::tree::replies(work.as_deref());
    let dismiss = state.hosts.can_dismiss_reply(&shown.environment, &s.id);
    let (badges, plain): (Vec<_>, Vec<_>) = d::head_facts(s, &stats, replies, operation)
        .into_iter()
        .partition(|f| f.tone.is_some());
    for f in badges {
        if let Some(tone) = f.tone {
            let can_dismiss = dismiss_on(f.label, dismiss);
            if rows::fact_badge(
                ui,
                draw,
                f.label,
                &f.value,
                tone,
                f.note.as_deref(),
                can_dismiss,
            ) {
                draw.out.push(Msg::SessionDismissReplyWait {
                    environment: shown.environment.clone(),
                    id: s.id.clone(),
                });
            }
        }
    }
    let (model, effort) = d::running_model(s, &stats);
    super::model::show(ui, draw, s.agent, model, effort);
    for f in plain {
        rows::fact_with_note(ui, draw, f.label, &f.value, f.note.as_deref());
    }
    if let Some(bot) = bot {
        bot_actions(ui, draw, &shown.environment, bot, true);
        if s.started_as.is_none()
            && s.home_chat
                .as_ref()
                .map_or_else(|| bot.is_home(s.started_dir()), |id| id == &bot.id)
        {
            previous.show(
                ui,
                draw,
                bot,
                Some((s.session_id.clone(), s.state.clone())),
                now,
            );
        }
    }
    if rows_below {
        ui.add_space(crate::tokens::space::BASE);
    }
}

pub(super) fn bot_head(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    details: &d::Details,
    work: Option<Work<'_>>,
    now: u64,
    previous: &mut super::extras::Previous,
) {
    let shown = &details.shown;
    let Some(w) = work.as_deref() else {
        return;
    };
    let Some(bot) = shown.bot(w) else {
        return;
    };
    let project = w
        .tree
        .projects
        .iter()
        .find(|p| p.id == bot.project)
        .map_or(bot.project.as_str(), |p| p.name.as_str());
    ui.horizontal(|ui| {
        ui.add_space(8.);
        let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(28.), Sense::hover());
        draw.pictures.portrait(
            ui,
            draw.state,
            &Portrait::new(&shown.environment, bot),
            draw.theme,
            rect,
        );
        head(ui, draw, &bot.name);
    });
    super::after_heading(ui);
    if let Some(role) = &bot.role {
        rows::fact(ui, draw, "Role", role);
    }
    if !bot.description.trim().is_empty() {
        rows::fact(ui, draw, "Description", bot.description.trim());
    }
    rows::fact(ui, draw, "Project", project);
    rows::fact_badge(ui, draw, "Home Chat", "Not started", "idle", None, false);
    bot_actions(ui, draw, &shown.environment, bot, false);
    previous.show(ui, draw, bot, None, now);
    ui.add_space(crate::tokens::space::BASE);
}

fn bot_actions(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    environment: &EnvironmentId,
    bot: &tsumugi_model::bot::Bot,
    running: bool,
) {
    ui.add_space(4.);
    ui.horizontal_wrapped(|ui| {
        ui.add_space(8.);
        if !running {
            let r = parts::pictured(
                ui,
                draw,
                parts::Weight::Primary,
                Icon::MessagePlus,
                "Start Home Chat",
            );
            a11y::button(&r, "Start Home Chat");
            if r.clicked() {
                draw.out.push(Msg::OpenRow {
                    item: NavItem::Bot(environment.clone(), bot.project.clone(), bot.id.clone()),
                    how: None,
                    take_keys: true,
                });
            }
        }
        let plain = parts::Weight::Plain;
        let edit_r = parts::pictured(ui, draw, plain, Icon::Settings, "Edit Bot");
        a11y::button(&edit_r, "Edit Bot");
        if edit_r.clicked() {
            draw.out.push(Msg::EditBot(
                environment.clone(),
                bot.project.clone(),
                bot.id.clone(),
            ));
        }
        if running {
            for (label, path) in [("SOUL.md", bot.soul()), ("MEMORY.md", bot.memory())] {
                let r = parts::link(ui, draw, Icon::FileText, label);
                a11y::button_for(&r, "Open", label);
                if r.clicked() {
                    draw.out.push(Msg::OpenFile(environment.clone(), path));
                }
            }
        }
    });
}

pub(super) fn project_head(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    details: &d::Details,
    work: Option<Work<'_>>,
) {
    let shown = &details.shown;
    let Some(project) = work.as_deref().and_then(|w| shown.project(w)) else {
        return;
    };
    head(ui, draw, &project.name);
    let (status, tone) = if project.archived {
        ("Archived", "idle")
    } else {
        ("Active", "done")
    };
    rows::fact_badge(ui, draw, "Status", status, tone, None, false);
    if !project.description.trim().is_empty() {
        rows::fact(ui, draw, "Description", project.description.trim());
    }
    let folder = project.folder.display().to_string();
    if !folder.is_empty() {
        let home = draw
            .state
            .hosts
            .is_local(&shown.environment)
            .then_some(draw.state.view.picker.home.as_path());
        let label = d::directory_drawn(&project.folder, home);
        rows::fact_with_note(ui, draw, "Folder", &label, Some(&folder));
    }
    ui.add_space(4.);
    ui.horizontal(|ui| {
        ui.add_space(8.);
        let r = crate::forms::parts::compact(ui, draw.theme, "Edit Project", true);
        a11y::button(&r, "Edit Project");
        if r.clicked() {
            draw.out.push(Msg::EditProject(
                shown.environment.clone(),
                project.id.clone(),
            ));
        }
    });
}

/// Renders `Component::Change`: the current commit/revision summary row that
/// switches to `Component::Changes`.
pub(super) fn change_line(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    details: &d::Details,
    work: Option<Work<'_>>,
) {
    let Some(change) = d::working_copy(details, work).and_then(|v| d::change_line(&v)) else {
        return;
    };
    let line = rows::Line {
        icon: Some((Icon::GitCommit, draw.theme.var("--text-2"))),
        name: change.subject.clone(),
        badge: Some(change.short),
        tag: change.files,
        title: change.subject,
        ..rows::Line::default()
    };
    if line.show(ui, draw, false).clicked() {
        draw.out.push(Msg::DetailsShowComponent(Component::Changes));
    }
}

/// A description's first line, and what follows it past blank lines, if any.
pub(super) fn summed_up(description: &str) -> (&str, Option<&str>) {
    let (first, rest) = description.split_once('\n').unwrap_or((description, ""));
    let rest = rest.trim();
    (first, (!rest.is_empty()).then_some(rest))
}

/// Foldable commit/revision description block used inside `Component::Changes`.
pub(super) fn revision_description(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    revision: &Revision,
    unfolded: &mut bool,
) {
    let theme = draw.theme;
    egui::Frame::NONE
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Description")
                        .size(12.)
                        .color(theme.var("--text-2")),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(&revision.short)
                            .monospace()
                            .size(12.)
                            .color(theme.var("--run")),
                    )
                    .truncate(),
                )
                .on_hover_text(&revision.id);
            });
            if revision.description.is_empty() {
                ui.label(
                    RichText::new("(no description)")
                        .size(12.)
                        .color(theme.var("--text-3")),
                );
            } else {
                let (first, rest) = summed_up(&revision.description);
                if let Some(rest) = rest {
                    let toggle_r = ui.horizontal(|ui| {
                        let icon = if *unfolded {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        };
                        let (ir, _) = ui.allocate_exact_size(vec2(12., 12.), Sense::hover());
                        draw.pictures.icon(ui, icon, ir, theme.quiet);
                        ui.add(
                            egui::Label::new(
                                RichText::new(first).size(13.).color(theme.var("--text")),
                            )
                            .truncate(),
                        )
                    });
                    let r = toggle_r.response.interact(Sense::click());
                    a11y::toggle(&r, *unfolded, "Toggle full description");
                    if r.clicked() {
                        *unfolded = !*unfolded;
                    }
                    if *unfolded {
                        ui.add(
                            egui::Label::new(
                                RichText::new(rest)
                                    .monospace()
                                    .size(12.)
                                    .color(theme.var("--text-2")),
                            )
                            .wrap(),
                        );
                    }
                } else {
                    ui.add(
                        egui::Label::new(RichText::new(first).size(13.).color(theme.var("--text")))
                            .truncate(),
                    );
                }
            }
        });
}

/// Renders `Component::HostProcesses` (work-host subprocess spawn telemetry).
pub(super) fn host_processes(ui: &mut Ui, draw: &mut Draw<'_>, usage: Option<&HostProcessUsage>) {
    let theme = draw.theme;
    let recent: u64 = usage.map_or(0, |u| u.counts.iter().map(|r| r.recent).sum());
    let state_word = match usage {
        None => "No reading".to_owned(),
        Some(u) => u
            .idle_secs
            .map_or_else(|| "Active".to_owned(), |secs| format!("Idle · {secs}s")),
    };
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(14., 14.), Sense::hover());
                draw.pictures
                    .icon(ui, Icon::Activity, ir, theme.var("--done"));
                let title = RichText::new("Host processes").size(12.);
                ui.label(title.color(theme.var("--text-2")));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(&state_word)
                            .size(12.)
                            .color(theme.var("--text")),
                    );
                });
            });
            if let Some(u) = usage {
                if u.idle_warning {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("High while idle")
                                .size(11.)
                                .color(theme.var("--wait")),
                        );
                        ui.label(
                            RichText::new(format!("{recent} launches / 60s"))
                                .size(11.)
                                .color(theme.var("--text-2")),
                        );
                    });
                }
                if u.counts.is_empty() {
                    ui.label(
                        RichText::new("No launches since startup")
                            .size(12.)
                            .color(theme.var("--text-3")),
                    );
                } else {
                    let mut row = |cells: [&str; 3], size: f32, inks: [&str; 2]| {
                        let room = vec2(ui.available_width(), size + crate::tokens::space::LG);
                        let (rect, _) = ui.allocate_exact_size(room, Sense::hover());
                        let (y, painter) = (rect.center().y, ui.painter());
                        let font = FontId::proportional(size);
                        let ink = inks.map(|ink| theme.var(ink));
                        for (x, align, text, ink) in [
                            (rect.left(), Align2::LEFT_CENTER, cells[0], ink[0]),
                            (rect.right() - 64., Align2::RIGHT_CENTER, cells[1], ink[1]),
                            (rect.right(), Align2::RIGHT_CENTER, cells[2], ink[1]),
                        ] {
                            painter.text(pos2(x, y), align, text, font.clone(), ink);
                        }
                    };
                    let heads = ["Launches", "Last 60s", "Since start"];
                    row(heads, 10., ["--text-3", "--text-3"]);
                    for r in &u.counts {
                        let (recent, total) = (r.recent.to_string(), r.total.to_string());
                        row([&r.kind, &recent, &total], 12., ["--text-2", "--text"]);
                    }
                }
                if let Some(us) = u.cpu_us {
                    ui.label(
                        RichText::new(format!(
                            "Child CPU since start · {:.1} ms",
                            us as f64 / 1000.
                        ))
                        .size(12.)
                        .color(theme.var("--text-3")),
                    );
                }
            }
        });
}

pub(super) fn check_mark(tone: CheckTone) -> (Icon, &'static str) {
    match tone {
        CheckTone::Blocker => (Icon::X, "--fail"),
        CheckTone::Warning => (Icon::AlertTriangle, "--wait"),
        CheckTone::Pending => (Icon::Loader, "--run"),
        CheckTone::Okay => (Icon::Check, "--done"),
    }
}

/// Renders `Component::Readiness` rows with tone icons and clickable actions.
pub(super) fn readiness_rows(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    details: &d::Details,
    work: Option<Work<'_>>,
    read: &ReadinessRead,
    thread: Option<&Thread>,
) {
    let environment = &details.shown.environment;
    let Some(worktree) = details.shown.worktree.as_ref() else {
        return;
    };
    let open_threads = thread.and_then(|t| t.open_review_threads);
    let report = d::readiness(details, work, read, open_threads);
    let Some((severity, title)) = report.summary_with_warnings(read.task_overlaps.len()) else {
        return;
    };
    let pull = d::branch_pull(details, work.as_deref());
    let theme = draw.theme;
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(8, 0))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            ui.add_space(12.);
            let (icon, tone) = check_mark(severity);
            let summary = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.;
                let (mark, _) = ui.allocate_exact_size(vec2(14., 14.), Sense::hover());
                draw.pictures.icon(ui, icon, mark, theme.var(tone));
                ui.label(
                    RichText::new(&title)
                        .font(theme::bold(13.))
                        .line_height(Some(26.)),
                );
            });
            let id = ui.make_persistent_id(("readiness", environment, worktree));
            let mut folded = ui
                .ctx()
                .data(|data| data.get_temp::<bool>(id))
                .unwrap_or(false);
            let response = summary.response.interact(Sense::click());
            a11y::toggle(&response, !folded, &title);
            if response.clicked() {
                folded = !folded;
                ui.ctx().data_mut(|data| data.insert_temp(id, folded));
            }
            if folded {
                return;
            }
            ui.add_space(4.);
            for row in report.rows {
                let msg = match row.action {
                    Some(ReadinessAction::Changes) => {
                        Some(Msg::DetailsShowComponent(Component::Changes))
                    }
                    Some(ReadinessAction::Gate(resource)) => work.as_deref().and_then(|w| {
                        tsumugi_core::tree::terminals(Some(w))
                            .iter()
                            .find(|t| t.resource_id == resource)
                            .map(|t| Msg::Show {
                                thing: Tab::Terminal(environment.clone(), t.id),
                                place: None,
                                how: None,
                            })
                    }),
                    Some(ReadinessAction::GithubChecks(names)) => {
                        let check_tab = thread.and_then(|t| {
                            let (root, number) = pull.as_ref()?;
                            t.checks
                                .iter()
                                .find(|c| names.iter().any(|n| n == &c.name))
                                .and_then(|c| {
                                    Tab::check_log(environment.clone(), root.clone(), *number, c)
                                })
                        });
                        check_tab
                            .map(|thing| Msg::Show {
                                thing,
                                place: None,
                                how: None,
                            })
                            .or_else(|| {
                                pull.as_ref().map(|(root, number)| Msg::OpenRow {
                                    item: NavItem::GitHubItem(
                                        environment.clone(),
                                        root.clone(),
                                        GhListing::Pulls,
                                        *number,
                                    ),
                                    how: None,
                                    take_keys: true,
                                })
                            })
                    }
                    Some(ReadinessAction::LocalReview) => {
                        let rev = read
                            .local_review
                            .as_ref()
                            .and_then(|r| r.first.clone())
                            .unwrap_or(Rev::WorkingCopy);
                        Some(Msg::OpenDiff {
                            environment: environment.clone(),
                            worktree: worktree.clone(),
                            spot: Spot::Files(rev),
                            neovim: false,
                            line: None,
                        })
                    }
                    Some(ReadinessAction::GithubReview) => d::branch(details, work)
                        .and_then(|b| b.comparison.merge_base)
                        .map(|base| Msg::OpenDiff {
                            environment: environment.clone(),
                            worktree: worktree.clone(),
                            spot: Spot::Files(Rev::Base(base)),
                            neovim: false,
                            line: None,
                        })
                        .or_else(|| {
                            pull.as_ref().map(|(root, number)| Msg::OpenRow {
                                item: NavItem::GitHubItem(
                                    environment.clone(),
                                    root.clone(),
                                    GhListing::Pulls,
                                    *number,
                                ),
                                how: None,
                                take_keys: true,
                            })
                        }),
                    Some(ReadinessAction::Cleanup(path)) => Some(Msg::OpenWorktreeCleanup {
                        environment: environment.clone(),
                        path,
                    }),
                    None => None,
                };
                let (icon, tone) = check_mark(row.tone);
                let width = ui.available_width();
                let ink = theme.var("--text");
                let muted = theme.var("--text-2");
                let font = FontId::proportional(13.);
                let label = theme::line(ui.painter(), row.label, font.clone(), muted, width * 0.45);
                let value = ui.painter().layout(
                    row.text.clone(),
                    font,
                    ink,
                    (width - label.size().x - 28.).max(1.),
                );
                let sense = if msg.is_some() {
                    Sense::click()
                } else {
                    Sense::hover()
                };
                let (rect, r) =
                    ui.allocate_exact_size(vec2(width, 26_f32.max(value.size().y)), sense);
                if msg.is_some() {
                    a11y::button_for(&r, row.label, &row.text);
                    if r.hovered() || r.has_focus() {
                        ui.painter().rect_filled(rect, 0., theme.var("--raised"));
                    }
                }
                let y = rect.center().y;
                draw.pictures.icon(
                    ui,
                    icon,
                    egui::Rect::from_center_size(pos2(rect.left() + 7., y), vec2(14., 14.)),
                    theme.var(tone),
                );
                ui.painter().galley(
                    pos2(rect.left() + 21., y - label.size().y / 2.),
                    label,
                    muted,
                );
                ui.painter().galley(
                    pos2(rect.right() - value.size().x, y - value.size().y / 2.),
                    value,
                    ink,
                );
                if r.clicked()
                    && let Some(msg) = msg
                {
                    draw.out.push(msg);
                }
            }
        });
}

/// Renders the opened row detail views (Process, Subagent, Note, Prompt, Task).
pub(super) fn opened_process(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    process: &Process,
    session: Option<&Session>,
    environment: &EnvironmentId,
) {
    head(ui, draw, &process.name);
    rows::fact(ui, draw, "PID", &process.pid.to_string());
    let parent = process
        .parent
        .map_or_else(|| "Unknown".into(), |p| p.to_string());
    rows::fact(ui, draw, "Parent", &parent);
    let mem = format!("{:.1} MiB", process.memory as f64 / (1024. * 1024.));
    rows::fact(ui, draw, "Memory", &mem);
    if let Some(cwd) = &process.cwd {
        rows::fact(ui, draw, "Directory", &cwd.display().to_string());
    }
    ui.add_space(4.);
    egui::Frame::NONE
        .fill(draw.theme.var("--raised"))
        .corner_radius(6.)
        .inner_margin(8.)
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(&process.command).monospace().size(12.))
                    .wrap()
                    .selectable(true),
            );
        });
    ui.add_space(6.);
    if process.zombie {
        ui.label(
            RichText::new(format!(
                "Already exited (zombie). Parent PID {parent} must reap it."
            ))
            .size(12.)
            .color(draw.theme.var("--text-3")),
        );
    } else if let Some(s) = session {
        let r = crate::forms::parts::compact(ui, draw.theme, "Kill…", true);
        a11y::button_for(&r, "Kill process", &process.name);
        if r.clicked()
            && let Some(ask) = confirm::Ask::kill_process(
                environment,
                Some(s),
                Some(&Entry::Process(process.clone())),
            )
        {
            draw.out.push(Msg::Confirm(Box::new(ask)));
        }
    }
}

pub(super) fn opened_subagent(ui: &mut Ui, draw: &mut Draw<'_>, agent: &SubAgent, now: u64) {
    let theme = draw.theme;
    let (label, tag) = d::shown_agent(agent, now);
    let kind = subagent::badge(agent.kind.as_deref());
    let (tone_class, icon) = d::agent_glyph(agent.standing);
    head(ui, draw, &label);
    ui.horizontal_wrapped(|ui| {
        ui.add_space(8.);
        let (ir, _) = ui.allocate_exact_size(vec2(13., 13.), Sense::hover());
        let ink = rows::tone_color(theme, tone_class).unwrap_or(theme.quiet);
        draw.pictures.icon(ui, icon, ir, ink);
        ui.label(RichText::new(&tag).size(12.).color(theme.var("--text-2")));
        badge_chip(ui, theme, &kind);
    });
    if let Some(started) = subagent::started_as(agent) {
        section_label(ui, theme, "Started as");
        markdown(ui, started, draw);
    }
    if !agent.prompt.trim().is_empty() {
        section_label(ui, theme, "Prompt");
        markdown(ui, &agent.prompt, draw);
    }
    if let Some(text) = subagent::report(agent) {
        section_label(ui, theme, "Report");
        markdown(ui, text, draw);
    }
    let steps = subagent::shown_steps(agent);
    if !steps.is_empty() {
        let title = if agent.standing == SubStanding::Running {
            "Doing"
        } else {
            "Steps"
        };
        section_label(ui, theme, title);
        for step in steps {
            match step {
                SubStep::Tool { name, about } => {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(8.);
                        ui.label(
                            RichText::new(name)
                                .monospace()
                                .size(12.)
                                .color(theme.var("--coord")),
                        );
                        ui.label(RichText::new(about).size(12.).color(theme.var("--text-2")));
                    });
                }
                SubStep::Said(text) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(8.);
                        ui.label(RichText::new(text).size(12.).color(theme.var("--text")));
                    });
                }
            }
        }
    }
}

pub(super) fn opened_note(ui: &mut Ui, draw: &mut Draw<'_>, note: &d::Note, now: u64) {
    head(ui, draw, note.summary());
    section_label(ui, draw.theme, &note.tag(now));
    markdown(ui, &note.body, draw);
}

pub(super) fn opened_prompt(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    prompt: &tsumugi_model::links::Prompt,
    now: u64,
) {
    let summary = prompt.text.lines().next().unwrap_or("Prompt");
    head(ui, draw, summary);
    let when = prompt
        .at_ms
        .map(|at| ago(now.saturating_sub(at)))
        .unwrap_or_default();
    let label = if when.is_empty() {
        format!("Turn {}", prompt.turn)
    } else {
        format!("Turn {} · {when}", prompt.turn)
    };
    section_label(ui, draw.theme, &label);
    markdown(ui, &prompt.text, draw);
}

pub(super) fn opened_task(ui: &mut Ui, draw: &mut Draw<'_>, detail: &TaskDetail) {
    head(ui, draw, &detail.task.title);
    let (word, tone) = match detail.status {
        TaskStatus::Pending => ("Pending", "idle"),
        TaskStatus::InProgress => ("In progress", "run"),
        TaskStatus::Completed => ("Completed", "done"),
        TaskStatus::Blocked => ("Blocked", "fail"),
    };
    rows::fact_badge(ui, draw, "Status", word, tone, None, false);
    if detail.leaves > 0 {
        rows::fact(
            ui,
            draw,
            "Progress",
            &format!("{}/{} steps", detail.leaves_done, detail.leaves),
        );
    }
    for text in [&detail.task.description, &detail.task.note]
        .into_iter()
        .flatten()
    {
        if !text.trim().is_empty() {
            ui.add_space(4.);
            markdown(ui, text, draw);
        }
    }
}

/// Renders the GitHub components (`Github`, `GithubShow`, `GithubOpen`,
/// `GithubStart`, `GithubConversation`, `GithubFiles`, `GithubChecks`).
#[allow(clippy::too_many_arguments)]
pub(super) fn github_component(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    component: Component,
    placed: &Placed,
    environment: &EnvironmentId,
    root: &Path,
    listing: GhListing,
    number: u64,
    cache: &mut GithubCache,
    now: u64,
) {
    let state = draw.state;
    let work = state.hosts.work(environment);
    let repo = tsumugi_core::tree::github(work, root);
    let slug = repo.map(|r| r.slug.as_str()).unwrap_or_default();
    let item = repo.and_then(|r| r.item(listing, number));
    let nav_item = NavItem::GitHubItem(environment.clone(), root.to_path_buf(), listing, number);
    match component {
        Component::GithubShow => {
            let label = placed.title.as_deref().unwrap_or("Show thread");
            let r = parts::compact_with_weight(ui, draw.theme, parts::Weight::Primary, label, true);
            a11y::button(&r, label);
            if r.clicked() {
                draw.out.push(Msg::OpenRow {
                    item: nav_item,
                    how: None,
                    take_keys: true,
                });
            }
        }
        Component::GithubOpen => {
            let label = placed.title.as_deref().unwrap_or("Open on GitHub");
            let url = item.map(|i| i.url.clone());
            let r = crate::forms::parts::compact(ui, draw.theme, label, url.is_some());
            a11y::button(&r, label);
            if r.clicked()
                && let Some(url) = url
            {
                draw.out.push(Msg::OpenLink {
                    environment: environment.clone(),
                    url,
                    modifier: false,
                });
            }
        }
        Component::GithubStart => {
            let label = placed.title.as_deref().unwrap_or("Start session");
            let r = crate::forms::parts::compact(ui, draw.theme, label, true);
            a11y::button(&r, label);
            if r.clicked() {
                draw.out.extend([
                    Msg::Focus(Area::Sidebar),
                    Msg::TreeSelect(Some(nav_item)),
                    Msg::Perform {
                        action: Action::SessionNew,
                        key: None,
                        probe: Box::default(),
                    },
                ]);
            }
        }
        Component::GithubConversation | Component::GithubFiles => {
            if cache
                .get(ui.ctx(), state, environment, root, listing, number)
                .is_none()
            {
                reading(ui, draw.theme, "Reading…", "--text-3");
                return;
            }
            match cache.thread.as_ref() {
                Some(Err(e)) => reading(ui, draw.theme, e, "--fail"),
                Some(Ok(thread)) if component == Component::GithubConversation => {
                    for (index, post) in thread.posts().enumerate() {
                        if index > 0 {
                            divider(ui, draw.theme, 8.);
                        }
                        egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!("@{}", post.author))
                                            .font(theme::bold(12.)),
                                    );
                                    ui.label(
                                        RichText::new(post.did.words())
                                            .size(12.)
                                            .color(draw.theme.var("--text-3")),
                                    );
                                    if let Some(at) = parse_utc(&post.at) {
                                        ui.label(
                                            RichText::new(ago(now.saturating_sub(at)))
                                                .size(11.)
                                                .color(draw.theme.var("--text-3")),
                                        );
                                    }
                                });
                                if let Some(review) = &post.thread {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&review.path)
                                                    .font(FontId::monospace(11.5))
                                                    .color(draw.theme.var("--coord")),
                                            )
                                            .wrap(),
                                        );
                                        ui.label(
                                            RichText::new(if review.resolved {
                                                "Resolved"
                                            } else {
                                                "Open"
                                            })
                                            .size(12.)
                                            .color(draw.theme.var("--text-3")),
                                        );
                                    });
                                }
                                if !post.body.trim().is_empty() {
                                    markdown(ui, &post.body, draw);
                                }
                            });
                    }
                }
                Some(Ok(thread)) if thread.item.pull.is_some() => {
                    reading(
                        ui,
                        draw.theme,
                        &format!("{} files · {} viewed", thread.files.len(), cache.viewed),
                        "--text-3",
                    );
                    for f in &thread.files {
                        let st = gh_status_letter(&f.status);
                        let ink = draw.theme.var(match st {
                            "A" => "--done",
                            "D" => "--fail",
                            "R" => "--coord",
                            _ => "--wait",
                        });
                        let line = rows::Line {
                            letters: vec![(
                                st.chars().next().unwrap_or('M'),
                                if f.viewed {
                                    ink.gamma_multiply(0.55)
                                } else {
                                    ink
                                },
                            )],
                            name: f.path.clone(),
                            quiet: f.viewed,
                            mono: true,
                            tag: format!("+{} −{}", f.additions, f.deletions),
                            title: if f.viewed {
                                format!("{} (viewed)", f.path)
                            } else {
                                f.path.clone()
                            },
                            ..rows::Line::default()
                        };
                        if line.show(ui, draw, false).clicked() {
                            draw.out.push(Msg::OpenRow {
                                item: nav_item.clone(),
                                how: None,
                                take_keys: true,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        Component::GithubChecks => {
            let checks = match cache.get(ui.ctx(), state, environment, root, listing, number) {
                None => {
                    ui.label(
                        RichText::new("Reading…")
                            .size(12.)
                            .color(draw.theme.var("--text-3")),
                    );
                    return;
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).size(12.).color(draw.theme.var("--fail")));
                    return;
                }
                Some(Ok(thread)) if thread.item.pull.is_none() => return,
                Some(Ok(thread)) => thread.checks.clone(),
            };
            for check in checks {
                let (tone, icon) = outcome_glyph(check.outcome);
                let ink = rows::tone_color(draw.theme, tone).unwrap_or(draw.theme.quiet);
                let line = rows::Line {
                    icon: Some((icon, ink)),
                    name: check.name.clone(),
                    tag: check.by.clone(),
                    title: check.said.clone(),
                    ..rows::Line::default()
                };
                if line.show(ui, draw, false).clicked() {
                    if let Some(thing) =
                        Tab::check_log(environment.clone(), root.to_path_buf(), number, &check)
                    {
                        draw.out.push(Msg::Show {
                            thing,
                            place: None,
                            how: None,
                        });
                    } else if !check.link.is_empty() {
                        draw.out.push(Msg::OpenLink {
                            environment: environment.clone(),
                            url: check.link,
                            modifier: false,
                        });
                    }
                }
            }
        }
        _ => {
            let Some(item) = item else {
                return;
            };
            github_card(ui, draw, environment, root, slug, number, item, cache, now);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn github_card(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    environment: &EnvironmentId,
    root: &Path,
    slug: &str,
    number: u64,
    item: &GhItem,
    cache: &mut GithubCache,
    now: u64,
) {
    let theme = draw.theme;
    let listing = if item.pull.is_some() {
        GhListing::Pulls
    } else {
        GhListing::Issues
    };
    let nav_item = NavItem::GitHubItem(environment.clone(), root.to_path_buf(), listing, number);
    let loaded = cache
        .get(ui.ctx(), draw.state, environment, root, listing, number)
        .is_some();
    let thread = cache
        .thread
        .as_ref()
        .filter(|_| loaded)
        .and_then(|r| r.as_ref().ok());
    let title_r = egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(&item.title)
                        .font(theme::bold(14.))
                        .line_height(Some(20.)),
                )
                .sense(Sense::click())
                .wrap(),
            )
        })
        .inner;
    a11y::button_for(&title_r, "Show", &item.title);
    if title_r.clicked() {
        draw.out.push(Msg::OpenRow {
            item: nav_item,
            how: None,
            take_keys: true,
        });
    }
    ui.horizontal(|ui| {
        ui.add_space(8.);
        ui.add(
            egui::Label::new(
                RichText::new(format!("{slug}#{number}"))
                    .monospace()
                    .size(12.)
                    .color(theme.var("--text-3")),
            )
            .truncate(),
        );
    });
    let (word, tone) = gh_state(item);
    rows::fact_badge(ui, draw, "State", word, tone, None, false);
    let when = |at: &str| parse_utc(at).map(|ms| ago(now.saturating_sub(ms)));
    let opened = when(&item.created_at).map_or_else(
        || format!("@{}", item.author),
        |w| format!("@{}, {w}", item.author),
    );
    rows::fact(ui, draw, "Opened by", &opened);
    if item.updated_at != item.created_at
        && let Some(updated) = when(&item.updated_at)
    {
        rows::fact(ui, draw, "Updated", &updated);
    }
    if let Some(pull) = &item.pull {
        rows::fact(
            ui,
            draw,
            "Branch",
            &format!("{} → {}", pull.head, pull.base),
        );
        let files = match pull.changed_files {
            1 => "1 file".into(),
            n => format!("{n} files"),
        };
        rows::fact(
            ui,
            draw,
            "Changes",
            &format!("+{} −{} · {files}", pull.additions, pull.deletions),
        );
        if pull.review.is_some() || !pull.requested.is_empty() {
            let (r_word, r_tone) = gh_review(pull.review);
            let req = (!pull.requested.is_empty()).then(|| {
                let list = pull
                    .requested
                    .iter()
                    .map(|n| format!("@{n}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("Requested: {list}")
            });
            rows::fact_badge(ui, draw, "Review", r_word, r_tone, req.as_deref(), false);
        }
        if let Some(t) = thread {
            if t.state == "open"
                && !t.item.draft
                && let Some(merge) = &t.merge
            {
                let (label, tone, note) = merge_badge(merge);
                rows::fact_badge(ui, draw, "Merge", label, tone, note, false);
            }
            let (unresolved, total) = cache.reviews;
            if total > 0 {
                let (label, tone) = if unresolved == 0 {
                    ("All resolved".to_owned(), "done")
                } else {
                    (format!("{unresolved} unresolved"), "wait")
                };
                rows::fact_badge(
                    ui,
                    draw,
                    "Threads",
                    &label,
                    tone,
                    Some(&format!("{total} total")),
                    false,
                );
            }
        }
        if pull.checks.standing().is_some() {
            rows::row_from(ui, theme, crate::tokens::space::BASE, "Checks", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    for (icon, tone, count) in [
                        (Icon::Check, "--done", pull.checks.passed),
                        (Icon::X, "--fail", pull.checks.failed),
                        (Icon::Loader, "--run", pull.checks.pending),
                    ] {
                        let (rect, _) = ui.allocate_exact_size(vec2(12., 12.), Sense::hover());
                        draw.pictures.icon(ui, icon, rect, theme.var(tone));
                        ui.label(
                            RichText::new(count.to_string())
                                .size(13.)
                                .color(theme.var("--text")),
                        );
                    }
                });
            });
            if !pull.checks.failing.is_empty() {
                let checks_url = format!("{}/checks", item.url.trim_end_matches('/'));
                for name in &pull.checks.failing {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.;
                        ui.add_space(crate::tokens::space::BASE + rows::KEY + 8.);
                        let (rect, _) = ui.allocate_exact_size(vec2(12., 12.), Sense::hover());
                        draw.pictures.icon(ui, Icon::X, rect, theme.var("--fail"));
                        ui.add_space(4.);
                        let r = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(name).size(12.).color(theme.var("--fail")),
                                )
                                .truncate()
                                .sense(Sense::click()),
                            )
                            .on_hover_text(format!("{name}\nRead the check's log"));
                        a11y::button_for(&r, "Read check log", name);
                        if r.clicked() {
                            let tab = thread.and_then(|t| {
                                t.checks.iter().find(|c| &c.name == name).and_then(|c| {
                                    Tab::check_log(
                                        environment.clone(),
                                        root.to_path_buf(),
                                        number,
                                        c,
                                    )
                                })
                            });
                            if let Some(thing) = tab {
                                draw.out.push(Msg::Show {
                                    thing,
                                    place: None,
                                    how: None,
                                });
                            } else {
                                draw.out.push(Msg::OpenLink {
                                    environment: environment.clone(),
                                    url: checks_url.clone(),
                                    modifier: false,
                                });
                            }
                        }
                    });
                }
            }
        }
    }
    if !item.labels.is_empty() {
        let names = item
            .labels
            .iter()
            .map(|l| l.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        rows::fact(ui, draw, "Labels", &names);
    }
    if !item.assignees.is_empty() {
        let list = item
            .assignees
            .iter()
            .map(|n| format!("@{n}"))
            .collect::<Vec<_>>()
            .join(", ");
        rows::fact(ui, draw, "Assignees", &list);
    }
    if let Some(milestone) = &item.milestone {
        rows::fact(ui, draw, "Milestone", milestone);
    }
    if let Some(thread) = thread
        && !thread.body.body.trim().is_empty()
    {
        divider(ui, theme, 8.);
        section_label(ui, theme, "Description");
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(8, 0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let mut rect = ui.available_rect_before_wrap();
                if !cache.expanded {
                    rect.set_height(136.);
                }
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                child.shrink_clip_rect(rect);
                markdown(&mut child, &thread.body.body, draw);
                let full = child.min_rect().height();
                rect.set_height(if cache.expanded { full } else { full.min(136.) });
                ui.advance_cursor_after_rect(rect);
                if full > 136. {
                    toggle(ui, draw, &mut cache.expanded, "Show full description");
                }
            });
    }
}

fn reading(ui: &mut Ui, theme: &theme::Theme, text: &str, tone: &str) {
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(12.).color(theme.var(tone)));
        });
}

pub(super) fn review_counts(thread: &Thread) -> (usize, usize) {
    let mut seen = std::collections::HashSet::new();
    let open = thread
        .posts()
        .filter_map(|p| p.thread.as_ref())
        .filter(|t| seen.insert(t.id.as_str()) && !t.resolved)
        .count();
    (open, seen.len())
}

pub(super) fn merge_badge(
    merge: &tsumugi_model::github::Merge,
) -> (&'static str, &'static str, Option<&'static str>) {
    if merge.conflicting {
        ("Conflicts", "fail", None)
    } else if let Some(method) = merge.auto {
        ("Auto-merge", "coord", Some(method.label()))
    } else if merge.may_merge() {
        ("Ready", "done", None)
    } else {
        ("Blocked", "wait", None)
    }
}

pub(super) fn gh_status_letter(status: &str) -> &'static str {
    match status {
        "added" => "A",
        "removed" => "D",
        "renamed" => "R",
        _ => "M",
    }
}

fn outcome_glyph(outcome: Outcome) -> (&'static str, Icon) {
    let icon = match outcome {
        Outcome::Failed => Icon::X,
        Outcome::Pending => Icon::Loader,
        Outcome::Passed => Icon::Check,
        Outcome::Skipped => Icon::SquareMinus,
    };
    (tsumugi_core::tone::check(outcome).class(), icon)
}

fn gh_state(item: &GhItem) -> (&'static str, &'static str) {
    let stage = item.pull_stage(PullState::Open).unwrap_or(PullStage::Open);
    (
        tsumugi_core::pull_change::stage_label(stage),
        tsumugi_core::tone::pull_stage(stage).class(),
    )
}

fn gh_review(review: Option<Review>) -> (&'static str, &'static str) {
    let (word, tone) = tsumugi_core::tone::review(review);
    (word, tone.class())
}

pub(super) fn divider(ui: &mut Ui, theme: &theme::Theme, inset: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter().hline(
        rect.left() + inset..=rect.right() - inset,
        rect.center().y,
        (1., theme.var("--divider")),
    );
}

pub(super) fn toggle(ui: &mut Ui, draw: &mut Draw<'_>, open: &mut bool, more: &str) {
    let label = if *open { "Show less" } else { more };
    let font = FontId::proportional(12.);
    let width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), draw.theme.quiet)
        .size()
        .x;
    let (rect, r) = ui.allocate_exact_size(vec2(width + 16., 24.), Sense::click());
    a11y::button(&r, label);
    a11y::expanded(&r, || Some(*open));
    let ink = draw
        .theme
        .var(if r.hovered() { "--text" } else { "--text-3" });
    let icon = if *open {
        Icon::ChevronUp
    } else {
        Icon::ChevronDown
    };
    draw.pictures.icon(
        ui,
        icon,
        egui::Rect::from_center_size(rect.left_center() + vec2(6., 0.), vec2(12., 12.)),
        ink,
    );
    ui.painter().text(
        rect.left_center() + vec2(16., 0.),
        Align2::LEFT_CENTER,
        label,
        font,
        ink,
    );
    if r.clicked() {
        *open = !*open;
    }
}

pub(super) fn section_label(ui: &mut Ui, theme: &theme::Theme, title: &str) {
    ui.add_space(crate::tokens::space::LG);
    ui.horizontal(|ui| {
        ui.add_space(8.);
        ui.label(
            RichText::new(title)
                .font(theme::bold(12.))
                .color(theme.var("--text-3")),
        );
    });
    super::after_heading(ui);
}

fn badge_chip(ui: &mut Ui, theme: &theme::Theme, text: &str) {
    egui::Frame::NONE
        .stroke((1., theme.var("--line-strong")))
        .corner_radius(4.)
        .inner_margin(egui::Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .font(FontId::proportional(11.))
                    .color(theme.var("--text-2")),
            );
        });
}

/// Renders a coloured pill badge, matching `.state-badge`.
pub(super) fn state_badge(ui: &mut Ui, theme: &theme::Theme, text: &str, tone: &str) {
    let (ink_var, tint_var) = match tone.rsplit(' ').next().unwrap_or("") {
        "run" | "working" => ("--run", "--run-tint"),
        "wait" | "waiting" => ("--wait", "--wait-tint"),
        "done" => ("--done", "--done-tint"),
        "fail" | "error" => ("--fail", "--fail-tint"),
        "coord" => ("--coord", "--coord-tint"),
        "dropped" => ("--dropped", "--dropped-tint"),
        _ => ("--text-2", "--raised"),
    };
    let ink = theme.var(ink_var);
    let fill = theme.var(tint_var);
    let galley = theme::line(
        ui.painter(),
        text,
        FontId::proportional(12.),
        ink,
        ui.available_width() - 20.,
    );
    let size = vec2(galley.size().x + 20., crate::tokens::height::FACT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect.shrink2(vec2(2., 1.)), crate::tokens::radius::LG, fill);
    ui.painter().galley(
        pos2(rect.left() + 10., rect.center().y - galley.size().y / 2.),
        galley,
        ink,
    );
}

#[test]
fn the_session_title_names_a_bot_only_when_it_differs() {
    assert_eq!(session_title("Review", None), "Review");
    assert_eq!(session_title("Review", Some("Review")), "Review");
    assert_eq!(session_title("Fix", Some("Review")), "Fix · Bot: Review");
}
