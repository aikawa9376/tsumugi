//! What an issue is started as: once, or tried several ways.
use super::{Change, Listed, Then};
use crate::{forms::parts, sidebar::Draw};
use eframe::egui::{self, Ui};
use tsumugi_model::{LocalIssue, LocalIssueState, TryAs, profile::ProfileId};
use tsumugi_protocol::Ask;
use tsumugi_window_shared::launch::with_profile;

pub(super) struct Picks {
    launch: TryAs,
    worker: TryAs,
    bot: Option<String>,
    tries: Vec<TryAs>,
}

impl Picks {
    pub fn of(issue: &LocalIssue) -> Self {
        Self {
            launch: TryAs::default(),
            worker: TryAs::default(),
            bot: issue.bot.clone(),
            tries: vec![TryAs::default(); 2],
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        listed: &Listed<'_>,
        issue: &LocalIssue,
        change: &mut Change,
        editing: &mut bool,
    ) {
        let theme = draw.theme;
        let env = listed.env;
        let project = issue.project.as_deref();
        let free = !change.busy();
        ui.add_enabled_ui(free, |ui| {
            if let Some(project) = project {
                parts::bot(ui, draw, editing, env, project, &mut self.bot);
            }
            let role = if project.is_some() { "Leader" } else { "Issue" };
            parts::note(ui, theme, &format!("{role}: agent, model, effort"));
            parts::launch(ui, draw, editing, env, role, &mut self.launch);
            if project.is_some() {
                parts::note(ui, theme, "Worker: agent, model, effort");
                parts::launch(ui, draw, editing, env, "Worker", &mut self.worker);
            }
        });
        let retry = issue.state != LocalIssueState::Open;
        let label = if retry { "Retry" } else { "▸ Start" };
        if parts::button(ui, theme, parts::Weight::Primary, label, free) {
            let default = default_profile(draw, listed);
            let ask = Ask::StartLocalIssueAs {
                id: issue.id.clone(),
                retry,
                launch: with_profile(self.launch.clone(), &default),
                worker: with_profile(self.worker.clone(), &default),
                bot: self.bot.clone(),
            };
            change.send(draw.state, env, ask, Then::Nothing);
        }
        egui::CollapsingHeader::new("Try several ways")
            .id_salt("tries")
            .show(ui, |ui| {
                self.tries(ui, draw, listed, issue, change, editing)
            });
    }

    fn tries(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        listed: &Listed<'_>,
        issue: &LocalIssue,
        change: &mut Change,
        editing: &mut bool,
    ) {
        let theme = draw.theme;
        let free = !change.busy();
        parts::note(
            ui,
            theme,
            "Each attempt is a session in a worktree of its own, all made from the directory's \
             current commit.",
        );
        let count = self.tries.len();
        let mut removed = None;
        for (at, pick) in self.tries.iter_mut().enumerate() {
            let role = format!("Attempt {}", at + 1);
            ui.horizontal(|ui| {
                parts::note(ui, theme, &role);
                let remove = format!("Remove attempt {}", at + 1);
                if count > 1 && parts::button(ui, theme, parts::Weight::Plain, &remove, free) {
                    removed = Some(at);
                }
            });
            ui.add_enabled_ui(free, |ui| {
                parts::launch(ui, draw, editing, listed.env, &role, pick);
            });
        }
        if let Some(at) = removed {
            self.tries.remove(at);
        }
        ui.horizontal(|ui| {
            if parts::button(ui, theme, parts::Weight::Plain, "Add attempt", free) {
                self.tries
                    .push(self.tries.last().cloned().unwrap_or_default());
            }
            let label = format!("▸ Start {} attempts", self.tries.len());
            if parts::button(ui, theme, parts::Weight::Primary, &label, free) {
                let default = default_profile(draw, listed);
                let tries = self.tries.iter().cloned();
                let ask = Ask::TryLocalIssue {
                    id: issue.id.clone(),
                    tries: tries.map(|pick| with_profile(pick, &default)).collect(),
                };
                change.send(draw.state, listed.env, ask, Then::Nothing);
            }
        });
    }
}

/// The profile a launch left at Default starts from.
fn default_profile(draw: &Draw<'_>, listed: &Listed<'_>) -> ProfileId {
    let view = &draw.state.view;
    let settings = view.hosts.settings(listed.env, &view.config.settings);
    settings.profile_of(settings.default_agent()).id.clone()
}
