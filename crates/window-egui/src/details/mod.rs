//! Rows and actions are indexed by the core, including folded sections.
use crate::{a11y, client::State, part::Part, sidebar::Draw};
use eframe::egui::{self, RichText, ScrollArea, Ui};
use std::{
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_core::{
    chrome::panels::layout::Side,
    content::Area,
    details::{self as d, Component, Entry, Key, Listing, Scroll},
    effect::Effect,
    msg::Msg,
    tree::nav::Item,
};
use tsumugi_model::{github::Listing as GhListing, time::now_ms, usage::Severity};
use tsumugi_protocol::{Answer, Ask, GitOp, ReadinessRead};

mod extras;
mod panels;
mod rows;
#[cfg(test)]
mod tests;

#[derive(Default)]
struct Stage {
    previous: extras::Previous,
    agents: extras::Agents,
    scroll: Option<Scroll>,
    cursor: Option<(usize, usize)>,
    readiness: Option<Checks>,
    snapshots: panels::SnapshotPanel,
    github: panels::GithubCache,
    description_unfolded: bool,
}
struct Checks {
    path: PathBuf,
    next: Instant,
    rx: mpsc::Receiver<Answer>,
    read: Option<ReadinessRead>,
}
pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}

impl Part for Stage {
    fn details(&self) -> bool {
        true
    }
    fn effect(&mut self, state: &State, e: Effect, _: &mut Vec<Msg>) -> Option<Effect> {
        match e {
            Effect::ScrollDetails(s) => self.scroll = Some(s),
            Effect::FocusTurnSnapshots => self.snapshots.focus_requested = true,
            Effect::Git {
                environment,
                worktree,
                op,
                prompt,
            } if state.reaches(&environment) => {
                let message = if let GitOp::Commit { message, .. } = &op {
                    Some(message.clone())
                } else {
                    None
                };
                let env = environment.clone();
                state.ask_in(
                    &env,
                    Ask::Git {
                        worktree: worktree.clone(),
                        op,
                    },
                    move |a| {
                        let mut out = Vec::new();
                        if let Some(message) = message {
                            out.push(match &a {
                                Answer::Failed { text } => Msg::CommitRefused {
                                    environment: environment.clone(),
                                    worktree: worktree.clone(),
                                    message,
                                    output: text.clone(),
                                },
                                _ => Msg::CommitMade {
                                    environment: environment.clone(),
                                    worktree: worktree.clone(),
                                },
                            });
                        }
                        if prompt {
                            out.push(Msg::PromptWent(matches!(
                                a,
                                Answer::Done | Answer::PullCreated { .. }
                            )))
                        }
                        match a {
                            Answer::Failed { text } => out.push(Msg::Notice(text)),
                            Answer::PullCreated { number, url } => {
                                out.push(Msg::PullCreated {
                                    environment,
                                    worktree,
                                    number,
                                });
                                out.push(Msg::Notice(format!(
                                    "Opened pull request #{number}: {url}"
                                )))
                            }
                            _ => (),
                        }
                        out
                    },
                );
            }
            other => return Some(other),
        }
        None
    }
    fn side(&mut self, ui: &mut Ui, draw: &mut Draw<'_>) {
        let panels = &draw.state.view.chrome.panels;
        if !panels.layout.show_details {
            return;
        }
        let width = panels.layout.drawn(panels.body).1 as f32;
        let panel = egui::Panel::right("details")
            .exact_size(width)
            .frame(egui::Frame::side_top_panel(ui.style()).fill(draw.theme.var("--side")))
            .show(ui, |ui| {
                self.panel(ui, draw);
            });
        let rect = panel.response.rect;
        let edge = ui
            .interact(
                rect.with_max_x(rect.left() + 3.)
                    .expand2(egui::vec2(3., 0.)),
                ui.scope_id().with("details-edge"),
                egui::Sense::drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if let Some(p) = edge.interact_pointer_pos() {
            if edge.drag_started() {
                draw.out.push(Msg::PanelDragStart {
                    side: Side::Details,
                    x: f64::from(p.x - edge.drag_delta().x),
                })
            }
            if edge.dragged() {
                draw.out.push(Msg::PanelDragMove { x: p.x.into() })
            }
        }
        if edge.drag_stopped() {
            draw.out.push(Msg::PanelDragEnd)
        }
    }
}

impl Stage {
    fn panel(&mut self, ui: &mut Ui, draw: &mut Draw<'_>) {
        let state = draw.state;
        let details = &state.view.details;
        let shown = &details.shown;
        let work = shown.joined(&state.hosts, &state.readings);
        let now = now_ms();
        let tab = details.drill.tab();
        let tabs = shown.surface().tabs;
        if tabs.len() > 1 {
            let hidden = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;
            let strip = ScrollArea::horizontal().scroll_bar_visibility(hidden);
            strip.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    for (i, t) in tabs.iter().enumerate() {
                        let on = i == tab;
                        let ink = draw.theme.var(if on { "--text" } else { "--text-3" });
                        let name = RichText::new(&*t.title).size(12.).color(ink);
                        let r = ui
                            .add(egui::Button::selectable(on, name))
                            .on_hover_text(format!("{} ({})", t.title, i + 1));
                        a11y::tab(&r, on, &t.title);
                        if r.clicked() {
                            draw.out
                                .extend([Msg::Focus(Area::Details), Msg::DetailsTab(i)])
                        }
                        if on && self.cursor.map(|x| x.0) != Some(tab) {
                            r.scroll_to_me(None)
                        }
                    }
                });
            });
            ui.separator();
        }
        let list = d::list(details, work);
        let selected = list.as_ref().and_then(|l| details.drill.selected(l));
        let next = (tab, selected.unwrap_or(usize::MAX));
        let follow = self.cursor != Some(next);
        self.cursor = Some(next);
        let parts = d::parts(details, work);
        if parts.iter().any(|p| p.foot) {
            egui::Panel::bottom("details-foot")
                .resizable(false)
                .show(ui, |ui| {
                    if let (Some(m), Some(system)) = (
                        d::meters(details),
                        work.and_then(|w| w.details.system.as_ref()),
                    ) {
                        let gauges = d::system_gauges(system, &m);
                        for pair in gauges.chunks(2) {
                            ui.columns(2, |ui| {
                                for (ui, g) in ui.iter_mut().zip(pair) {
                                    let tone = match g.class.rsplit(' ').next() {
                                        Some("warning") => "--wait",
                                        Some("critical") => "--fail",
                                        _ => "--run",
                                    };
                                    let ink = draw.theme.var(tone);
                                    let said = (g.label, g.value.as_str());
                                    rows::gauge(ui, draw, Some(g.icon), said, g.used, ink)
                                        .on_hover_text(&g.note);
                                }
                            });
                        }
                    }
                    let usage_left = state.view.config.settings.usage_left;
                    for g in d::usage(details, work, now) {
                        let ink = draw.theme.var(if g.context() {
                            "--usage-context"
                        } else {
                            match g.severity {
                                Severity::Normal => "--run",
                                Severity::Warning => "--wait",
                                Severity::Critical => "--fail",
                            }
                        });
                        let value = g.shown(usage_left);
                        rows::gauge(ui, draw, None, (&g.label, &value), g.used as f32, ink)
                            .on_hover_text(g.note);
                    }
                    for part in parts.iter().filter(|p| p.foot) {
                        if part.placed.component == Component::HostProcesses {
                            let host_proc = work
                                .and_then(|w| w.details.system.as_ref())
                                .and_then(|s| s.host_processes.as_ref());
                            panels::host_processes(ui, draw, host_proc);
                        } else {
                            rows::part(ui, draw, part, selected, follow, now)
                        }
                    }
                });
        }
        let h = ui.available_height();
        ScrollArea::vertical()
            .id_salt(("details", tab, &shown.session, &shown.worktree))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let scroll = self.scroll.take();
                match scroll {
                    Some(Scroll::Top) => ui.scroll_to_cursor(Some(egui::Align::Min)),
                    Some(Scroll::Down) => ui.scroll_with_delta(egui::vec2(0., -24.)),
                    Some(Scroll::Up) => ui.scroll_with_delta(egui::vec2(0., 24.)),
                    Some(Scroll::HalfDown) => ui.scroll_with_delta(egui::vec2(0., -h / 2.)),
                    Some(Scroll::HalfUp) => ui.scroll_with_delta(egui::vec2(0., h / 2.)),
                    _ => (),
                }
                if details.drill.shows_row() || details.drill.spot().is_some() {
                    let back_r = ui.button("← Back");
                    a11y::button(&back_r, "Back");
                    if back_r.clicked() {
                        draw.out.push(Msg::DetailsBack)
                    }
                    let session = d::shown_session(details, work.as_deref());
                    if let Some(n) = d::opened_note(details, work) {
                        panels::opened_note(ui, draw, &n, now);
                    }
                    if let Some(p) = d::opened_prompt(details, work) {
                        panels::opened_prompt(ui, draw, &p, now);
                    }
                    if let Some(p) = d::opened_process(details, work) {
                        panels::opened_process(ui, draw, &p, session, &shown.environment);
                    }
                    if let Some(a) = d::opened_agent(details, work) {
                        panels::opened_subagent(ui, draw, &a, now);
                    }
                    if let Some(t) = d::opened_task(details, work) {
                        panels::opened_task(ui, draw, &t);
                    }
                    if let Some(v) = d::repository(details, work) {
                        if let Some(revision) = &v.revision {
                            panels::revision_description(
                                ui,
                                draw,
                                revision,
                                &mut self.description_unfolded,
                            );
                        }
                        match v.listing {
                            Listing::Files(files) if files.is_empty() => {
                                ui.label(
                                    RichText::new("No changes")
                                        .size(12.)
                                        .color(draw.theme.var("--text-3")),
                                );
                            }
                            Listing::Files(files) => {
                                for (i, f) in files.iter().enumerate() {
                                    let line = rows::file(draw, f);
                                    rows::click(ui, draw, i, line, selected, follow)
                                }
                            }
                            Listing::Log(log) => {
                                for (i, c) in log.iter().enumerate() {
                                    let line =
                                        rows::commit(draw, &c.short, &c.subject, c.when.clone());
                                    rows::click(ui, draw, i, line, selected, follow)
                                }
                            }
                            Listing::Diff(lines) if lines.is_empty() => {
                                ui.label(
                                    RichText::new("No changes")
                                        .size(12.)
                                        .color(draw.theme.var("--text-3")),
                                );
                            }
                            Listing::Diff(lines) => {
                                for l in lines {
                                    crate::review::plain_line(ui, &l, draw.theme);
                                }
                            }
                            Listing::Error(e) => {
                                ui.label(RichText::new(e).color(draw.theme.var("--fail")));
                            }
                            _ => (),
                        }
                    }
                } else {
                    if tab == 0
                        && matches!(state.view.content.focus, Area::Sidebar | Area::Details)
                        && let Some(item) = tsumugi_core::sidebar::selected(&state.view)
                        && let Some(id) = issue_id(&item)
                        && let Some(issue) = work
                            .and_then(|w| w.tree.local_issues.iter().find(|i| i.id == id).cloned())
                    {
                        head(ui, draw, &issue.title);
                        rows::fact_badge(
                            ui,
                            draw,
                            "Status",
                            issue.state.word(),
                            issue_tone(issue.state),
                            None,
                            false,
                        );
                        if !issue.body.trim().is_empty() {
                            ui.add_space(4.);
                            markdown(ui, &issue.body, draw);
                        }
                        ui.separator();
                    }
                    let has_session = d::shown_session(details, work.as_deref()).is_some();
                    let wc = d::working_copy(details, work);
                    let outside_git = shown.worktree.as_ref().is_some_and(|path| {
                        work.as_deref().is_some_and(|w| {
                            tsumugi_core::tree::listed(Some(w))
                                .workspace_of(path)
                                .is_none()
                        })
                    });
                    for p in parts.iter().filter(|p| !p.foot) {
                        let mut skip_rows = false;
                        match p.placed.component {
                            Component::Bot => panels::bot_head(ui, draw, details, work, now, &mut self.previous),
                            Component::Project => panels::project_head(ui, draw, details, work),
                            Component::Environment => {
                                head(ui, draw, &state.name(&shown.environment));
                                let word = state.standing(&shown.environment).words();
                                let (word, tone) = if state.connected_in(&shown.environment) {
                                    (word, "done")
                                } else {
                                    (word, "fail")
                                };
                                rows::fact_badge(ui, draw, "Status", word, tone, None, false);
                                self.agents.show(ui,draw,now);
                            }
                            Component::Session => {
                                panels::session_head(ui, draw, details, work, now, &mut self.previous);
                            }
                            Component::Change => {
                                panels::change_line(ui, draw, details, work);
                                skip_rows = true;
                            }
                            Component::Readiness => self.checks(ui, draw),
                            Component::TurnSnapshots => {
 skip_rows = true;
                                if let Some(s) = d::shown_session(details, work.as_deref())
                                    && let Some(read) = work
                                        .and_then(|w| w.details.sessions.get(&s.id))
                                        .and_then(|sr| sr.turn_snapshots.as_ref())
                                    && !read.snapshots.is_empty() && shown.worktree.as_ref() == Some(&read.worktree)
                                {
                                    self.snapshots.show(
                                        ui,
                                        draw,
                                        s,
                                        read,
                                        &shown.environment,
                                        now,
                                        selected == Some(p.at),
                                        p.at,
                                    );
                                }
                            }
                            Component::HostProcesses => {
                                let host_proc = work
                                    .and_then(|w| w.details.system.as_ref())
                                    .and_then(|s| s.host_processes.as_ref());
                                panels::host_processes(ui, draw, host_proc);
                                skip_rows = true;
                            }
                            Component::Section => {
                                if let Some(title) = &p.placed.title {
                                    ui.add_space(4.);
                                    ui.horizontal(|ui| {
                                        ui.add_space(8.);
                                        ui.label(
                                            RichText::new(title)
                                                .font(crate::theme::bold(11.5))
                                                .color(draw.theme.var("--text-3")),
                                        );
                                    });
                                }
                                skip_rows = true;
                            }
                            Component::Timeline => {
                                if p.rows.is_empty() && has_session {
                                    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8,0)).show(ui, |ui| {
                                        ui.label(
                                            RichText::new(
                                                "No timeline yet. A session's agent records the plan and progress of its work here as it goes.",
                                            )
                                            .size(12.)
                                            .color(draw.theme.var("--text-3")),
                                        );
                                    });
                                    skip_rows = true;
                                }
                            }
                            Component::Changes => {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x=4.; ui.spacing_mut().button_padding.x=4.; for (label, k) in [
                                        (stage_label(ui.available_width()), Key::Stage),
                                        ("Stage all", Key::StageAll),
                                        ("Commit", Key::Commit),
                                        ("Diff", Key::OpenDiff),
                                    ] {
                                        let name=if matches!(k,Key::Stage) {"Stage / unstage"} else {label}; let r = ui.button(RichText::new(label).size(12.)).on_hover_text(name);
                                        a11y::button(&r, name);
                                        if r.clicked() {
                                            draw.out.push(Msg::DetailsKey(k))
                                        }
                                    }
                                });
                                if let Some(v) = &wc {
                                    if let Some(revision) = &v.revision {
                                        panels::revision_description(
                                            ui,
                                            draw,
                                            revision,
                                            &mut self.description_unfolded,
                                        );
                                    }
                                    match &v.listing {
                                        Listing::Error(e) => {
                                            ui.label(
                                                RichText::new(e)
                                                    .size(12.)
                                                    .color(draw.theme.var("--fail")),
                                            );
                                        }
                                        Listing::Files(files) if files.is_empty() => {
                                            ui.horizontal(|ui| {
                                                ui.add_space(8.);
                                                ui.label(
                                                    RichText::new("No changes")
                                                        .size(12.)
                                                        .color(draw.theme.var("--text-3")),
                                                );
                                            });
                                        }
                                        _ => {}
                                    }
                                } else if shown.worktree.is_none() {
                                    ui.label(
                                        RichText::new("Open a worktree to see it here")
                                            .size(12.)
                                            .color(draw.theme.var("--text-3")),
                                    );
                                } else if outside_git {
                                    ui.label(
                                        RichText::new("Not a Git repository")
                                            .size(12.)
                                            .color(draw.theme.var("--text-3")),
                                    );
                                }
                            }
                            Component::Log => {
                                let has_commits =
                                    p.rows.iter().any(|e| matches!(e, Entry::Commit(_)));
                                if !has_commits {
                                    if shown.worktree.is_none() {
                                        ui.label(
                                            RichText::new("Open a worktree to see it here")
                                                .size(12.)
                                                .color(draw.theme.var("--text-3")),
                                        );
                                    } else if outside_git && !d::shows(details, Component::Changes)
                                    {
                                        ui.label(
                                            RichText::new("Not a Git repository")
                                                .size(12.)
                                                .color(draw.theme.var("--text-3")),
                                        );
                                    }
                                }
                            }
                            c @ (Component::Github
                            | Component::GithubShow
                            | Component::GithubOpen
                            | Component::GithubStart
                            | Component::GithubConversation
                            | Component::GithubFiles
                            | Component::GithubChecks) => {
                                let target = match &shown.selected {
                                    Some(Item::GitHubItem(env, root, listing, number)) => {
                                        Some((env.clone(), root.clone(), *listing, *number))
                                    }
                                    _ => d::branch_pull(details, work.as_deref()).map(
                                        |(root, number)| {
                                            (
                                                shown.environment.clone(),
                                                root,
                                                GhListing::Pulls,
                                                number,
                                            )
                                        },
                                    ),
                                };
                                if let Some((env, root, listing, number)) = target {
                                    panels::github_component(
                                        ui,
                                        draw,
                                        c,
                                        &p.placed,
                                        &env,
                                        &root,
                                        listing,
                                        number,
                                        &mut self.github,
                                        now,
                                    );
                                }
                                skip_rows = true;
                            }
                            _ => (),
                        }
                        if !skip_rows {
                            rows::part(ui, draw, p, selected, follow, now);
                        }
                        ui.add_space(6.);
                    }
                }
                if matches!(scroll, Some(Scroll::Bottom)) {
                    ui.scroll_to_cursor(Some(egui::Align::Max))
                }
            });
    }

    fn checks(&mut self, ui: &mut Ui, draw: &mut Draw<'_>) {
        let state = draw.state;
        let details = &state.view.details;
        let Some(path) = details.shown.worktree.as_ref() else {
            return;
        };
        let work = details.shown.joined(&state.hosts, &state.readings);
        if !state.reaches(&details.shown.environment) || !d::has_readiness(work.as_deref(), path) {
            return;
        }
        let now = Instant::now();
        if self
            .readiness
            .as_ref()
            .is_none_or(|c| c.path != *path || now >= c.next)
        {
            let (tx, rx) = mpsc::channel();
            state.ask_in(
                &details.shown.environment,
                Ask::Readiness {
                    worktree: path.clone(),
                },
                move |answer| {
                    let _ = tx.send(answer);
                    vec![]
                },
            );
            let read = self
                .readiness
                .take()
                .filter(|c| c.path == *path)
                .and_then(|c| c.read);
            self.readiness = Some(Checks {
                path: path.clone(),
                next: now + Duration::from_secs(30),
                rx,
                read,
            });
        }
        if let Some(c) = &mut self.readiness {
            ui.ctx()
                .request_repaint_after(c.next.saturating_duration_since(now));
            if let Ok(Answer::Readiness(r)) = c.rx.try_recv() {
                c.read = Some(r)
            }
            if let Some(read) = c.read.clone() {
                let pull_thread =
                    d::branch_pull(details, work.as_deref()).and_then(|(root, number)| {
                        self.github
                            .get(
                                ui.ctx(),
                                state,
                                &details.shown.environment,
                                &root,
                                GhListing::Pulls,
                                number,
                            )
                            .and_then(|res| res.as_ref().ok())
                            .cloned()
                    });
                panels::readiness_rows(ui, draw, details, work, &read, pull_thread.as_ref());
            }
        }
    }
}

