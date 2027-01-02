//! Rows and actions are indexed by the core, including folded sections.
use crate::theme::ScrollExt;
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
    details::{self as d, Component, Entry, Listing, Scroll},
    effect::Effect,
    msg::Msg,
    tree::nav::Item,
};
use tsumugi_model::{github::Listing as GhListing, time::now_ms, usage::Severity};
use tsumugi_protocol::{Answer, Ask, GitOp, ReadinessRead};

mod auto_nudge;
mod commit;
mod extras;
mod log;
mod machine;
mod model;
mod panels;
pub(crate) mod rows;
#[cfg(test)]
mod tests;

#[derive(Default)]
struct Stage {
    previous: extras::Previous,
    scroll: Option<Scroll>,
    cursor: Option<(usize, usize)>,
    readiness: Option<Checks>,
    snapshots: panels::SnapshotPanel,
    github: panels::GithubCache,
    issue: crate::issues::Overview,
    description_unfolded: bool,
    message: commit::Expansion,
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
            .show_separator_line(false)
            .exact_size(width)
            .frame(
                egui::Frame::NONE
                    .inner_margin(egui::Margin::ZERO)
                    .fill(draw.theme.var("--panel")),
            )
            .show(ui, |ui| {
                // Keep oversized descendants out of the right panel's minimum size.
                let rect = ui.available_rect_before_wrap();
                let mut content = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                content.shrink_clip_rect(rect);
                self.panel(&mut content, draw);
                ui.take_available_space();
            });
        crate::shell::splitter(ui, panel.response.rect, Side::Details, draw);
    }
}

/// The sides of what the panel lists, with room for its scroll bar.
const SIDES: egui::Margin = egui::Margin {
    left: 8,
    right: 12,
    top: 0,
    bottom: 0,
};

fn github_part(component: Component) -> bool {
    matches!(
        component,
        Component::Github
            | Component::GithubShow
            | Component::GithubOpen
            | Component::GithubStart
            | Component::GithubConversation
            | Component::GithubFiles
            | Component::GithubChecks
    )
}

