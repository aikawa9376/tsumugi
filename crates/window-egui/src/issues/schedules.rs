//! Schedules: the environment's in the issue sheet and a bot's in its own.
//! Both list what each runs and when, how its last time ended and the switch
//! that allows it to run, and make new ones with the same form.
use super::{answered, ask};
use crate::{forms::parts, pictures::Portrait, sidebar::Draw};
use eframe::egui::{self, Sense, Ui, vec2};
use std::sync::mpsc;
use tsumugi_core::{
    schedules::{Draft, MODES, Owner, TRIGGERS, mode_label},
    tone,
    tree::{listed, listed_projects},
};
use tsumugi_model::{EnvironmentId, NewSchedule, Schedule, ScheduleTarget, time};
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::schedules::{INTERVAL_RANGE, Rows, destinations, refusal, target_label};

/// The listed schedules and the form that makes another.
#[derive(Default)]
pub(crate) struct Editor {
    draft: Draft,
    /// Whether the form shows, which is opened on demand.
    open: bool,
    /// The running session chosen to be woken, empty for the queue.
    code: String,
    saving: Option<mpsc::Receiver<Answer>>,
    error: Option<String>,
    rows: Rows,
    changing: Option<(String, mpsc::Receiver<Answer>)>,
}

impl Editor {
    /// Every schedule of the environment, in the issue sheet; a new one
    /// queues an issue of `dir` or wakes a session.
    pub(crate) fn directory(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        env: &EnvironmentId,
        dir: &str,
        editing: &mut bool,
    ) {
        let theme = draw.theme;
        let work = draw.state.view.hosts.work(env);
        let projects = listed_projects(work);
        let schedules: Vec<_> = work
            .map(|w| w.tree.schedules.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|schedule| (schedule.clone(), target_label(schedule, projects)))
            .collect();
        parts::section(ui, theme, "Schedules");
        parts::note(
            ui,
            theme,
            "Schedules are saved paused. Choose the directory queue or a running session. Make \
             bot schedules in the bot's sheet.",
        );
        let owner = Owner::Directory(dir.to_owned());
        self.show(ui, draw, env, &schedules, owner, editing);
    }

