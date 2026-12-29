//! Host reads scoped to the bot or environment on display.
use super::{Answer, Ask, Draw, Msg, RichText, Ui, a11y, d, egui, rows};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_model::{
    EnvironmentId, State,
    bot::Bot,
    catch_up::PreviousReply,
    profile::{LoginStanding, ProfileId},
    time::ago,
};

#[derive(PartialEq)]
struct Turn {
    env: EnvironmentId,
    project: String,
    bot: String,
    session: Option<(String, State)>,
}

#[derive(Default)]
pub(super) struct Previous {
    turn: Option<Turn>,
    pending: Option<mpsc::Receiver<Answer>>,
    reply: Option<PreviousReply>,
    expanded: bool,
}

pub(super) fn reply_text(text: &str, expanded: bool) -> String {
    let mut lines = text
        .lines()
        .filter(|l| expanded || !l.trim().is_empty())
        .map(|line| {
            let tail = line.trim_start_matches('#');
            let line = if tail.len() < line.len() {
                tail.strip_prefix(' ').unwrap_or(line)
            } else {
                line
            };
            line.replace("**", "").replace('`', "")
        });
    let mut shown = lines
        .by_ref()
        .take(if expanded { usize::MAX } else { 3 })
        .collect::<Vec<_>>()
        .join("\n");
    if lines.next().is_some() {
        shown.push('…');
    }
    shown
}

impl Previous {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        bot: &Bot,
        session: Option<(String, State)>,
        now: u64,
    ) {
        let env = &draw.state.view.details.shown.environment;
        if !matches!(draw.state.hosts.get(env).map(|h|&h.link),Some(tsumugi_core::host::Link::Ready{version}) if *version>=tsumugi_protocol::BOT_WIDGET)
        {
            *self = Self::default();
            return;
        }
        let turn = Turn {
            env: env.clone(),
            project: bot.project.clone(),
            bot: bot.id.clone(),
            session,
        };
        if self.turn.as_ref() != Some(&turn) {
            let (tx, rx) = mpsc::channel();
            draw.state.ask_in(
                env,
                Ask::ReadBotLatestReply {
                    project: turn.project.clone(),
                    bot: turn.bot.clone(),
                },
                move |answer| {
                    let _ = tx.send(answer);
                    vec![]
                },
            );
            *self = Self {
                turn: Some(turn),
                pending: Some(rx),
                ..Self::default()
            };
        }
        if let Some(rx) = self.pending.take() {
            match rx.try_recv() {
                Ok(Answer::BotLatestReply(read)) => self.reply = read.previous,
                Err(mpsc::TryRecvError::Empty) => self.pending = Some(rx),
                _ => {}
            }
        }
        let Some(reply) = &self.reply else { return };
        let action = if self.expanded {
            "Open the conversation's summary"
        } else {
            "Read full reply"
        };
        let mut label = format!(
            "{} · {}\n{}",
            reply.heading(),
            ago(now.saturating_sub(reply.at_ms)),
            reply_text(&reply.text, self.expanded)
        );
        if self.expanded {
            label.push('\n');
            label.push_str(action);
        }
        let r = ui
            .add(egui::Button::new(RichText::new(label).size(12.)).wrap())
            .on_hover_text(action);
        a11y::button(&r, action);
        if r.clicked() {
            if self.expanded {
                draw.out
                    .push(Msg::EndedShow(env.clone(), reply.code.clone()));
            } else {
                self.expanded = true;
            }
        }
    }
}

struct Probe {
    id: ProfileId,
    at: Instant,
    pending: Option<mpsc::Receiver<Answer>>,
    standing: Option<LoginStanding>,
}

#[derive(Default)]
pub(super) struct Agents {
    env: Option<EnvironmentId>,
    probes: Vec<Probe>,
}

pub(super) fn stale(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at) >= Duration::from_secs(60)
}

impl Agents {
    pub(super) fn show(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, now: u64) {
        let state = draw.state;
        let env = &state.view.details.shown.environment;
        let connected = state.connected_in(env);
        if !connected || self.env.as_ref() != Some(env) {
            self.probes.clear();
            self.env = Some(env.clone());
        }
        let Some(work) = state.hosts.work(env) else {
            return;
        };
        let settings = state.hosts.settings(env, &state.view.config.settings);
        if connected {
            let time = Instant::now();
            self.probes
                .retain(|p| settings.profiles.iter().any(|s| s.id == p.id));
            for profile in &settings.profiles {
                if let Some(p) = self.probes.iter_mut().find(|p| p.id == profile.id) {
                    if let Some(rx) = p.pending.take() {
                        match rx.try_recv() {
                            Ok(Answer::LoginStanding { standing }) => p.standing = Some(standing),
                            Err(mpsc::TryRecvError::Empty) => p.pending = Some(rx),
                            _ => p.standing = None,
                        }
                    }
                    if p.pending.is_some() || !stale(p.at, time) {
                        continue;
                    }
                }
                let (tx, rx) = mpsc::channel();
                state.ask_in(
                    env,
                    Ask::LoginStanding {
                        profile: profile.id.clone(),
                        after: None,
                    },
                    move |answer| {
                        let _ = tx.send(answer);
                        vec![]
                    },
                );
                // What was known stands until the new answer.
                let known = self.probes.iter().position(|p| p.id == profile.id);
                let standing = known.and_then(|at| self.probes.remove(at).standing);
                self.probes.push(Probe {
                    id: profile.id.clone(),
                    at: time,
                    pending: Some(rx),
                    standing,
                });
            }
        }
        let login = |id: &ProfileId| {
            self.probes
                .iter()
                .find(|p| &p.id == id)
                .and_then(|p| p.standing)
        };
        let empty = tsumugi_protocol::DetailsWork::default();
        let details = state.readings.get(env).unwrap_or(&empty);
        let roster = d::usage_roster(d::profile_rows(
            settings,
            &work.agents,
            &details.usage,
            &details.unavailable,
            login,
            now,
        ));
        for row in roster {
            ui.horizontal_wrapped(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(16.), egui::Sense::hover());
                draw.pictures
                    .agent(ui, row.agent, rect, draw.theme.var("--text-2"));
                ui.label(RichText::new(&row.name).font(crate::theme::bold(12.)));
                if row.default {
                    ui.colored_label(draw.theme.var("--text-3"), "Default");
                }
                if let Some(standing) = login(&row.id) {
                    ui.colored_label(
                        draw.theme.var(if standing == LoginStanding::LoggedIn {
                            "--done"
                        } else {
                            "--text-3"
                        }),
                        standing.label(),
                    );
                }
                if let Some(url) = &row.usage_url {
                    ui.hyperlink_to("Usage", url);
                }
            });
            if !row.reports_usage {
                continue;
            }
            if row.status != d::UsageStatus::Limits {
                ui.colored_label(draw.theme.var("--text-3"), row.status.word());
                continue;
            }
            for g in row.gauges {
                let value = g.shown(state.view.config.settings.usage_left);
                let ink = draw.theme.var(if g.warning() { "--wait" } else { "--run" });
                rows::gauge(ui, draw, None, (&g.label, &value), g.used as f32, ink)
                    .on_hover_text(g.note);
            }
            if let Some(line) = details
                .estimates
                .get(row.id.as_str())
                .and_then(|e| e.line(now))
            {
                ui.colored_label(draw.theme.var("--text-3"), line);
            }
        }
    }
}