impl Stage {
    fn panel(&mut self, ui: &mut Ui, draw: &mut Draw<'_>) {
        let state = draw.state;
        let details = &state.view.details;
        let shown = &details.shown;
        let work = shown.joined(&state.hosts, &state.readings);
        let now = now_ms();
        let tab = details.drill.tab();
        let subject = egui::Id::unique((
            shown.subject(),
            &shown.session,
            &shown.worktree,
            &shown.environment,
            shown.issue_id(),
        ));
        let tabs = shown.surface().tabs;
        if tabs.len() > 1 {
            crate::tabs::baseline(ui, ui.available_rect_before_wrap(), draw.theme);
            let hidden = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;
            let strip = ScrollArea::horizontal().scroll_bar_visibility(hidden);
            let sides = egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8, 0));
            sides.show(ui, |ui| {
                strip.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.;
                        ui.set_height(crate::tokens::height::TAB_BAR);
                        ui.add_space(2.);
                        let mut strip = crate::motion::Selection::new(
                            ui,
                            "details-tabs",
                            subject,
                            draw.state.view.config.settings.smooth_selection,
                        );
                        for (i, t) in tabs.iter().enumerate() {
                            let on = i == tab;
                            let r = sheet(ui, draw, t, on).on_hover_text(format!(
                                "{} ({})",
                                t.title,
                                i + 1
                            ));
                            a11y::tab(&r, on, &t.title);
                            if on {
                                strip.underline(
                                    ui,
                                    subject.with(i),
                                    r.rect,
                                    draw.theme.var("--text"),
                                    false,
                                );
                            }
                            if r.clicked() {
                                draw.out
                                    .extend([Msg::Focus(Area::Details), Msg::DetailsTab(i)])
                            }
                            if on && self.cursor.map(|x| x.0) != Some(tab) {
                                r.scroll_to_me(None)
                            }
                        }
                    });
                })
            });
            ui.add_space(4.);
        }
        let list = d::list(details, work);
        let selected = list.as_ref().and_then(|l| details.drill.selected(l));
        let item = selected.and_then(|i| match list.as_ref()? {
            Listing::Entries(rows) => rows.get(i).map(|row| egui::Id::unique(row.key())),
            Listing::Files(files) => files.get(i).map(|file| egui::Id::unique(&file.path)),
            Listing::Log(log) => log.get(i).map(|commit| egui::Id::unique(&commit.id)),
            _ => None,
        });
        let next = (tab, selected.unwrap_or(usize::MAX));
        let follow = self.cursor != Some(next);
        self.cursor = Some(next);
        let parts = d::parts(details, work);
        let gauges = if parts.iter().any(|p| p.placed.component.gauge().is_some()) {
            d::usage(details, work, now)
        } else {
            Vec::new()
        };
        let meters = d::meters(details)
            .zip(work.and_then(|w| w.details.system.as_ref()))
            .map(|(m, system)| d::system_gauges(system, &m))
            .unwrap_or_default();
        let target = if parts.iter().any(|p| github_part(p.placed.component)) {
            match &shown.selected {
                Some(Item::GitHubItem(env, root, listing, number)) => {
                    Some((env.clone(), root.clone(), *listing, *number))
                }
                _ => d::branch_pull(details, work.as_deref()).map(|(root, number)| {
                    (shown.environment.clone(), root, GhListing::Pulls, number)
                }),
            }
        } else {
            None
        };
        let sole = sole_body_part(&parts);
        let (body, foot) = visible_runs(parts, &gauges, &meters, target.is_some());
        let readings = Readings {
            gauges: &gauges,
            meters: &meters,
            left: state.view.config.settings.usage_left,
        };
        let github = |ui: &mut Ui,
                      draw: &mut Draw<'_>,
                      placed: &d::Placed,
                      cache: &mut panels::GithubCache| {
            if let Some((env, root, listing, number)) = &target {
                panels::github_component(
                    ui,
                    draw,
                    placed.component,
                    placed,
                    env,
                    root,
                    *listing,
                    *number,
                    cache,
                    now,
                );
            }
        };
        if !foot.is_empty() {
            let max_height = ui.available_height() * 0.35;
            let foot_panel = egui::Panel::bottom("details-foot")
                .resizable(false)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                    top: 10,
                    bottom: 12,
                    ..SIDES
                }))
                .show(ui, |ui| {
                    let _selection = crate::motion::Selection::new(
                        ui,
                        "details-foot",
                        subject.with(tab),
                        draw.state.view.config.settings.smooth_selection,
                    )
                    .with_item(item);
                    readings.show(ui, draw, &foot, |ui, draw, part| {
                        if part.placed.component == Component::Section {
                            section(ui, draw, &part.placed);
                        } else if part.placed.component.is_github()
                            && part.placed.component.is_button()
                        {
                            github(ui, draw, &part.placed, &mut self.github);
                        } else if github_part(part.placed.component) {
                            // It scrolls at the panel's edge, past the foot's sides.
                            let room = ui.available_rect_before_wrap();
                            let mut wide = room;
                            wide.min.x -= SIDES.leftf();
                            wide.max.x += SIDES.rightf();
                            let mut child = ui.new_child(
                                egui::UiBuilder::new()
                                    .id_salt(("github-foot", part.placed.component))
                                    .max_rect(wide),
                            );
                            ScrollArea::vertical()
                                .max_height(max_height)
                                .auto_shrink([false, true])
                                .content_margin(SIDES)
                                .show_scroll(&mut child, draw.theme, |ui| {
                                    github(ui, draw, &part.placed, &mut self.github);
                                });
                            ui.advance_cursor_after_rect(
                                room.with_max_y(child.min_rect().bottom()),
                            );
                        } else if part.placed.component == Component::HostProcesses {
                            let host_proc = work
                                .and_then(|w| w.details.system.as_ref())
                                .and_then(|s| s.host_processes.as_ref());
                            panels::host_processes(ui, draw, host_proc);
                        } else {
                            if part.placed.component == Component::Session {
                                panels::session_head(
                                    ui,
                                    draw,
                                    details,
                                    work,
                                    now,
                                    &mut self.previous,
                                    !part.rows.is_empty(),
                                );
                            }
                            rows::part(ui, draw, part, selected, follow, now)
                        }
                    });
                });
            let rect = foot_panel.response.rect;
            ui.painter().hline(
                rect.x_range(),
                rect.top() + 0.5,
                (1., draw.theme.var("--divider")),
            );
        }
        let h = ui.available_height();
        ScrollArea::vertical()
            .id_salt(("details", tab, &shown.session, &shown.worktree, &shown.environment, shown.issue_id()))
            .auto_shrink([false, false])
            .content_margin(egui::Margin { bottom: 8, ..SIDES })
            .show_scroll(ui, draw.theme, |ui| {
                ui.spacing_mut().item_spacing.y = crate::tokens::space::SM;
                ui.set_max_width(ui.available_width());
                let _selection = crate::motion::Selection::new(
                    ui,
                    "details-body",
                    subject.with(tab),
                    draw.state.view.config.settings.smooth_selection,
                ).with_item(item);
                let scroll = self.scroll.take();
                match scroll {
                    Some(Scroll::Top) => ui.scroll_to_cursor(Some(egui::Align::Min)),
                    Some(Scroll::Down) => ui.scroll_with_delta(egui::vec2(0., -24.)),
                    Some(Scroll::Up) => ui.scroll_with_delta(egui::vec2(0., 24.)),
                    Some(Scroll::HalfDown) => ui.scroll_with_delta(egui::vec2(0., -h / 2.)),
                    Some(Scroll::HalfUp) => ui.scroll_with_delta(egui::vec2(0., h / 2.)),
                    _ => (),
                }
                let opened = details.drill.commit();
                let expanded = self.message.for_target(opened.map(|c| c.id.as_str()));
                if details.drill.shows_row() || details.drill.spot().is_some() {
                    commit::back(ui, draw, details.drill.spot());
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
                    let view = d::repository(details, work);
                    if let Some(c) = opened
                        && matches!(details.drill.spot(), Some(tsumugi_model::repository::Spot::Files(_)))
                    {
                        commit::show(ui, draw, work, c, view.as_ref().and_then(|v| v.revision.as_ref()), expanded);
                    } else if opened.is_none() && let Some(revision) = view.as_ref().and_then(|v|v.revision.as_ref()) {
                        panels::revision_description(ui,draw,revision,&mut self.description_unfolded);
                    }
                    if let Some(v) = view {
                        match v.listing {
                            Listing::Files(files) => {
                                if opened.is_some() {
                                    panels::divider(ui,draw.theme,8.);
                                    panels::section_label(ui,draw.theme,&format!("Files ({})", files.len()));
                                }
                                if files.is_empty() {
                                    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8,4)).show(ui,|ui| {
                                        ui.label(RichText::new("No changes").size(12.).color(draw.theme.var("--text-3")));
                                    });
                                }
                                for (i, f) in files.iter().enumerate() {
                                    let line = rows::file(draw, f);
                                    rows::click(ui, draw, i, line, selected, follow)
                                }
                            }
                            Listing::Log(log) => {
                                log::show(ui, draw, log.iter().enumerate(), selected, follow);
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
                                    crate::review::plain_line(ui, l, draw.theme);
                                }
                            }
                            Listing::Error(e) => {
                                ui.label(RichText::new(e).color(draw.theme.var("--fail")));
                            }
                            _ => (),
                        }
                    }
                } else {
                    if tab == 0 && shown.subject() == d::Subject::LocalIssue {
                        if let Some(issue) = work.as_deref().and_then(|w| shown.issue(w)) {
                            egui::Frame::NONE
                                .inner_margin(egui::Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 6.;
                                    self.issue.show(ui, draw, &shown.environment, &issue);
                                });
                        } else {
                            ui.label("Issue unavailable");
                        }
                        return;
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
                    readings.show(ui, draw, &body, |ui, draw, p| {
                        let mut skip_rows = false;
                        match p.placed.component {
                            Component::Bot => panels::bot_head(ui, draw, details, work, now, &mut self.previous),
                            Component::Project => panels::project_head(ui, draw, details, work),
                            Component::Environment => {
                                machine::card(ui, draw, &shown.environment, now);
                            }
                            Component::EnvironmentWaiting => {
                                crate::machines::unsettled::show(ui, draw, &shown.environment);
                            }
                            Component::EnvironmentRetry
                            | Component::EnvironmentPair
                            | Component::EnvironmentSettings => {
                                // Drawn together, where the first of them stands.
                                let of = |c| body.iter().flatten().flatten().find(|p| p.placed.component == c);
                                let all = machine::BUTTONS.map(of);
                                let first = all.iter().flatten().map(|p| p.at).min();
                                let own = machine::BUTTONS.iter().position(|c| *c == p.placed.component);
                                let lead = all.iter().position(|q| q.is_some_and(|q| Some(q.at) == first));
                                if own == lead {
                                    machine::buttons(ui, draw, &shown.environment, all.map(|q| q.map(|q| &q.placed)));
                                }
                                skip_rows = true;
                            }
                            Component::Profiles => {
                                rows::part(ui, draw, p, selected, follow, now);
                                let folded = matches!(p.rows.first(), None | Some(Entry::Heading { folded: true, .. }));
                                if !folded {
                                    extras::agents(ui, draw, now);
                                }
                                skip_rows = true;
                            }
                            Component::Session => {
                                panels::session_head(ui, draw, details, work, now, &mut self.previous, !p.rows.is_empty());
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
                                    && shown.worktree.as_ref() == Some(&read.worktree)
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
                                section(ui, draw, &p.placed);
                                skip_rows = true;
                            }
                            Component::Timeline => {
                                // Beside other parts an empty one takes no room, as they take none.
                                skip_rows = p.rows.is_empty();
                                if p.rows.is_empty() && sole && has_session {
                                    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8,0)).show(ui, |ui| {
                                        ui.label(
                                            RichText::new(
                                                "No timeline yet. A session's agent records the plan and progress of its work here as it goes.",
                                            )
                                            .size(13.).line_height(Some(20.8))
                                            .color(draw.theme.var("--text-3")),
                                        );
                                    });
                                }
                            }
                            Component::History => {
                                let read = work.is_some_and(|w| {
                                    w.past.listed.as_ref().is_some_and(|l| l.0.dir == shown.worktree)
                                });
                                if p.rows.is_empty() && sole && read {
                                    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8,0)).show(ui, |ui| {
                                        ui.label(
                                            RichText::new("No earlier conversations in this folder.")
                                                .size(13.).line_height(Some(20.8))
                                                .color(draw.theme.var("--text-3")),
                                        );
                                    });
                                }
                            }
                            Component::Changes => {
                                // How the branch stands comes before what the
                                // current change says.
                                let (branch, rest) = below_branch(p);
                                rows::part(ui, draw, &branch, selected, follow, now);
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
                                            .size(13.).line_height(Some(20.8))
                                            .color(draw.theme.var("--text-3")),
                                    );
                                } else if outside_git {
                                    ui.label(
                                        RichText::new("Not a Git repository")
                                            .size(13.).line_height(Some(20.8))
                                            .color(draw.theme.var("--text-3")),
                                    );
                                }
                                rows::part(ui, draw, &rest, selected, follow, now);
                                skip_rows = true;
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
                            c if github_part(c) => {
                                github(ui, draw, &p.placed, &mut self.github);
                                skip_rows = true;
                            }
                            _ => (),
                        }
                        if !skip_rows {
                            rows::part(ui, draw, p, selected, follow, now);
                        }
                    });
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