    /// The rows of `schedules`, each with where it does its work, and the
    /// form that makes another for `owner`.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        env: &EnvironmentId,
        schedules: &[(Schedule, String)],
        owner: Owner,
        editing: &mut bool,
    ) {
        self.receive();
        let theme = draw.theme;
        ui.push_id("schedules", |ui| {
            if schedules.is_empty() {
                parts::note(ui, theme, "No schedules yet.");
            }
            ui.spacing_mut().item_spacing.y = 8.;
            for (schedule, place) in schedules {
                ui.push_id(&schedule.id, |ui| {
                    egui::Frame::NONE
                        .stroke((1., theme.var("--line-strong")))
                        .corner_radius(6.)
                        .inner_margin(12)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 8.;
                            self.row(ui, draw, env, schedule, place);
                        });
                });
            }
            if self.open {
                self.form(ui, draw, env, owner, editing);
            } else if parts::compact(ui, theme, "New schedule…", self.saving.is_none()).clicked()
            {
                self.error = None;
                self.open = true;
            }
        });
    }

    fn receive(&mut self) {
        if let Some(answer) = answered(&mut self.saving) {
            match refusal(answer) {
                None => {
                    self.draft = std::mem::take(&mut self.draft).next();
                    self.open = false;
                }
                text => self.error = text,
            }
        }
        if let Some((id, waiting)) = self.changing.take() {
            let mut waiting = Some(waiting);
            match answered(&mut waiting) {
                Some(answer) => self.rows.finish(id, refusal(answer)),
                None => self.changing = waiting.map(|waiting| (id, waiting)),
            }
        }
    }

    fn change(&mut self, draw: &Draw<'_>, env: &EnvironmentId, id: &str, change: Ask) {
        if self.rows.start() {
            let waiting = ask(draw.state, env, change);
            self.changing = Some((id.to_owned(), waiting));
        }
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        env: &EnvironmentId,
        schedule: &Schedule,
        place: &str,
    ) {
        let theme = draw.theme;
        let now = time::now_ms();
        let busy = self.rows.changing;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.;
            if let ScheduleTarget::Bot { bot, .. } = &schedule.target {
                let work = draw.state.view.hosts.work(env);
                let bot = listed_projects(work)
                    .iter()
                    .flat_map(|p| &p.bots)
                    .find(|b| b.id == *bot);
                if let Some(bot) = bot {
                    let (rect, _) = ui.allocate_exact_size(vec2(20., 20.), Sense::hover());
                    let portrait = Portrait::new(env, bot);
                    draw.pictures
                        .portrait(ui, draw.state, &portrait, theme, rect);
                }
            }
            ui.label(
                egui::RichText::new(crate::emoji::plain(&schedule.name))
                    .font(crate::theme::bold(13.)),
            );
            let (word, ink) = tone::schedule(schedule.enabled);
            ui.label(egui::RichText::new(word).size(11.).color(theme.tone(ink)));
        });
        let when = schedule.cadence.describe();
        parts::note(
            ui,
            theme,
            &format!("{when} · {} · {place}", schedule.timezone),
        );
        if let Some(next) = schedule.next_ms {
            let next = time::until(next.saturating_sub(now));
            ui.label(
                egui::RichText::new(format!("Next {next}"))
                    .size(11.)
                    .color(theme.var("--text-3")),
            );
        }
        if let Some(run) = &schedule.last {
            ui.horizontal_wrapped(|ui| {
                let ago = time::ago(now.saturating_sub(run.due_ms));
                ui.label(
                    egui::RichText::new(format!("Last {ago} ·"))
                        .size(11.)
                        .color(theme.var("--text-3")),
                );
                let ink = theme.tone(tone::run_outcome(run.outcome));
                ui.colored_label(ink, run.outcome.word().replace('_', " "));
                if let Some(note) = &run.note {
                    parts::note(ui, theme, &format!("· {note}"));
                }
            });
        }
        if let Some(held) = schedule.held_ms {
            let ago = time::ago(now.saturating_sub(held));
            parts::note(ui, theme, &format!("Tick held since {ago}"));
        }
        let id = &schedule.id;
        ui.horizontal_wrapped(|ui| {
            let enable = !schedule.enabled;
            let (label, does) = if enable {
                ("Enable", "Allow the times from now on")
            } else {
                ("Pause", "Pause; times that pass are not run")
            };
            if parts::compact(ui, theme, label, !busy)
                .on_hover_text(does)
                .clicked()
            {
                let set = Ask::SetScheduleEnabled {
                    id: id.clone(),
                    enabled: enable,
                };
                self.change(draw, env, id, set);
            }
            if parts::compact(ui, theme, "Run now", !busy).clicked() {
                self.change(draw, env, id, Ask::RunSchedule { id: id.clone() });
            }
            if parts::compact_with_weight(
                ui,
                theme,
                parts::Weight::Danger,
                "Delete schedule",
                !busy,
            )
            .clicked()
            {
                self.rows.ask_delete(id.clone());
            }
        });
        if let Some((failed, text)) = &self.rows.failed
            && failed == id
        {
            parts::failed(ui, theme, text);
        }
        if self.rows.asking.as_ref() == Some(id) {
            ui.label(format!("Delete {}?", schedule.name));
            parts::note(
                ui,
                theme,
                "Its times are no longer run. Issues it already queued are left alone.",
            );
            ui.horizontal_wrapped(|ui| {
                if parts::compact(ui, theme, "Cancel", !busy).clicked() {
                    self.rows.keep();
                }
                if parts::compact_with_weight(ui, theme, parts::Weight::Danger, "Delete", !busy)
                    .clicked()
                {
                    self.change(draw, env, id, Ask::DeleteSchedule { id: id.clone() });
                }
            });
        }
    }

    fn form(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        env: &EnvironmentId,
        owner: Owner,
        editing: &mut bool,
    ) {
        let theme = draw.theme;
        let sessions = if matches!(owner, Owner::Bot(_)) {
            Vec::new()
        } else {
            destinations(listed(draw.state.view.hosts.work(env)))
        };
        let running = sessions.iter().any(|(code, _)| *code == self.code);
        let owner = if matches!(owner, Owner::Directory(_)) && !self.code.is_empty() {
            Owner::Session {
                code: self.code.clone(),
                running,
            }
        } else {
            owner
        };
        let free = self.saving.is_none();
        let draft = &mut self.draft;
        let mut chosen = false;
        ui.add_enabled_ui(free, |ui| {
            parts::field(ui, theme, editing, "Schedule name", &mut draft.name, 1);
            parts::field(ui, theme, editing, "Prompt", &mut draft.prompt, 3);
            if matches!(owner, Owner::Bot(_)) {
                let modes = MODES.map(|mode| (mode, mode_label(mode).to_string()));
                parts::note(ui, theme, "Runs as");
                parts::select(ui, theme, editing, "mode", &mut draft.mode, modes);
            } else {
                let gone = !self.code.is_empty() && !running;
                let gone = gone.then(|| {
                    let text = format!("{} (no longer running)", self.code);
                    (self.code.clone(), text)
                });
                let queue = (String::new(), "Directory queue".to_string());
                let sessions = sessions.iter().map(|(code, name)| {
                    let name = format!("{} ({code})", crate::emoji::plain(name));
                    (code.clone(), name)
                });
                let targets = std::iter::once(queue).chain(gone).chain(sessions);
                parts::note(ui, theme, "Runs in");
                chosen = parts::select(ui, theme, editing, "target", &mut self.code, targets);
            }
            let triggers = TRIGGERS.map(|word| (word.to_string(), word.to_string()));
            parts::note(ui, theme, "Trigger");
            parts::select(ui, theme, editing, "trigger", &mut draft.trigger, triggers);
            if draft.trigger == "every" {
                let label = "Interval in minutes or hours (30, 30m or 2h)";
                parts::field(ui, theme, editing, label, &mut draft.every, 1);
                parts::note(ui, theme, INTERVAL_RANGE);
            } else {
                let label = "Time (HH:MM; minutes only when hourly)";
                parts::field(ui, theme, editing, label, &mut draft.at, 1);
                if draft.trigger == "weekly" {
                    parts::field(ui, theme, editing, "Days (mon,thu)", &mut draft.days, 1);
                }
                let label = "Time zone (empty for this machine's)";
                parts::field(ui, theme, editing, label, &mut draft.zone, 1);
            }
        });
        if chosen {
            self.error = None;
        }
        if let Some(text) = &self.error {
            parts::failed(ui, theme, text);
        }
        let ready = free && self.draft.is_ready(&owner);
        ui.horizontal(|ui| {
            if parts::button(ui, theme, parts::Weight::Plain, "Cancel", free) {
                self.error = None;
                self.open = false;
            }
            let label = if free { "Save schedule" } else { "Saving…" };
            if parts::button(ui, theme, parts::Weight::Primary, label, ready) {
                let made: Result<NewSchedule, String> = self.draft.schedule(&owner);
                match made {
                    Ok(new) => {
                        self.error = None;
                        self.saving = Some(ask(draw.state, env, Ask::SaveSchedule(new)));
                    }
                    Err(text) => self.error = Some(text),
                }
            }
        });
    }
}
