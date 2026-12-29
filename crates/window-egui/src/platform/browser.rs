use crate::{client::State, pane_router, part::Part, sidebar::Draw};
use eframe::egui;
use tsumugi_core::{
    content::{Tab, WindowId},
    effect::Effect,
    msg::Msg,
    state::ViewState,
};
use tsumugi_protocol::{Ask, BrowserResult};

const UNAVAILABLE: &str = "The built-in browser is unavailable in the macOS egui preview.";

pub fn title(_: &Tab) -> Option<String> {
    None
}
pub fn has_keys(_: &ViewState) -> bool {
    false
}

#[derive(Default)]
pub struct Pane;
pub fn part() -> Box<dyn Part> {
    Box::new(Pane)
}
impl Part for Pane {
    fn effect(&mut self, state: &State, effect: Effect, out: &mut Vec<Msg>) -> Option<Effect> {
        match effect {
            Effect::Open {
                environment,
                target,
            } if state.reaches(&environment)
                && (target.starts_with("https://") || target.starts_with("http://")) =>
            {
                if let Some(ctx) = state.context() {
                    ctx.open_url(egui::OpenUrl::new_tab(target));
                }
            }
            Effect::Browser { environment, call } if state.reaches(&environment) => {
                state.ask_in(
                    &environment,
                    Ask::BrowserResult {
                        call: call.call,
                        result: BrowserResult::Failed {
                            text: UNAVAILABLE.into(),
                        },
                    },
                    |_| vec![],
                );
            }
            Effect::LookForPageHome {
                environment, path, ..
            } if state.reaches(&environment) => out.push(Msg::PageHomeLookedFor {
                environment,
                path,
                there: None,
            }),
            Effect::OpenAddress { .. } | Effect::OpenPort { .. } | Effect::ReopenPage { .. } => {
                out.push(Msg::Notice(UNAVAILABLE.into()))
            }
            Effect::FindInPage(_)
                if matches!(state.view.content.active(), Some(Tab::Browser { .. })) =>
            {
                out.push(Msg::Notice(UNAVAILABLE.into()))
            }
            other => return Some(other),
        }
        None
    }
}
impl pane_router::Pane for Pane {
    fn show(&mut self, ui: &mut egui::Ui, _: WindowId, tab: &Tab, _: &mut Draw<'_>) -> bool {
        if !matches!(tab, Tab::Browser { .. }) {
            return false;
        }
        ui.label(UNAVAILABLE);
        true
    }
}