/// The rows of Changes that tell how the branch stands, and those after them.
fn below_branch(part: &d::Part) -> (d::Part, d::Part) {
    let (mut branch, mut rest) = (part.clone(), part.clone());
    let cards = part
        .rows
        .iter()
        .take_while(|e| matches!(e, Entry::Branch(_)));
    rest.rows = branch.rows.split_off(cards.count());
    rest.at += branch.rows.len();
    (branch, rest)
}

pub(crate) fn markdown(ui: &mut Ui, text: &str, draw: &mut Draw<'_>) {
    crate::markdown::show(ui, text, 13., draw)
}
/// A heading the user placed over what follows it.
fn section(ui: &mut Ui, draw: &Draw<'_>, placed: &d::Placed) {
    let Some(title) = &placed.title else {
        return;
    };
    ui.add_space(crate::tokens::space::LG);
    ui.horizontal(|ui| {
        ui.add_space(8.);
        let title = RichText::new(title).size(12.);
        ui.add(egui::Label::new(title.color(draw.theme.var("--text-2"))).truncate());
    });
    after_heading(ui);
}

/// Runs of lines of parts, as [`d::runs`] makes them.
type Runs = Vec<Vec<Vec<d::Part>>>;

/// Whether one part has a tab to itself, its foot aside.
fn sole_body_part(parts: &[d::Part]) -> bool {
    parts.iter().filter(|p| !p.foot).count() == 1
}

