//! Rows and actions are indexed by the core, including folded sections.
use crate::{client::State, part::Part, pictures::Portrait, sidebar::Draw};
use eframe::egui::{self, ScrollArea, Ui};
use std::{
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_core::{
    chrome::panels::layout::Side,
    content::Area,
    details::{self as d, Component, Key, Listing, Scroll},
    effect::Effect,
    msg::Msg,
    tree::nav::Item,
};
use tsumugi_model::{time::now_ms, usage::Severity};
use tsumugi_protocol::{Answer, Ask, GitOp, ReadinessRead};

mod rows;
#[cfg(test)]
mod tests;
#[derive(Default)]
struct Stage {
    scroll: Option<Scroll>,
    cursor: Option<(usize, usize)>,
    readiness: Option<Checks>,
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
            Effect::Git {
                environment,
                worktree,
                op,
                prompt,
            } if environment == state.hosts.environment => {
                let message = if let GitOp::Commit { message, .. } = &op {
                    Some(message.clone())
                } else {
                    None
                };
                state.ask(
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
                        let name = egui::RichText::new(&*t.title).size(12.).color(ink);
                        let r = ui
                            .add(egui::Button::selectable(on, name))
                            .on_hover_text(format!("{} ({})", t.title, i + 1));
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
                    for g in d::usage(details, work, now_ms()) {
                        let ink = draw.theme.var(match g.severity {
                            Severity::Normal => "--run",
                            Severity::Warning => "--wait",
                            Severity::Critical => "--fail",
                        });
                        let value = g.shown(false);
                        rows::gauge(ui, draw, None, (&g.label, &value), g.used as f32, ink)
                            .on_hover_text(g.note);
                    }
                    for part in parts.iter().filter(|p| p.foot) {
                        rows::part(ui, draw, part, selected, follow, now_ms())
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
                    if ui.button("← Back").clicked() {
                        draw.out.push(Msg::DetailsBack)
                    }
                    if let Some(n) = d::opened_note(details, work) {
                        markdown(ui, &n.body, draw)
                    }
                    if let Some(p) = d::opened_prompt(details, work) {
                        markdown(ui, &p.text, draw)
                    }
                    if let Some(p) = d::opened_process(details, work) {
                        ui.monospace(p.command);
                    }
                    if let Some(a) = d::opened_agent(details, work) {
                        ui.strong(d::agent_title(&a));
                        markdown(ui, &a.description, draw)
                    }
                    if let Some(t) = d::opened_task(details, work) {
                        ui.strong(t.task.title);
                        for text in [t.task.description, t.task.note].into_iter().flatten() {
                            markdown(ui, &text, draw)
                        }
                    }
                    if let Some(v) = d::repository(details, work) {
                        match v.listing {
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
                            Listing::Diff(lines) => {
                                for l in lines {
                                    crate::review::plain_line(ui, &l, draw.theme);
                                }
                            }
                            Listing::Error(e) => {
                                ui.label(e);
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
                        ui.label(issue.state.word());
                        markdown(ui, &issue.body, draw);
                        ui.separator();
                    }
                    for p in parts.iter().filter(|p| !p.foot) {
                        match p.placed.component {
                            Component::Bot => {
                                if let Some(bot) = work.as_ref().and_then(|w| shown.bot(w)) {
                                    ui.horizontal(|ui| {
                                        let (rect, _) = ui.allocate_exact_size(
                                            egui::Vec2::splat(28.),
                                            egui::Sense::hover(),
                                        );
                                        draw.pictures.portrait(
                                            ui,
                                            state,
                                            &Portrait::new(&shown.environment, bot),
                                            draw.theme,
                                            rect,
                                        );
                                        head(ui, draw, &bot.name);
                                    });
                                    markdown(ui, &bot.description, draw);
                                }
                            }
                            Component::Project => {
                                if let Some(project) = work.as_ref().and_then(|w| shown.project(w))
                                {
                                    head(ui, draw, &project.name);
                                    markdown(ui, &project.description, draw)
                                }
                            }
                            Component::Environment => {
                                head(ui, draw, &state.name(&shown.environment));
                                ui.label(if state.connected() {
                                    "Connected"
                                } else {
                                    "Disconnected"
                                });
                            }
                            Component::Session => {
                                if let Some(s) = d::shown_session(details, work.as_deref()) {
                                    head(ui, draw, &s.name);
                                    let status = tsumugi_core::standing::of(s, None);
                                    ui.colored_label(draw.theme.tone(status.tone), status.word)
                                        .on_hover_text(status.tip);
                                    for f in d::overview_facts(
                                        s,
                                        &d::stats(details, work).unwrap_or_default(),
                                        s.last_input_ms,
                                        now_ms(),
                                        None,
                                    ) {
                                        rows::fact(ui, draw, f.label, &f.value);
                                    }
                                }
                                if let Some(path) = &shown.worktree {
                                    let home = &state.view.picker.home;
                                    let path = path.strip_prefix(home).map_or_else(
                                        |_| path.display().to_string(),
                                        |rest| format!("~/{}", rest.display()),
                                    );
                                    rows::fact(ui, draw, "Folder", &path);
                                }
                            }
                            Component::Readiness => self.checks(ui, state),
                            Component::Changes => {
                                ui.horizontal_wrapped(|ui| {
                                    for (label, k) in [
                                        ("Stage / unstage", Key::Stage),
                                        ("Stage all", Key::StageAll),
                                        ("Commit", Key::Commit),
                                        ("Diff", Key::OpenDiff),
                                    ] {
                                        if ui.button(label).clicked() {
                                            draw.out.push(Msg::DetailsKey(k))
                                        }
                                    }
                                });
                            }
                            _ => (),
                        }
                        rows::part(ui, draw, p, selected, follow, now_ms());
                        ui.add_space(6.);
                    }
                }
                if matches!(scroll, Some(Scroll::Bottom)) {
                    ui.scroll_to_cursor(Some(egui::Align::Max))
                }
            });
    }
    fn checks(&mut self, ui: &mut Ui, state: &State) {
        let details = &state.view.details;
        let Some(path) = details.shown.worktree.as_ref() else {
            return;
        };
        let work = details.shown.joined(&state.hosts, &state.readings);
        if details.shown.environment != state.hosts.environment
            || !d::has_readiness(work.as_deref(), path)
        {
            return;
        }
        let now = Instant::now();
        if self
            .readiness
            .as_ref()
            .is_none_or(|c| c.path != *path || now >= c.next)
        {
            let (tx, rx) = mpsc::channel();
            state.ask(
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
            if let Some(read) = &c.read {
                let report = d::readiness(details, work, read, None);
                if let Some((_, title)) = report.summary_with_warnings(read.task_overlaps.len()) {
                    ui.collapsing(title, |ui| {
                        for r in report.rows {
                            ui.label(format!("{}  {}", r.label, r.text));
                        }
                    });
                }
            }
        }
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