fn stage_label(width: f32) -> &'static str {
    if width < 320. {
        "Stage"
    } else {
        "Stage / unstage"
    }
}

fn issue_tone(state: tsumugi_model::LocalIssueState) -> &'static str {
    use tsumugi_model::LocalIssueState;
    match state {
        LocalIssueState::Running | LocalIssueState::Starting | LocalIssueState::Queued => "run",
        LocalIssueState::Waiting => "wait",
        LocalIssueState::Done => "done",
        LocalIssueState::Failed => "fail",
        LocalIssueState::Open | LocalIssueState::Closed | LocalIssueState::Cancelled => "idle",
    }
}

pub(crate) fn markdown(ui: &mut Ui, text: &str, draw: &mut Draw<'_>) {
    crate::markdown::show(ui, text, 13., draw)
}
fn issue_id(item: &Item) -> Option<&str> {
    match item.own() {
        Item::LocalIssue(_, _, id) | Item::Task(_, id) => Some(id),
        _ => None,
    }
}
/// What the panel is about.
fn head(ui: &mut Ui, draw: &mut Draw<'_>, name: &str) {
    let (rect, r) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.), egui::Sense::hover());
    let ink = draw.theme.var("--text");
    let font = crate::theme::bold(15.);
    (draw.pictures.emoji).line(
        ui.painter(),
        rect.left_center(),
        name,
        font,
        ink,
        rect.width(),
    );
    r.on_hover_text(name);
}