/// The parts of the body and of the foot that have something to draw.
fn visible_runs(
    parts: Vec<d::Part>,
    gauges: &[d::Gauge],
    meters: &[d::SystemGauge],
    has_github: bool,
) -> (Runs, Runs) {
    let mut runs = d::runs(parts);
    for run in &mut runs {
        for line in run.iter_mut() {
            line.retain(|p| {
                let c = p.placed.component;
                if c.meter().is_some() {
                    return meters.iter().any(|m| m.component == c);
                }
                if c.gauge().is_some() {
                    return d::gauges_for(c, gauges).next().is_some();
                }
                !p.foot
                    || !p.rows.is_empty()
                    || (has_github && github_part(c))
                    || matches!(c, Component::Section | Component::HostProcesses)
            });
        }
        run.retain(|line| !line.is_empty());
    }
    let (body, mut foot): (Runs, Runs) = runs
        .into_iter()
        .filter(|r| !r.is_empty())
        .partition(|r| !r[0][0].foot);
    if foot
        .iter()
        .flatten()
        .flatten()
        .all(|p| p.placed.component == Component::Section)
    {
        foot.clear();
    }
    (body, foot)
}

struct Readings<'a> {
    gauges: &'a [d::Gauge],
    meters: &'a [d::SystemGauge],
    left: bool,
}

