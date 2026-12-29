//! The other sheets: tasks, projects, bots, worktrees, resources, lessons
//! (#542).
use crate::{client::State, part::Part, sidebar::Draw};
use eframe::egui;
use tsumugi_core::{effect::Effect, msg::Msg, overlay::Holder, state::ViewState};
use tsumugi_protocol::Ask;
use tsumugi_window_shared::link::failure;

mod bot;
// Its sheets arrive one by one.
#[allow(dead_code)]
pub(crate) mod parts;
mod read;

#[derive(Default)]
struct Stage {
    /// Whether a field of the sheet had the keys in the last frame.
    editing: bool,
    bot: Option<bot::Form>,
}

impl Part for Stage {
    fn effect(&mut self, state: &State, effect: Effect, _out: &mut Vec<Msg>) -> Option<Effect> {
        match effect {
            // Confirmed by the user before the core asked for it.
            Effect::ChangeProject {
                environment,
                ask: ask @ Ask::DeleteBot { .. },
            } if environment == state.view.hosts.environment => {
                state.ask(ask, |answer| {
                    failure(answer).map(Msg::Notice).into_iter().collect()
                });
                None
            }
            other => Some(other),
        }
    }

    fn draws(&self, _view: &ViewState, holder: Holder) -> bool {
        matches!(holder, Holder::BotSheet)
    }

    fn input(&mut self, state: &State, event: &egui::Event, out: &mut Vec<Msg>) -> bool {
        parts::input(self.editing, &state.view, event, out)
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
    }
}

pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}
