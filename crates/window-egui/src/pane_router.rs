use eframe::egui;
use tsumugi_core::{
    content::{self, Tab, WindowId},
    msg::Msg,
    standing,
    state::ViewState,
    tree,
};

pub trait Pane {
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        view: &ViewState,
        id: WindowId,
        tab: &Tab,
        out: &mut Vec<Msg>,
    ) -> bool;
}

#[derive(Default)]
pub struct Router {
    panes: Vec<Box<dyn Pane>>,
}

impl Router {
    pub fn show(&mut self, ui: &mut egui::Ui, view: &ViewState) {
        if let Some(window) = view.content.windows.current().map(|t| t.focused()) {
            let mut out = Vec::new();
            self.draw(ui, view, window.id, &window.shows, &mut out);
        }
    }

    pub fn draw(
        &mut self,
        ui: &mut egui::Ui,
        view: &ViewState,
        id: WindowId,
        tab: &Tab,
        out: &mut Vec<Msg>,
    ) {
        if !self
            .panes
            .iter_mut()
            .any(|pane| pane.show(ui, view, id, tab, out))
        {
            ui.label(placeholder(view, tab));
        }
    }
}

pub fn title(view: &ViewState, tab: &Tab) -> String {
    let work = view.hosts.work(tab.environment());
    tree::github_title(work, tab)
        .or_else(|| tree::issue_title(tree::listed_issues(work), tab))
        .unwrap_or_else(|| content::thing_name(tree::listed(work), tree::terminals(work), tab))
}

pub fn status(view: &ViewState, tab: &Tab) -> Option<standing::Standing> {
    let work = view.hosts.work(tab.environment());
    match tab {
        Tab::Session(_, id) => tree::nav::find(tree::listed(work), id)
            .map(|(_, s)| standing::of(s, tree::replies(work))),
        Tab::Terminal(_, id) => tree::terminals(work)
            .iter()
            .find(|t| t.id == *id)
            .and_then(|t| t.state.as_ref())
            .map(standing::of_state),
        _ => None,
    }
}

pub fn placeholder(view: &ViewState, tab: &Tab) -> String {
    let state = status(view, tab).map_or("Viewer unavailable", |s| s.word);
    format!("{:?} · {} · {state}", tab.kind(), title(view, tab))
}