impl Readings<'_> {
    fn show(
        &self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        runs: &Runs,
        mut other: impl FnMut(&mut Ui, &mut Draw<'_>, &d::Part),
    ) {
        for run in runs {
            let top = ui.cursor().top();
            for line in run {
                let mut paint = |ui: &mut Ui, p: &d::Part| {
                    let c = p.placed.component;
                    if let Some(g) = self.meters.iter().find(|m| m.component == c) {
                        let has = |word| g.class.split(' ').any(|c| c == word);
                        let (tone, high) = match () {
                            _ if has("warning") => ("--wait", true),
                            _ if has("critical") => ("--fail", true),
                            _ if has("gpu") => ("--usage-gpu", false),
                            _ if has("memory") => ("--usage-memory", false),
                            _ if has("storage") => ("--usage-storage", false),
                            _ => ("--usage-cpu", false),
                        };
                        let ink = (draw.theme.var(tone), high);
                        let said = (g.label, g.value.as_str(), g.note.as_str());
                        rows::gauge(ui, draw, Some(g.icon), said, g.used, ink);
                    } else if c.gauge().is_some() {
                        for g in d::gauges_for(c, self.gauges) {
                            limit(ui, draw, g, self.left);
                        }
                    } else {
                        other(ui, draw, p);
                    }
                };
                if line.len() > 1
                    && line.iter().any(|p| {
                        let c = p.placed.component;
                        c.meter().is_some() || c.gauge().is_some()
                    })
                {
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(16., 6.);
                        ui.columns(line.len(), |columns| {
                            for (ui, p) in columns.iter_mut().zip(line) {
                                paint(ui, p);
                            }
                        });
                    });
                } else if line
                    .iter()
                    .all(|p| p.placed.component.is_github() && p.placed.component.is_button())
                {
                    egui::Frame::NONE
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6., 6.);
                                for p in line {
                                    paint(ui, p);
                                }
                            });
                        });
                } else {
                    for p in line {
                        paint(ui, p);
                    }
                }
            }
            if !run[0][0].foot && ui.cursor().top() > top {
                ui.add_space(10.);
            }
        }
    }
}

/// How much of a limit or of the context is used.
fn limit(ui: &mut Ui, draw: &mut Draw<'_>, g: &d::Gauge, left: bool) {
    let tone = match g.severity {
        _ if g.context() => "--usage-context",
        Severity::Normal => "--run",
        Severity::Warning => "--wait",
        Severity::Critical => "--fail",
    };
    let ink = (draw.theme.var(tone), false);
    let value = g.shown(left);
    let said = (&*g.label, &*value, &*g.note);
    rows::gauge(ui, draw, None, said, g.used as f32, ink);
}

