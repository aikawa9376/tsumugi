//! Host reads scoped to the bot or environment on display.
use super::{Answer, Ask, Draw, Msg, RichText, Ui, a11y, d, egui};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_core::icons::Icon;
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
            .add(
                egui::Label::new(RichText::new(label).size(12.).line_height(Some(19.2)))
                    .wrap()
                    .sense(egui::Sense::click()),
            )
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
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(8, 0))
            .show(ui, |ui| {
                for row in roster {
                    let standing = login(&row.id);
                    profile(ui, draw, &row, standing);
                    ui.spacing_mut().item_spacing.y = 6.;
                    let note = |ui: &mut Ui, text: &str| {
                        let text = RichText::new(text).size(11.);
                        let ink = draw.theme.var("--text-3");
                        ui.add(egui::Label::new(text.color(ink)).truncate());
                    };
                    if row.reports_usage && row.status != d::UsageStatus::Limits {
                        note(ui, row.status.word());
                    } else if row.reports_usage {
                        for g in &row.gauges {
                            super::limit(ui, draw, g, state.view.config.settings.usage_left);
                        }
                        let estimate = details.estimates.get(row.id.as_str());
                        if let Some(line) = estimate.and_then(|e| e.line(now)) {
                            let text = RichText::new(line).size(11.);
                            let ink = draw.theme.var("--text-3");
                            ui.add(egui::Label::new(text.color(ink)).truncate());
                        }
                    }
                    ui.add_space(14.);
                }
            });
    }
}

/// The first line of a profile: its agent, its name, whether it is the
/// default, how its login stands and what opens its agent's usage page.
fn profile(ui: &mut Ui, draw: &mut Draw<'_>, row: &d::ProfileRow, standing: Option<LoginStanding>) {
    let theme = draw.theme;
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.), egui::Sense::hover());
    let y = rect.center().y;
    let square =
        |x: f32, side: f32| egui::Rect::from_center_size(egui::pos2(x, y), egui::Vec2::splat(side));
    let agent = square(rect.left() + 8., 16.);
    (draw.pictures).agent(ui, row.agent, agent, theme.var("--text-2"));
    let mut right = rect.right();
    if let Some(url) = &row.usage_url {
        let at = square(right - 11., 22.);
        let r = ui.interact(
            at,
            ui.scope_id().with(("usage", &row.id)),
            egui::Sense::click(),
        );
        let tip = format!("Open {} usage settings in your browser", row.agent.label());
        a11y::button(&r, &tip);
        let mut ink = theme.var("--text-3");
        if r.hovered() {
            ui.painter().rect_filled(at, 4., theme.var("--raised"));
            ink = theme.var("--text");
        }
        (draw.pictures).icon(ui, Icon::ArrowUpRight, at.shrink(4.), ink);
        if r.on_hover_text(tip).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
        right -= 28.;
    }
    match standing {
        Some(LoginStanding::LoggedIn) => {
            let ink = theme.var("--done");
            (draw.pictures).icon(ui, Icon::Check, square(right - 7., 13.), ink);
            right -= 20.;
        }
        Some(other) => {
            let (ink, tint) = match other {
                LoginStanding::LoggedOut => ("--wait", "--wait-tint-soft"),
                LoginStanding::Missing => ("--fail", "--fail-tint"),
                _ => ("--text-3", "--raised"),
            };
            let ink = theme.var(ink);
            let font = egui::FontId::proportional(11.);
            let word = ui.painter().layout_no_wrap(other.label().into(), font, ink);
            let size = word.size() + egui::vec2(12., 2.);
            let at = egui::pos2(right - size.x, y - size.y / 2.);
            let chip = egui::Rect::from_min_size(at, size);
            ui.painter().rect_filled(chip, 4., theme.var(tint));
            ui.painter().galley(at + egui::vec2(6., 1.), word, ink);
            right = at.x - 6.;
        }
        None => (),
    }
    let left = rect.left() + 22.;
    let aside = row.default.then(|| {
        let font = egui::FontId::proportional(11.);
        let ink = theme.var("--text-3");
        ui.painter().layout_no_wrap("default".into(), font, ink)
    });
    let kept = aside.as_ref().map_or(0., |a| a.size().x + 6.);
    let font = egui::FontId::proportional(13.);
    let ink = theme.var("--text");
    let room = right - left - kept;
    let name = crate::theme::line(ui.painter(), &row.name, font, ink, room);
    let after = left + name.size().x + 6.;
    let place = |x: f32, g: &egui::Galley| egui::pos2(x, y - g.size().y / 2.);
    ui.painter().galley(place(left, &name), name.clone(), ink);
    if let Some(aside) = aside {
        ui.painter()
            .galley(place(after, &aside), aside.clone(), ink);
    }
}
