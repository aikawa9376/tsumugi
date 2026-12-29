//! The other sheets: tasks, projects, bots, worktrees, resources, lessons
//! (#542).
use crate::{client::State, part::Part, sidebar::Draw};
use eframe::egui;
use tsumugi_core::{
    effect::Effect,
    host::Link,
    msg::Msg,
    overlay::{self, Holder},
    state::ViewState,
};
use tsumugi_protocol::{Ask, Version};
use tsumugi_window_shared::link::failure;

mod adding;
mod bot;
mod cleanup;
mod composer;
mod lesson;
mod linking;
mod naming;
mod project;
// Its sheets arrive one by one.
#[allow(dead_code)]
pub(crate) mod parts;
mod read;
mod resources;

/// Whether the work host of `link` speaks `version`.
fn speaks(link: &Link, version: Version) -> bool {
    matches!(link, Link::Ready { version: spoken } if *spoken >= version)
}

#[derive(Default)]
struct Stage {
    /// Whether a field of the sheet had the keys in the last frame.
    editing: bool,
    bot: Option<bot::Form>,
    project: Option<project::Form>,
    naming: naming::Form,
    linking: linking::Form,
    adding: adding::Form,
    cleanup: cleanup::Form,
    composer: composer::Form,
    resources: resources::Form,
    lesson: lesson::Form,
}

impl Part for Stage {
    fn effect(&mut self, state: &State, effect: Effect, _out: &mut Vec<Msg>) -> Option<Effect> {
        match effect {
            // Confirmed by the user before the core asked for it.
            Effect::ChangeProject {
                environment,
                ask: ask @ Ask::DeleteBot { .. },
            } if state.reaches(&environment) => {
                state.ask_in(&environment, ask, |answer| {
                    failure(answer).map(Msg::Notice).into_iter().collect()
                });
                None
            }
            other => naming::effect(state, other)
                .and_then(|effect| composer::effect(state, effect))
                .and_then(|effect| resources::effect(state, effect))
                .and_then(|effect| self.cleanup.effect(state, effect)),
        }
    }

    fn draws(&self, _view: &ViewState, holder: Holder) -> bool {
        matches!(
            holder,
            Holder::BotSheet
                | Holder::ProjectSheet
                | Holder::Naming
                | Holder::Linking
                | Holder::Adding
                | Holder::Composer
                | Holder::Cleanup
                | Holder::Resources
                | Holder::Lesson
        )
    }

    fn input(&mut self, state: &State, event: &egui::Event, out: &mut Vec<Msg>) -> bool {
        if overlay::holder(&state.view) == Some(Holder::Adding)
            && self.adding.key(self.editing, &state.view, event)
        {
            return true;
        }
        if overlay::holder(&state.view) == Some(Holder::Composer) {
            return composer::key(&state.view, event, out);
        }
        if overlay::holder(&state.view) == Some(Holder::Cleanup) {
            return crate::part::held(event, out);
        }
        // The core reads no key of these two: Enter and Escape are egui's.
        let typing = matches!(
            overlay::holder(&state.view),
            Some(Holder::Naming | Holder::Linking)
        );
        !typing && parts::input(self.editing, &state.view, event, out)
    }

    fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        self.editing = false;
        let asked = draw.state.view.overlays.bot_sheet.as_ref();
        if self.bot.as_ref().map(|form| &form.opened) != asked {
            if self.bot.take().is_some() {
                bot::forget(ctx);
            }
            self.bot = asked.cloned().map(bot::Form::new);
        }
        if let Some(form) = &mut self.bot {
            form.show(ctx, draw, &mut self.editing);
        }
        let asked = draw.state.view.overlays.project_sheet.as_ref();
        if self.project.as_ref().map(|form| &form.opened) != asked {
            if self.project.take().is_some() {
                project::forget(ctx);
            }
            self.project = asked.cloned().map(project::Form::new);
        }
        if let Some(form) = &mut self.project {
            form.show(ctx, draw, &mut self.editing);
        }
        self.naming.show(ctx, draw, &mut self.editing);
        self.linking.show(ctx, draw, &mut self.editing);
        self.adding.show(ctx, draw, &mut self.editing);
        self.cleanup.show(ctx, draw);
        self.composer.show(ctx, draw, &mut self.editing);
        self.resources.show(ctx, draw, &mut self.editing);
        self.lesson.show(ctx, draw, &mut self.editing);
    }
}

pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}