/// A sheet of the panel: its icon, and its name while it is the one shown.
/// One without an icon is told by its name.
fn sheet(ui: &mut Ui, draw: &mut Draw<'_>, tab: &d::DetailsTab, on: bool) -> egui::Response {
    const MARK: f32 = 13.;
    let theme = draw.theme;
    let icon = tab.icon();
    let ink = theme.var(if on { "--text" } else { "--text-2" });
    let name = (on || icon.is_none()).then(|| {
        let font = match on {
            true => crate::theme::bold(12.),
            false => egui::FontId::proportional(12.),
        };
        crate::theme::line(ui.painter(), &tab.title, font, ink, 160.)
    });
    let pad = if on || icon.is_none() { 10. } else { 7. };
    let mark = icon.map_or(0., |_| MARK);
    let gap = if icon.is_some() && name.is_some() {
        6.
    } else {
        0.
    };
    let text = name.as_ref().map_or(0., |n| n.size().x);
    let size = egui::vec2(2. * pad + mark + gap + text, crate::tokens::height::TAB_BAR);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    if !on && r.hovered() {
        ui.painter().rect_filled(rect, 0., theme.var("--track"));
    }
    let y = rect.center().y;
    if let Some(icon) = icon {
        let at = egui::pos2(rect.left() + pad + MARK / 2., y);
        let at = egui::Rect::from_center_size(at, egui::Vec2::splat(MARK));
        let ink = theme.var(if on { "--text" } else { "--text-3" });
        draw.pictures.icon(ui, icon, at, ink);
    }
    if let Some(name) = name {
        let at = egui::pos2(rect.left() + pad + mark + gap, y - name.size().y / 2.);
        ui.painter().galley(at, name, ink);
    }
    r
}

/// What the panel is about.
fn head(ui: &mut Ui, draw: &mut Draw<'_>, name: &str) {
    let (rect, r) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.), egui::Sense::hover());
    let ink = draw.theme.var("--text-2");
    let font = egui::FontId::proportional(12.);
    (draw.pictures.emoji).line(
        ui.painter(),
        rect.left_center() + egui::vec2(8., 0.),
        name,
        font,
        ink,
        (rect.width() - 16.).max(0.),
    );
    r.on_hover_text(name);
    if ui.layout().is_vertical() {
        after_heading(ui);
    }
}

fn after_heading(ui: &mut Ui) {
    ui.add_space((crate::tokens::space::MD - ui.spacing().item_spacing.y).max(0.));
}

#[test]
fn a_part_is_alone_in_its_tab_whatever_stands_in_the_foot() {
    let part = |component, foot| d::Part {
        placed: d::Placed::new(component),
        foot,
        place: 0,
        at: 0,
        rows: vec![],
        said: None,
    };
    let timeline = || part(Component::Timeline, false);
    assert!(sole_body_part(&[timeline()]));
    assert!(sole_body_part(&[
        timeline(),
        part(Component::WeekLimit, true)
    ]));
    assert!(!sole_body_part(&[
        part(Component::Session, false),
        timeline()
    ]));
}

#[test]
fn a_model_limit_moves_to_the_body_and_an_empty_machine_foot_disappears() {
    let part = |component, foot| d::Part {
        placed: d::Placed::new(component),
        foot,
        place: 0,
        at: 0,
        rows: vec![],
        said: None,
    };
    let gauges = [d::Gauge {
        kind: d::GaugeKind::Other,
        label: "Model".into(),
        used: 1,
        left: String::new(),
        note: String::new(),
        severity: Severity::Normal,
    }];
    let parts = vec![
        part(Component::ModelLimits, false),
        part(Component::Section, true),
        part(Component::GithubChecks, true),
        part(Component::Cpu, true),
        part(Component::WeekLimit, true),
    ];
    let (body, foot) = visible_runs(parts, &gauges, &[], false);
    assert!(foot.is_empty());
    assert_eq!(body[0][0][0].placed.component, Component::ModelLimits);
}
