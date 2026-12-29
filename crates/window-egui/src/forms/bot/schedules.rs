//! The schedules that wake this bot or queue a task for it, and a form that
//! makes another, saved paused.
use super::Cx;
use crate::{
    forms::parts::{self, Pending, Weight},
    sidebar::Draw,
};
use eframe::egui::{RichText, Ui};
use tsumugi_core::schedules::{Draft, MODES, Owner, TRIGGERS, mode_label, of_bot};
use tsumugi_model::{Schedule, time};
use tsumugi_protocol::Ask;

#[derive(Default)]
pub struct Schedules {
    draft: Option<Draft>,
    saving: Pending,
    change: Pending,
    /// The schedule whose deletion is being asked about.
    asking: Option<String>,
    refused: Option<String>,
}

impl Schedules {
    pub fn show(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, cx: &mut Cx<'_>) {
        let (state, theme) = (draw.state, draw.theme);
        if self.saving.done() {
            self.draft = None;
        }
        if self.change.done() {
            self.asking = None;
        }
        parts::section(ui, theme, "Schedules");
        parts::note(
            ui,
            theme,
            "Ask the bot for recurring work, in its Home Chat or as a project task it leads. \
             Schedules are saved paused.",
        );
        let work = state.view.hosts.work(cx.env);
        let listed = work.map_or_else(Vec::new, |w| of_bot(&w.tree.schedules, &cx.bot.id));
        if listed.is_empty() {
            parts::note(ui, theme, "No schedules yet.");
        }
        let now = time::now_ms();
        for (schedule, place) in &listed {
            ui.push_id(&schedule.id, |ui| {
                self.row(ui, draw, cx, schedule, place, now);
            });
        }
        self.change.status(ui, theme);
        if self.draft.is_some() {
            self.form(ui, draw, cx);
        } else if parts::button(
            ui,
            theme,
            Weight::Plain,
            "New schedule…",
            !self.saving.busy(),
        ) {
            self.refused = None;
            self.draft = Some(Draft::default());
        }
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        draw: &Draw<'_>,
        cx: &Cx<'_>,
        schedule: &Schedule,
        place: &str,
        now: u64,
    ) {
        let theme = draw.theme;
        ui.horizontal(|ui| {
            ui.label(RichText::new(&schedule.name).strong());
            let (word, tone) = tsumugi_core::tone::schedule(schedule.enabled);
            ui.label(RichText::new(word).size(12.).color(theme.tone(tone)));
        });
        let when = format!(
            "{} · {} · {place}",
            schedule.cadence.describe(),
            schedule.timezone
        );
        parts::note(ui, theme, &when);
        if let Some(next) = schedule.next_ms {
            let next = format!("Next {}", time::until(next.saturating_sub(now)));
            parts::note(ui, theme, &next);
        }
        if let Some(run) = &schedule.last {
            ui.horizontal(|ui| {
                let since = time::ago(now.saturating_sub(run.due_ms));
                parts::note(ui, theme, &format!("Last {since} ·"));
                let tone = tsumugi_core::tone::run_outcome(run.outcome);
                let outcome = run.outcome.word().replace('_', " ");
                ui.label(RichText::new(outcome).size(12.).color(theme.tone(tone)));
                if let Some(note) = &run.note {
                    parts::note(ui, theme, &format!("· {note}"));
                }
            });
        }
        if let Some(held) = schedule.held_ms {
            let held = format!("Tick held since {}", time::ago(now.saturating_sub(held)));
            parts::note(ui, theme, &held);
        }
        let idle = !self.change.busy();
        ui.horizontal(|ui| {
            let enabled = !schedule.enabled;
            let label = if enabled { "Enable" } else { "Pause" };
            let mut ask = None;
            if parts::button(ui, theme, Weight::Plain, label, idle) {
                let id = schedule.id.clone();
                ask = Some(Ask::SetScheduleEnabled { id, enabled });
            }
            if parts::button(ui, theme, Weight::Plain, "Run now", idle) {
                let id = schedule.id.clone();
                ask = Some(Ask::RunSchedule { id });
            }
            if parts::button(ui, theme, Weight::Danger, "Delete schedule", idle) {
                self.asking = Some(schedule.id.clone());
            }
            if let Some(ask) = ask {
                self.change.send(draw.state, cx.env, ask);
            }
        });
        if self.asking.as_ref() != Some(&schedule.id) {
            return;
        }
        ui.label(format!("Delete {}?", schedule.name));
        parts::note(
            ui,
            theme,
            "Its times are no longer run. Issues it already queued are left alone.",
        );
        ui.horizontal(|ui| {
            if parts::button(ui, theme, Weight::Plain, "Cancel", idle) {
                self.asking = None;
            }
            if parts::button(ui, theme, Weight::Danger, "Delete", idle) {
                let id = schedule.id.clone();
                self.change
                    .send(draw.state, cx.env, Ask::DeleteSchedule { id });
            }
        });
    }

    fn form(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, cx: &mut Cx<'_>) {
        let theme = draw.theme;
        let Some(draft) = &mut self.draft else {
            return;
        };
        let busy = self.saving.busy();
        let owner = Owner::Bot(cx.bot.id.clone());
        let mut cancel = false;
        let mut save = None;
        ui.add_enabled_ui(!busy, |ui| {
            parts::field(ui, theme, cx.editing, "Schedule name", &mut draft.name, 1);
            parts::field(ui, theme, cx.editing, "Prompt", &mut draft.prompt, 3);
            ui.horizontal_wrapped(|ui| {
                let modes = MODES.map(|mode| (mode, mode_label(mode).to_string()));
                parts::select(
                    ui,
                    theme,
                    cx.editing,
                    "schedule-mode",
                    &mut draft.mode,
                    modes,
                );
                let triggers = TRIGGERS.map(|word| (word.to_string(), word.to_string()));
                parts::select(
                    ui,
                    theme,
                    cx.editing,
                    "schedule-trigger",
                    &mut draft.trigger,
                    triggers,
                );
            });
            if draft.trigger == "every" {
                parts::field(
                    ui,
                    theme,
                    cx.editing,
                    "Interval (30, 30m or 2h; 5 minutes to 24 hours)",
                    &mut draft.every,
                    1,
                );
            } else {
                parts::field(
                    ui,
                    theme,
                    cx.editing,
                    "Time (HH:MM; minutes only when hourly)",
                    &mut draft.at,
                    1,
                );
                if draft.trigger == "weekly" {
                    parts::field(ui, theme, cx.editing, "Days (mon,thu)", &mut draft.days, 1);
                }
                parts::field(
                    ui,
                    theme,
                    cx.editing,
                    "Time zone (empty: this machine's)",
                    &mut draft.zone,
                    1,
                );
            }
        });
        if let Some(text) = &self.refused {
            parts::failed(ui, theme, text);
        }
        self.saving.status(ui, theme);
        ui.horizontal(|ui| {
            cancel = parts::button(ui, theme, Weight::Plain, "Cancel", !busy);
            let ready = !busy && draft.is_ready(&owner);
            let label = if busy { "Saving…" } else { "Save schedule" };
            if parts::button(ui, theme, Weight::Primary, label, ready) {
                save = Some(draft.schedule(&owner));
            }
        });
        match save {
            Some(Ok(new)) => {
                self.refused = None;
                self.saving.send(draw.state, cx.env, Ask::SaveSchedule(new));
            }
            Some(Err(text)) => self.refused = Some(text),
            None => {}
        }
        if cancel {
            self.draft = None;
            self.refused = None;
        }
    }
}
