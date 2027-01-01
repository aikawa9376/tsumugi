use crate::{client::State, sidebar::Draw};
use eframe::egui;
use tsumugi_core::{
    content::{self, Tab, WindowId},
    msg::Msg,
    standing,
    state::ViewState,
    tree,
};

use std::collections::BTreeSet;
use tsumugi_model::EnvironmentId;

pub struct Live {
    pub environment: EnvironmentId,
    pub sessions: BTreeSet<String>,
    pub terminals: BTreeSet<u128>,
}
pub trait Pane {
    fn retain(
        &mut self,
        _environment: &EnvironmentId,
        _sessions: &BTreeSet<String>,
        _terminals: &BTreeSet<u128>,
    ) {
    }

    /// The user's input while the window showing `tab` has the keys, before
    /// the core sees it. True takes the event: neither the core nor a field
    /// gets it. A pane whose own text field has the focus takes nothing and
    /// says so by `editing`.
    fn input(
        &mut self,
        _state: &State,
        _tab: &Tab,
        _event: &egui::Event,
        _out: &mut Vec<Msg>,
    ) -> bool {
        false
    }

    /// Whether a text field of this pane has the focus, so keys are its.
    fn editing(&self, _ctx: &egui::Context) -> bool {
        false
    }

    /// Draws `tab` where it is this pane's kind; false leaves it to another.
    fn show(&mut self, ui: &mut egui::Ui, id: WindowId, tab: &Tab, draw: &mut Draw<'_>) -> bool;
}

pub struct Router {
    panes: Vec<Box<dyn Pane>>,
}

// Each module under panes supplies pane() so it can own its viewer state. It is
// a few lines, `pub fn pane() -> Box<dyn Pane>`; the pane itself lives in the
// folder of its stage, as crate::terminal.
macro_rules! viewers {
    ($($name:ident),* $(,)?)=>{
        // Unused only while no viewer is listed.
        #[allow(unused_attributes)]
        #[path="panes"] mod panes {$(pub(super) mod $name;)*}
        impl Default for Router{
            fn default()->Self{Self{panes:vec![$(panes::$name::pane()),*]}}
        }
    };
}
viewers!(terminal, conversation, review, viewers, board, browser);

impl Router {
    pub fn retain(&mut self, live: Live) {
        for pane in &mut self.panes {
            pane.retain(&live.environment, &live.sessions, &live.terminals);
        }
    }

    /// Whether a pane took `event`, asked of the focused window's tab.
    pub fn input(&mut self, state: &State, event: &egui::Event, out: &mut Vec<Msg>) -> bool {
        let Some(tab) = state.view.content.active() else {
            return false;
        };
        self.panes
            .iter_mut()
            .any(|pane| pane.input(state, tab, event, out))
    }

    pub fn editing(&self, ctx: &egui::Context) -> bool {
        self.panes.iter().any(|pane| pane.editing(ctx))
    }

    pub fn draw(&mut self, ui: &mut egui::Ui, id: WindowId, tab: &Tab, draw: &mut Draw<'_>) {
        let pane = ui.max_rect();
        if !self
            .panes
            .iter_mut()
            .any(|pane| pane.show(ui, id, tab, draw))
        {
            ui.label(placeholder(&draw.state.view, tab));
        }
        if matches!(tab, Tab::Diff { .. } | Tab::GitHub { .. })
            && draw.state.view.content.windows.focused_window() == Some(id)
        {
            crate::input::keep_controls(ui, pane);
        }
    }
}

pub fn title(view: &ViewState, tab: &Tab) -> String {
    let work = view.hosts.work(tab.environment());
    crate::browser::title(tab)
        .or_else(|| tree::github_title(work, tab))
        .or_else(|| tree::issue_title(tree::listed_issues(work), tab))
        .unwrap_or_else(|| {
            content::thing_name(
                &view.content.terminal_signals,
                tree::listed(work),
                tree::terminals(work),
                tab,
            )
        })
}

pub fn status(view: &ViewState, tab: &Tab) -> Option<standing::Standing> {
    let work = view.hosts.work(tab.environment());
    match tab {
        Tab::Session(_, id) => tree::nav::find(tree::listed(work), id)
            .map(|(_, s)| standing::of(s, tree::replies(work))),
        Tab::Terminal(_, id) => tree::terminals(work)
            .iter()
            .find(|t| t.id == *id)
            .and_then(|t| {
                view.tree
                    .completions
                    .on(tab.environment())
                    .terminal_state(t)
            })
            .map(standing::of_state),
        _ => None,
    }
}

pub fn placeholder(view: &ViewState, tab: &Tab) -> String {
    let state = status(view, tab).map_or("Viewer unavailable", |s| s.word);
    format!("{:?} · {} · {state}", tab.kind(), title(view, tab))
}
