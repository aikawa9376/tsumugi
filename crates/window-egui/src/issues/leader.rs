//! The confirmation before issues go to a leader: which issues, how many
//! workers at once, what each tier runs and what the leader may decide.
use super::{Change, Listed, Then};
use crate::{forms::parts, sidebar::Draw};
use eframe::egui::Ui;
use tsumugi_core::{
    msg::Msg,
    settings::{Discretion, Tier},
};
use tsumugi_model::LocalIssueState;
use tsumugi_protocol::Ask;
use tsumugi_window_shared::issues::{profile_called, tier_line};

#[derive(Default)]
pub(super) struct Leader {
    /// The issues ticked and the workers asked for, once first drawn.
    picked: Option<(Vec<String>, String)>,
}

impl Leader {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        listed: &Listed<'_>,
        change: &mut Change,
        editing: &mut bool,
    ) {
        let theme = draw.theme;
        let state = draw.state;
        let settings = &state.view.config.settings;
        let mut open: Vec<_> = listed
            .all
            .iter()
            .filter(|i| i.state == LocalIssueState::Open && !i.hidden)
            .collect();
        open.sort_by_key(|issue| issue.priority);
        let (chosen, workers) = self.picked.get_or_insert_with(|| {
            (
                open.iter().map(|i| i.id.clone()).collect(),
                settings.leader.max_workers.to_string(),
            )
        });
        let free = !change.busy();
        parts::note(
            ui,
            theme,
            "The leader carries these issues through itself and asks you only for what is \
             outside its discretion.",
        );
        parts::section(ui, theme, "Issues");
        if open.is_empty() {
            parts::note(ui, theme, "No open issues to hand over.");
        }
        for issue in &open {
            let mut on = chosen.contains(&issue.id);
            let title = crate::emoji::plain(&issue.title);
            if ui
                .add_enabled_ui(free, |ui| parts::check(ui, &mut on, title))
                .inner
                .changed()
            {
                chosen.retain(|held| *held != issue.id);
                if on {
                    chosen.push(issue.id.clone());
                }
            }
            parts::note(ui, theme, &issue.dir.display().to_string());
        }
        parts::section(ui, theme, "Workers");
        parts::field(ui, theme, editing, "At most at once", workers, 1);
        for tier in Tier::ALL {
            ui.label(format!("{}: {}", tier.name(), tier_line(tier, settings)));
        }
        let mut leads = format!(
            "Leader: {}",
            profile_called(settings.leader.profile.as_ref(), settings)
        );
        if !settings.leader.model.is_empty() {
            leads = format!("{leads}, {}", settings.leader.model);
        }
        parts::note(ui, theme, &leads);
        let discretion = &settings.leader.discretion;
        parts::section(ui, theme, "It decides");
        for act in discretion.listed(Discretion::Decide) {
            ui.label(act.label());
        }
        parts::section(ui, theme, "It asks you first");
        for act in discretion.listed(Discretion::Ask) {
            ui.label(act.label());
        }
        parts::note(ui, theme, "Change these under Settings → Leader.");
        let max = workers.trim().parse::<u32>().ok().filter(|n| *n > 0);
        ui.horizontal(|ui| {
            if parts::button(ui, theme, parts::Weight::Plain, "Cancel", true) {
                draw.out.push(Msg::LocalIssuesClose);
            }
            let ready = free && !chosen.is_empty() && max.is_some();
            let label = if free {
                "Start the leader"
            } else {
                "Starting…"
            };
            if parts::button(ui, theme, parts::Weight::Primary, label, ready) {
                let hand = Ask::StartLeader {
                    issues: chosen.clone(),
                    max_workers: max,
                };
                change.send(draw.state, listed.env, hand, Then::Close);
            }
        });
    }
}
