//! The board and the conversation on a GitHub issue or pull request.
use crate::{client::State, pane_router, part::Part, review::Actions, sidebar::Draw};
use eframe::egui::{self, Ui};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tsumugi_core::{
    content::{Opening, Tab, WindowId},
    effect::Effect,
    msg::Msg,
    tree::nav::Item,
    viewers::ViewerAction as V,
};
use tsumugi_model::{EnvironmentId, time::now_ms};
use tsumugi_protocol::{Answer, Ask};

mod github;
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
    pages: HashMap<(WindowId, Tab), github::Page>,
    last: Option<tsumugi_core::board::Key>,
    tick: Option<Instant>,
}

impl pane_router::Pane for Pane {
    fn editing(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|m| {
            m.has_focus(search())
                || self
                    .pages
                    .keys()
                    .any(|(id, _)| m.has_focus(github::reviewers_id(*id)))
        })
    }
    fn show(&mut self, ui: &mut Ui, id: WindowId, tab: &Tab, draw: &mut Draw<'_>) -> bool {
        let windows = &draw.state.view.content.windows;
        self.pages
            .retain(|(id, tab), _| windows.shows(*id) == Some(tab));
        match tab {
            Tab::Board(_) => self.board(ui, id, tab, draw),
            Tab::GitHub { .. } => {
                let page = self.pages.entry((id, tab.clone())).or_default();
                if windows.focused_window() == Some(id) {
                    let body = crate::conversation::prompt(ui, id, tab, draw);
                    let mut thread =
                        ui.new_child(egui::UiBuilder::new().id_salt("thread").max_rect(body));
                    thread.shrink_clip_rect(body);
                    page.show(&mut thread, id, tab, draw);
                } else {
                    page.show(ui, id, tab, draw);
                }
            }
            _ => return false,
        }
        true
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
