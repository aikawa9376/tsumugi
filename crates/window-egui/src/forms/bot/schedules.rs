//! The schedules that wake this bot or queue a task for it, and a form that
//! makes another, saved paused.
use super::Cx;
use crate::{forms::parts, issues::schedules::Editor, sidebar::Draw};
use eframe::egui::Ui;
use tsumugi_core::schedules::{Owner, of_bot};

#[derive(Default)]
pub struct Schedules(Editor);

impl Schedules {
    pub fn show(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, cx: &mut Cx<'_>) {
        let theme = draw.theme;
        parts::section(ui, theme, "Schedules");
        parts::note(
            ui,
            theme,
            "Ask the bot for recurring work, in its Home Chat or as a project task it leads. \
             Schedules are saved paused.",
        );
        let work = draw.state.view.hosts.work(cx.env);
        let listed = work.map_or_else(Vec::new, |w| of_bot(&w.tree.schedules, &cx.bot.id));
        let owner = Owner::Bot(cx.bot.id.clone());
        self.0.show(ui, draw, cx.env, &listed, owner, cx.editing);
    }
}
