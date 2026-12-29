//! The agent board, and pull requests and issues of GitHub: Tab::Board and
//! GitHub (#541).
use crate::{pane_router, part::Part, sidebar::Draw};
use eframe::egui::Ui;
use tsumugi_core::content::{Tab, WindowId};

#[derive(Default)]
struct Stage;

impl Part for Stage {}

pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}

#[derive(Default)]
pub struct Pane;

impl pane_router::Pane for Pane {
    fn show(&mut self, _: &mut Ui, _: WindowId, _: &Tab, _: &mut Draw<'_>) -> bool {
        false
    }
}
