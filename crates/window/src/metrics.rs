//! Desktop action timings. Only a closed action vocabulary crosses into the log.

use std::cell::Cell;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dioxus::prelude::{document, spawn};
use serde::{Deserialize, Serialize};
use tsumugi_core::actions::Action;
use tsumugi_core::content::{Tab, WindowId};
use tsumugi_core::effect::Effect;
use tsumugi_core::msg::Msg;
use tsumugi_core::state::ViewState;

mod log;
#[cfg(test)]
mod tests;
pub use log::cli;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    TabSwitch,
    SessionOpen,
    PickerOpen,
    PickerInput,
    PromptInput,
    SidebarToggle,
    DetailsToggle,
    PanelDrag,
}

#[derive(Serialize, Deserialize)]
struct Sample {
    day: u64,
    action: Kind,
    build: String,
    working: bool,
    paint_us: u64,
    handling_us: u64,
}

fn today() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86400
}

pub(crate) struct Start {
    at: Instant,
    direct: Option<Kind>,
    tab: Option<u64>,
    window: Option<WindowId>,
    picker: bool,
    sidebar: bool,
    details: bool,
    opening: bool,
}

impl Start {
    pub(crate) fn new(msg: &Msg, state: &ViewState) -> Option<Self> {
        let direct = match msg {
            Msg::PickerQuery(_) => Some(Kind::PickerInput),
            Msg::PanelDragMove { .. } if state.chrome.panels.drag.is_some() => {
                Some(Kind::PanelDrag)
            }
            Msg::TabShow(_)
            | Msg::TabReveal(_)
            | Msg::ShowSession(..)
            | Msg::Key { .. }
            | Msg::Text { .. }
            | Msg::Perform { .. }
            | Msg::Window(_)
            | Msg::MenuRun { .. }
            | Msg::HeldKey(_)
            | Msg::TreeKey(_)
            | Msg::PreviewDue(_)
            | Msg::OpenRow { .. }
            | Msg::PanelToggle(_)
            | Msg::PanelShow(_)
            | Msg::PickerChoose(_)
            | Msg::PickerKey(_)
            | Msg::PickerOpen
            | Msg::PickerAddOpen
            | Msg::ResumeOpen
            | Msg::InterruptedOpen(_)
            | Msg::CommandsOpen
            | Msg::NoticesOpen
            | Msg::CatchUpOpen => None,
            _ => return None,
        };
        let layout = state.chrome.panels.layout;
        Some(Self {
            at: Instant::now(),
            direct,
            tab: state.content.windows.current().map(|t| t.key()),
            window: state.content.windows.focused_window(),
            picker: state.picker.open.is_some(),
            sidebar: layout.show_sidebar,
            details: layout.show_details,
            opening: matches!(
                msg,
                Msg::Perform {
                    action: Action::CursorGo
                        | Action::CursorSplit
                        | Action::CursorVsplit
                        | Action::CursorTab,
                    ..
                } | Msg::ShowSession(..)
                    | Msg::OpenRow { .. }
                    | Msg::TreeKey(_)
            ),
        })
    }

    fn kind(&self, state: &ViewState, effects: &[Effect]) -> Option<Kind> {
        if let Some(kind) = self.direct {
            return (kind != Kind::PanelDrag || self.sampled()).then_some(kind);
        }
        if effects
            .iter()
            .any(|e| matches!(e, Effect::PromptText { .. } | Effect::PromptKey(_)))
        {
            return self.sampled().then_some(Kind::PromptInput);
        }
        if !self.picker && state.picker.open.is_some() {
            return Some(Kind::PickerOpen);
        }
        let tab = state.content.windows.current().map(|t| t.key());
        if (self.opening || self.picker || self.tab.is_none())
            && matches!(state.content.active(), Some(Tab::Session(..)))
            && self.window != state.content.windows.focused_window()
        {
            return Some(Kind::SessionOpen);
        }
        if self.tab != tab {
            return Some(Kind::TabSwitch);
        }
        let layout = state.chrome.panels.layout;
        if self.sidebar != layout.show_sidebar {
            return Some(Kind::SidebarToggle);
        }
        if self.details != layout.show_details {
            return Some(Kind::DetailsToggle);
        }
        None
    }

    /// Whether to measure one of a run of typing or dragging: each one costs
    /// a round trip to the page.
    fn sampled(&self) -> bool {
        thread_local! { static LAST: Cell<Option<Instant>> = const { Cell::new(None) }; }
        LAST.with(|last| {
            let due = last.get().is_none_or(|at| {
                self.at.saturating_duration_since(at) >= Duration::from_millis(250)
            });
            if due {
                last.set(Some(self.at));
            }
            due
        })
    }

    pub(crate) fn measure(self, state: &ViewState, effects: &[Effect]) -> Option<Measurement> {
        let action = self.kind(state, effects)?;
        let working = state.hosts.each().any(|(_, host)| {
            tsumugi_core::tree::listed(host.work.as_ref())
                .sessions()
                .any(|(_, session)| session.state == tsumugi_model::State::Working)
        });
        Some(Measurement {
            at: self.at,
            action,
            working,
        })
    }
}

pub(crate) struct Measurement {
    at: Instant,
    action: Kind,
    working: bool,
}

impl Measurement {
    pub(crate) fn after_dispatch(self) {
        let handling_us = self.at.elapsed().as_micros() as u64;
        spawn(async move {
            // A suspended animation callback could otherwise count time spent hidden.
            let frame = document::eval(
                r#"
                return new Promise(resolve => {
                    let first, second;
                    function finish(visible) {
                        document.removeEventListener("visibilitychange", hidden);
                        cancelAnimationFrame(first);
                        cancelAnimationFrame(second);
                        resolve(visible);
                    }
                    function hidden() { if (document.hidden) finish(false); }
                    if (document.hidden) finish(false);
                    else {
                        document.addEventListener("visibilitychange", hidden);
                        first = requestAnimationFrame(() => {
                            second = requestAnimationFrame(() => finish(!document.hidden));
                        });
                    }
                });
            "#,
            );
            if let Ok(true) = frame.join::<bool>().await {
                let paint_us = self.at.elapsed().as_micros() as u64;
                log::record(Sample {
                    day: today(),
                    build: crate::build::build(),
                    action: self.action,
                    working: self.working,
                    paint_us,
                    handling_us,
                });
            }
        });
    }
}
