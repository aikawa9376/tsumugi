//! The board and the conversation on a GitHub issue or pull request.
use crate::{client::State, pane_router, part::Part, review::Actions, sidebar::Draw};
use eframe::egui::{self, ScrollArea, Ui};
use std::{
    collections::HashMap,
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_core::{
    actions::Action,
    content::{Opening, Tab, WindowId},
    effect::Effect,
    msg::Msg,
    prompt::github_write::{Act, act},
    pull_change,
    tree::nav::Item,
    viewers::{Github, ViewerAction as V},
};
use tsumugi_model::{
    EnvironmentId,
    github::{Listing, Thread, Write},
    time::now_ms,
};
use tsumugi_protocol::{Answer, Ask};
mod lanes;
#[cfg(test)]
mod tests;

#[derive(Default)]
struct Stage {
    actions: Actions,
}
pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}
fn search() -> egui::Id {
    egui::Id::unique("board-search")
}
fn reviewers(id: WindowId) -> egui::Id {
    egui::Id::unique(("github-reviewers", id))
}
impl Part for Stage {
    fn side(&mut self, ui: &mut Ui, _: &mut Draw<'_>) {
        self.actions.publish(ui)
    }
    fn effect(&mut self, state: &State, e: Effect, _: &mut Vec<Msg>) -> Option<Effect> {
        match e {
            Effect::Viewer { window, action, .. } => {
                let Some(tab @ Tab::GitHub { .. }) = state.view.content.windows.shows(window)
                else {
                    return Some(e);
                };
                self.actions.push(window, tab, action);
            }
            Effect::BoardSearch(focus) => {
                if let Some(id) = state.view.content.windows.focused_window()
                    && let Some(tab @ Tab::Board(_)) = state.view.content.windows.shows(id)
                {
                    self.actions
                        .push(id, tab, if focus { V::Reload } else { V::Close })
                }
            }
            Effect::GitHubWrite {
                environment,
                repository,
                listing,
                number,
                write,
                prompt,
            } if state.reaches(&environment) => {
                let env = environment.clone();
                state.ask_in(
                    &env,
                    Ask::GitHubWrite {
                        repository: repository.clone(),
                        listing,
                        number,
                        write,
                    },
                    move |answer| {
                        let mut messages = vec![];
                        let ok = matches!(answer, Answer::Told { .. });
                        if prompt {
                            messages.push(Msg::PromptWent(ok))
                        }
                        if ok || !prompt {
                            messages.push(Msg::GitHubWritten {
                                environment,
                                repository,
                                listing,
                                number,
                            })
                        }
                        messages.push(Msg::Notice(match answer {
                            Answer::Told { text } | Answer::Failed { text } => text,
                            _ => "The host did not confirm the GitHub change".into(),
                        }));
                        messages
                    },
                );
            }
            Effect::GitHubFixContext {
                environment,
                repository,
                number,
                checks,
                fix,
            } if state.reaches(&environment) => {
                let env = environment.clone();
                state.ask_in(
                    &env,
                    Ask::GitHubFixContext {
                        repository: repository.clone(),
                        number,
                        checks,
                    },
                    move |a| {
                        vec![Msg::GitHubFixRead {
                            environment,
                            repository,
                            fix,
                            result: match a {
                                Answer::FixContext { context } => Ok(context),
                                Answer::Failed { text } => Err(text),
                                _ => Err("Could not refresh the pull request".into()),
                            },
                        }]
                    },
                );
            }
            other => return Some(other),
        }
        None
    }
}
#[derive(Default)]
pub struct Pane {
    pages: HashMap<(WindowId, Tab), Page>,
    last: Option<tsumugi_core::board::Key>,
    tick: Option<Instant>,
}
#[derive(Default)]
struct Page {
    pending: Option<mpsc::Receiver<Result<Box<Thread>, String>>>,
    read: Option<Result<Box<Thread>, String>>,
    selected: Option<usize>,
    follow: bool,
    entering: Option<String>,
}
impl pane_router::Pane for Pane {
    fn editing(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|m| {
            m.has_focus(search()) || self.pages.keys().any(|(id, _)| m.has_focus(reviewers(*id)))
        })
    }
    fn show(&mut self, ui: &mut Ui, id: WindowId, tab: &Tab, draw: &mut Draw<'_>) -> bool {
        let windows = &draw.state.view.content.windows;
        self.pages
            .retain(|(id, tab), _| windows.shows(*id) == Some(tab));
        match tab {
            Tab::Board(_) => self.board(ui, id, tab, draw),
            Tab::GitHub { .. } => self
                .pages
                .entry((id, tab.clone()))
                .or_default()
                .github(ui, id, tab, draw),
            _ => return false,
        }
        true
    }
}
impl Page {
    fn action(&mut self, key: Github, t: &Thread, out: &mut Vec<Msg>) {
        match act(key, t, self.selected) {
            Ok(Act::Select(i)) => {
                self.selected = Some(i);
                self.follow = true
            }
            Ok(Act::Compose(aim)) => out.push(Msg::GitHubCompose(aim)),
            Ok(Act::Write(w)) => out.push(Msg::GitHubWrite(w)),
            Ok(Act::Ask(w)) => out.push(Msg::GitHubAsk(w)),
            Ok(Act::Fix(f)) => out.push(Msg::GitHubFix(f)),
            Ok(Act::Reviewers) => self.entering = Some(String::new()),
            Err(why) => out.push(Msg::Notice(why)),
        }
    }
    fn github(&mut self, ui: &mut Ui, id: WindowId, tab: &Tab, draw: &mut Draw<'_>) {
        let Tab::GitHub {
            environment,
            repository,
            listing,
            number,
        } = tab
        else {
            return;
        };
        let state = draw.state;
        if !state.reaches(environment) {
            ui.label("This host is unavailable");
            return;
        }
        let mut actions = Actions::take(ui, id, tab);
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("#{number}"));
            if ui.button("Refresh").clicked() {
                actions.push(V::Reload)
            }
            for (label, key) in [
                ("Comment", Github::Comment),
                ("Reply", Github::Reply),
                ("React", Github::React),
            ] {
                if ui.button(label).clicked() {
                    actions.push(V::Github(key))
                }
            }
            if *listing == Listing::Pulls {
                for (label, key) in [
                    ("Review", Github::Review),
                    ("Resolve", Github::Resolve),
                    ("Reviewers", Github::Reviewers),
                    ("Merge", Github::Merge(None)),
                ] {
                    if ui.button(label).clicked() {
                        actions.push(V::Github(key))
                    }
                }
            }
        });
        if actions.contains(&V::Close) {
            draw.out.push(Msg::Window(Action::WindowQuit));
            return;
        }
        if actions.contains(&V::Reload) {
            self.read = None;
            self.pending = None;
            self.selected = None
        }
        if let Some(rx) = &self.pending
            && let Ok(read) = rx.try_recv()
        {
            self.read = Some(read);
            self.pending = None;
        }
        let Some(read) = self.read.take() else {
            if self.pending.is_none() {
                let (tx, rx) = mpsc::channel();
                self.pending = Some(rx);
                state.ask_in(
                    environment,
                    Ask::GitHubThread {
                        repository: repository.clone(),
                        listing: *listing,
                        number: *number,
                    },
                    move |a| {
                        let _ = tx.send(match a {
                            Answer::Thread { thread } => Ok(thread),
                            Answer::Failed { text } => Err(text),
                            _ => Err("Could not read the thread".into()),
                        });
                        vec![]
                    },
                );
            }
            ui.spinner();
            return;
        };
        match &read {
            Err(e) => {
                ui.label(e);
            }
            Ok(thread) => {
                let mut delta = 0.;
                let mut area = ScrollArea::vertical().auto_shrink([false, false]);
                for action in actions {
                    match action {
                        V::Github(Github::Reviewers)
                            if !pull_change::supports_handoff(&state.hosts, environment) =>
                        {
                            draw.out
                                .push(Msg::Notice("The host cannot request reviewers".into()))
                        }
                        V::Github(key) => {
                            draw.out.push(Msg::WindowFocus(id));
                            self.action(key, thread, draw.out)
                        }
                        V::CopyPath => ui.ctx().copy_text(thread.item.url.clone()),
                        V::ScrollUp => delta += 22.,
                        V::ScrollDown => delta -= 22.,
                        V::ScrollHalfUp => delta += ui.available_height() / 2.,
                        V::ScrollHalfDown => delta -= ui.available_height() / 2.,
                        V::ScrollTop => area = area.vertical_scroll_offset(0.),
                        V::ScrollBottom => area = area.vertical_scroll_offset(f32::MAX),
                        _ => (),
                    }
                }
                if let Some(text) = &mut self.entering {
                    let r = ui.add(
                        egui::TextEdit::singleline(text)
                            .id(reviewers(id))
                            .hint_text("Reviewer logins"),
                    );
                    r.request_focus();
                    if ui.button("Request reviewers").clicked() {
                        match pull_change::reviewers(text) {
                            Ok(add) => {
                                draw.out.extend([
                                    Msg::WindowFocus(id),
                                    Msg::GitHubAsk(Write::Reviewers { add }),
                                ]);
                                self.entering = None
                            }
                            Err(why) => draw.out.push(Msg::Notice(why)),
                        }
                    } else if ui.button("Cancel").clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        self.entering = None
                    }
                }
                area.show(ui, |ui| {
                    if delta != 0. {
                        ui.scroll_with_delta(egui::vec2(0., delta))
                    }
                    ui.heading(&thread.item.title);
                    ui.weak(&thread.state);
                    for (i, p) in thread.posts().enumerate() {
                        ui.separator();
                        let r = ui.selectable_label(
                            self.selected == Some(i),
                            format!("{}  {}", p.author, p.at),
                        );
                        if r.clicked() {
                            self.selected = Some(i);
                            draw.out.push(Msg::WindowFocus(id))
                        }
                        if self.follow && self.selected == Some(i) {
                            r.scroll_to_me(Some(egui::Align::Min));
                            self.follow = false
                        }
                        if let Some(t) = &p.thread {
                            ui.weak(format!(
                                "{}  {}",
                                t.path,
                                if t.resolved { "Resolved" } else { "Open" }
                            ));
                        }
                        crate::details::markdown(ui, &p.body, draw);
                    }
                    for f in &thread.files {
                        ui.collapsing(
                            format!("{}  +{} −{}", f.path, f.additions, f.deletions),
                            |ui| {
                                if let Some(p) = &f.patch {
                                    ui.monospace(p);
                                }
                            },
                        );
                    }
                    for check in &thread.checks {
                        let name = format!("{:?}  {}", check.outcome, check.name);
                        if let Some(thing) =
                            Tab::check_log(environment.clone(), repository.clone(), *number, check)
                        {
                            if ui.button(name).clicked() {
                                draw.out.push(Msg::Show {
                                    thing,
                                    place: None,
                                    how: Some(Opening::Existing),
                                })
                            }
                        } else {
                            ui.label(name);
                        }
                    }
                });
            }
        }
        self.read = Some(read);
    }
}
fn open(env: EnvironmentId, id: String, task: bool) -> Msg {
    if task {
        Msg::LocalIssueShow(env, id)
    } else {
        Msg::OpenRow {
            item: Item::Session(env, id),
            how: Some(Opening::Existing),
            take_keys: true,
        }
    }
}
impl Pane {
    fn board(&mut self, ui: &mut Ui, id: WindowId, tab: &Tab, draw: &mut Draw<'_>) {
        let now = Instant::now();
        if self.tick.is_none_or(|at| now >= at) {
            draw.out.push(Msg::BoardClock(now_ms()));
            self.tick = Some(now + Duration::from_secs(30));
        }
        if let Some(at) = self.tick {
            ui.ctx()
                .request_repaint_after(at.saturating_duration_since(now))
        }
        let selected = draw.state.view.board.selected();
        let changed = self.last.as_ref() != selected;
        self.last = selected.cloned();
        lanes::show(ui, id, tab, changed, draw);
    }
}
