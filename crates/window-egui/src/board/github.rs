//! GitHub issue and pull request thread viewer with full action parity:
//! comment, reply, react, review, resolve, reviewers, draft/ready, close/reopen,
//! merge / auto-merge, fix checks / fix threads, file viewed toggles, and check logs.
use crate::forms::parts;
use crate::{a11y, client::State, review::Actions, sidebar::Draw, theme};
use eframe::egui::{self, Color32, FontId, RichText, ScrollArea, Sense, Ui, vec2};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_core::{
    actions::Action,
    content::{Opening, Tab, WindowId},
    icons::Icon,
    msg::Msg,
    prompt::github_write::{Act, act},
    pull_change,
    viewers::{Github, ViewerAction as V},
};
use tsumugi_model::{
    EnvironmentId,
    github::{Listing, Method, Outcome, PullStage, Thread, Write},
    time::{ago, now_ms, parse_utc},
};
use tsumugi_protocol::{Answer, Ask};

mod files;
mod toolbar;
use crate::tokens::{height, radius, space};
use egui::{CornerRadius, Frame, Margin, Rect, StrokeKind};

const READ_EVERY: Duration = Duration::from_secs(60);

pub(super) fn reviewers_id(id: WindowId) -> egui::Id {
    egui::Id::unique(("github-reviewers", id))
}

#[derive(Default)]
pub(super) struct Page {
    pending: Option<mpsc::Receiver<Result<Box<Thread>, String>>>,
    read: Option<Result<Box<Thread>, String>>,
    next_read: Option<Instant>,
    pub(super) selected: Option<usize>,
    follow: bool,
    entering: Option<String>,
    feedback: Option<crate::review::Feedback>,
}

impl Page {
    pub(super) fn action(&mut self, key: Github, t: &Thread, out: &mut Vec<Msg>) {
        match act(key, t, self.selected) {
            Ok(Act::Select(i)) => {
                self.selected = Some(i);
                self.follow = true
            }
            Ok(Act::Compose(aim)) => out.push(Msg::GitHubCompose(aim)),
            Ok(Act::Write(w)) => out.push(Msg::GitHubWrite(w)),
            Ok(Act::Ask(w)) => out.push(Msg::GitHubAsk(w)),
            Ok(Act::Fix(f)) => out.push(Msg::GitHubFix(f)),
            Ok(Act::Reviewers) => self.entering = Some(String::new()),
            Err(why) => out.push(Msg::Notice(why)),
        }
    }

    fn fetch(
        &mut self,
        state: &State,
        environment: &EnvironmentId,
        repository: &std::path::Path,
        listing: Listing,
        number: u64,
    ) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.next_read = Some(Instant::now() + READ_EVERY);
        state.ask_in(
            environment,
            Ask::GitHubThread {
                repository: repository.to_path_buf(),
                listing,
                number,
            },
            move |a| {
                let _ = tx.send(match a {
                    Answer::Thread { thread } => Ok(thread),
                    Answer::Failed { text } => Err(text),
                    _ => Err("Could not read the thread".into()),
                });
                vec![]
            },
        );
    }

    pub(super) fn show(&mut self, ui: &mut Ui, id: WindowId, tab: &Tab, draw: &mut Draw<'_>) {
        let Tab::GitHub {
            environment,
            repository,
            listing,
            number,
        } = tab
        else {
            return;
        };
        let state = draw.state;
        if !state.reaches(environment) {
            ui.label("This host is unavailable");
            return;
        }
        let mut actions = Actions::take(ui, id, tab);
        if let Some(feedback) = &mut self.feedback {
            if state.view.content.windows.focused_window() == Some(id)
                && feedback.show(ui.ctx(), draw, environment, actions.contains(&V::Close))
            {
                self.feedback = None;
            }
            actions.clear();
        }
        if actions.contains(&V::Close) {
            if self.entering.is_some() {
                self.entering = None;
            } else {
                draw.out.push(Msg::Window(Action::WindowQuit));
                return;
            }
        }
        let now_inst = Instant::now();
        let force_reload = actions.contains(&V::Reload);
        if force_reload {
            self.pending = None;
            self.fetch(state, environment, repository, *listing, *number);
        } else if self.pending.is_none()
            && (self.read.is_none() || self.next_read.is_some_and(|at| now_inst >= at))
        {
            self.fetch(state, environment, repository, *listing, *number);
        }
        if let Some(rx) = self.pending.take() {
            match rx.try_recv() {
                Ok(answer) => {
                    // Keep the previous good read if a background refresh fails.
                    let keep_prev = answer.is_err() && matches!(self.read, Some(Ok(_)));
                    if !keep_prev {
                        self.read = Some(answer);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => self.pending = Some(rx),
                Err(_) => {}
            }
        }
        if let Some(next) = self.next_read {
            ui.ctx()
                .request_repaint_after(next.saturating_duration_since(now_inst));
        }

        let slug = tsumugi_core::tree::github(state.hosts.work(environment), repository)
            .map(|r| r.slug.as_str())
            .unwrap_or_default();

        ui.spacing_mut().item_spacing.y = 0.;
        let theme = draw.theme;
        let identity = format!("{slug}#{number}");
        let Some(read) = self.read.take() else {
            band(ui, theme, "--panel", |ui| {
                identifier(ui, theme, &identity);
                ui.spinner();
            });
            return;
        };

        let mut viewed_toggle: Option<(String, String, bool)> = None;
        let mut card_action: Option<(usize, Github)> = None;

        match &read {
            Err(e) => {
                band(ui, theme, "--panel", |ui| {
                    identifier(ui, theme, &identity);
                    let r = toolbar::icon_button(ui, draw, Icon::Refresh, "Refresh thread");
                    if r.clicked() {
                        self.read = None;
                        self.pending = None;
                    }
                });
                ui.label(RichText::new(e).color(draw.theme.var("--fail")));
            }
            Ok(thread) => {
                let is_pull = *listing == Listing::Pulls;
                let stage = thread.pull_stage();
                let is_open = if is_pull {
                    stage.is_some_and(|s| !matches!(s, PullStage::Closed | PullStage::Merged))
                } else {
                    thread.state == "open"
                };
                let reviewers_supported =
                    is_pull && pull_change::supports_handoff(&state.hosts, environment);
                let can_merge = is_pull
                    && is_open
                    && stage != Some(PullStage::Draft)
                    && thread.merge.as_ref().is_none_or(|m| m.may_merge());
                let menu = toolbar::Menu {
                    thread,
                    is_pull,
                    can_merge,
                    selected: self.selected,
                    reviewers: reviewers_supported && is_open && stage != Some(PullStage::Draft),
                    feedback: if is_pull {
                        tsumugi_window_shared::pull_comments::label(
                            &state.hosts,
                            environment,
                            slug,
                            *number,
                        )
                    } else {
                        None
                    },
                };
                band(ui, theme, "--panel", |ui| {
                    identifier(ui, theme, &identity);
                    if self.pending.is_some() {
                        ui.spinner();
                    }
                    let refresh_r = toolbar::icon_button(ui, draw, Icon::Refresh, "Refresh thread");
                    if refresh_r.clicked() {
                        actions.push(V::Reload);
                    }
                    if !thread.item.url.is_empty() {
                        let open_r =
                            toolbar::icon_button(ui, draw, Icon::ArrowUpRight, "Open on GitHub");
                        if open_r.clicked() {
                            draw.out.push(Msg::OpenLink {
                                environment: environment.clone(),
                                url: thread.item.url.clone(),
                                modifier: false,
                            });
                        }
                    }
                    if menu.show(ui, draw, &mut actions) {
                        draw.out.push(Msg::WindowFocus(id));
                        self.feedback = Some(crate::review::Feedback::open(
                            state,
                            environment,
                            slug,
                            *number,
                        ));
                        ui.ctx().request_repaint();
                    }
                });
                let mut delta = 0.;
                let mut area = ScrollArea::vertical().auto_shrink([false, false]);
                let mut clicked_reload = false;
                for action in actions {
                    match action {
                        V::Reload => clicked_reload = true,
                        V::Github(Github::Reviewers)
                            if !pull_change::supports_handoff(&state.hosts, environment) =>
                        {
                            draw.out
                                .push(Msg::Notice("The host cannot request reviewers".into()))
                        }
                        V::Github(key) => {
                            draw.out.push(Msg::WindowFocus(id));
                            self.action(key, thread, draw.out)
                        }
                        V::CopyPath => ui.ctx().copy_text(thread.item.url.clone()),
                        V::ScrollUp => delta += 22.,
                        V::ScrollDown => delta -= 22.,
                        V::ScrollHalfUp => delta += ui.available_height() / 2.,
                        V::ScrollHalfDown => delta -= ui.available_height() / 2.,
                        V::ScrollTop => area = area.vertical_scroll_offset(0.),
                        V::ScrollBottom => area = area.vertical_scroll_offset(f32::MAX),
                        _ => (),
                    }
                }
                if clicked_reload {
                    self.pending = None;
                    self.fetch(state, environment, repository, *listing, *number);
                }

                // Inline reviewer request bar.
                if let Some(text) = &mut self.entering {
                    let mut submit = false;
                    let mut cancel = false;
                    band(ui, theme, "--surface-faint", |ui| {
                        ui.label(
                            RichText::new("Reviewers:")
                                .size(12.)
                                .color(draw.theme.var("--text-2")),
                        );
                        let r = ui.add(
                            egui::TextEdit::singleline(text)
                                .id(reviewers_id(id))
                                .hint_text("login, organization/team")
                                .desired_width(240.),
                        );
                        a11y::field(&r, "GitHub reviewer logins or teams");
                        if !r.has_focus() {
                            r.request_focus();
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            cancel = true;
                        } else if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }
                        let valid = pull_change::reviewers(text).is_ok();
                        let sr = parts::compact(ui, draw.theme, "Request reviewers", valid);
                        a11y::button(&sr, "Submit reviewer request");
                        if sr.clicked() {
                            submit = true;
                        }
                        let cr = parts::compact(ui, draw.theme, "Cancel", true);
                        a11y::button(&cr, "Cancel reviewer request");
                        if cr.clicked() {
                            cancel = true;
                        }
                    });
                    if submit {
                        match pull_change::may_request_reviewers(thread)
                            .and_then(|()| pull_change::reviewers(text))
                        {
                            Ok(add) => {
                                draw.out.extend([
                                    Msg::WindowFocus(id),
                                    Msg::GitHubAsk(Write::Reviewers { add }),
                                ]);
                                self.entering = None;
                            }
                            Err(why) => draw.out.push(Msg::Notice(why)),
                        }
                    } else if cancel {
                        self.entering = None;
                    }
                }

                let now = now_ms();
                area.show(ui, |ui| {
                    if delta != 0. {
                        ui.scroll_with_delta(egui::vec2(0., delta))
                    }
                    let side = gutter(ui.available_width());
                    let width = (ui.available_width() - 2. * side).max(0.);
                    ui.add_space(space::XL);
                    ui.horizontal(|ui| {
                        ui.add_space(side);
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            heading(ui, theme, thread, stage);
                            ui.add_space(space::XL);
                            // Conversation posts.
                            for (i, p) in thread.posts().enumerate() {
                                if i > 0 {
                                    ui.add_space(space::LG);
                                }
                                let is_selected = self.selected == Some(i);
                                let card_r = Frame::NONE
                                    .fill(theme.var("--panel"))
                                    .corner_radius(radius::MD)
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        let (select, action) = post_header(ui, draw, p, now);
                                        if select {
                                            self.selected = Some(i);
                                            draw.out.push(Msg::WindowFocus(id));
                                        }
                                        if let Some(action) = action {
                                            card_action = Some((i, action));
                                        }
                                        divider(ui, theme);
                                        if !p.body.trim().is_empty() {
                                            Frame::NONE
                                                .inner_margin(Margin::symmetric(16, 12))
                                                .show(ui, |ui| {
                                                    crate::details::markdown(ui, &p.body, draw);
                                                });
                                        }
                                        if !p.reactions.is_empty() {
                                            Frame::NONE
                                                .inner_margin(Margin {
                                                    left: 16,
                                                    right: 16,
                                                    top: if p.body.trim().is_empty() {
                                                        8
                                                    } else {
                                                        0
                                                    },
                                                    bottom: 12,
                                                })
                                                .show(ui, |ui| {
                                                    ui.horizontal_wrapped(|ui| {
                                                        for rx in &p.reactions {
                                                            pill(
                                                                ui,
                                                                &format!(
                                                                    "{} {}",
                                                                    reaction_emoji(&rx.content),
                                                                    rx.count
                                                                ),
                                                                FontId::proportional(12.),
                                                                theme.var("--text"),
                                                                Color32::TRANSPARENT,
                                                                theme.var("--line"),
                                                            );
                                                        }
                                                    });
                                                });
                                        }
                                    });
                                let stroke = if is_selected {
                                    (2., theme.accent)
                                } else {
                                    (1., theme.var("--line"))
                                };
                                ui.painter().rect_stroke(
                                    card_r.response.rect,
                                    radius::MD,
                                    stroke,
                                    StrokeKind::Inside,
                                );
                                if self.follow && is_selected {
                                    card_r.response.scroll_to_me(Some(egui::Align::Min));
                                    self.follow = false;
                                }
                            }

                            // Pull request files with viewed toggle and coloured diff patches.
                            if !thread.files.is_empty() {
                                ui.add_space(8.);
                                let viewed_n = thread.files.iter().filter(|f| f.viewed).count();
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("Files ({})", thread.files.len()))
                                            .font(theme::bold(13.)),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{viewed_n} of {} viewed",
                                            thread.files.len()
                                        ))
                                        .size(12.)
                                        .color(theme.var("--text-3")),
                                    );
                                });
                                ui.add_space(4.);
                                for f in &thread.files {
                                    ui.horizontal(|ui| {
                                        if !thread.pull_id.is_empty() {
                                            let mut v = f.viewed;
                                            let cb = parts::check(ui, &mut v, "");
                                            a11y::toggle(
                                                &cb,
                                                f.viewed,
                                                &format!("Mark {} viewed", f.path),
                                            );
                                            if cb.changed() {
                                                viewed_toggle = Some((
                                                    thread.pull_id.clone(),
                                                    f.path.clone(),
                                                    v,
                                                ));
                                            }
                                        }
                                        ui.collapsing(
                                            format!(
                                                "{}  +{} −{}",
                                                f.path, f.additions, f.deletions
                                            ),
                                            |ui| {
                                                if let Some(patch) = &f.patch {
                                                    for line in patch.lines() {
                                                        let ink = if line.starts_with('+')
                                                            && !line.starts_with("+++")
                                                        {
                                                            theme.var("--done")
                                                        } else if line.starts_with('-')
                                                            && !line.starts_with("---")
                                                        {
                                                            theme.var("--fail")
                                                        } else if line.starts_with("@@") {
                                                            theme.var("--coord")
                                                        } else {
                                                            theme.var("--text-2")
                                                        };
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(line)
                                                                    .monospace()
                                                                    .size(12.)
                                                                    .color(ink),
                                                            )
                                                            .extend()
                                                            .selectable(true),
                                                        );
                                                    }
                                                } else {
                                                    ui.label(
                                                        RichText::new("(patch unavailable)")
                                                            .size(12.)
                                                            .color(theme.var("--text-3")),
                                                    );
                                                }
                                            },
                                        );
                                    });
                                }
                            }

                            // Pull request checks with outcome icons and log links.
                            if !thread.checks.is_empty() {
                                ui.add_space(8.);
                                ui.label(
                                    RichText::new(format!("Checks ({})", thread.checks.len()))
                                        .font(theme::bold(13.)),
                                );
                                ui.add_space(4.);
                                for check in &thread.checks {
                                    let (icon, ink_var) = match check.outcome {
                                        Outcome::Failed => (Icon::X, "--fail"),
                                        Outcome::Pending => (Icon::Loader, "--run"),
                                        Outcome::Passed => (Icon::Check, "--done"),
                                        Outcome::Skipped => (Icon::SquareMinus, "--text-3"),
                                    };
                                    let (rect, r) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), 24.),
                                        Sense::click(),
                                    );
                                    a11y::button_for(&r, "Open check", &check.name);
                                    if r.hovered() {
                                        ui.painter().rect_filled(rect, 4., theme.var("--select"));
                                    }
                                    let icon_rect = egui::Rect::from_center_size(
                                        egui::pos2(rect.left() + 12., rect.center().y),
                                        vec2(13., 13.),
                                    );
                                    draw.pictures.icon(ui, icon, icon_rect, theme.var(ink_var));
                                    let name_ink = if check.outcome == Outcome::Failed {
                                        theme.var("--fail")
                                    } else {
                                        theme.var("--text")
                                    };
                                    ui.painter().text(
                                        egui::pos2(rect.left() + 26., rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        &check.name,
                                        FontId::proportional(12.5),
                                        name_ink,
                                    );
                                    if !check.by.is_empty() {
                                        ui.painter().text(
                                            egui::pos2(rect.right() - 8., rect.center().y),
                                            egui::Align2::RIGHT_CENTER,
                                            &check.by,
                                            FontId::proportional(12.),
                                            theme.var("--text-3"),
                                        );
                                    }
                                    let r = if check.said.is_empty() {
                                        r
                                    } else {
                                        r.on_hover_text(&check.said)
                                    };
                                    if r.clicked() {
                                        if let Some(thing) = Tab::check_log(
                                            environment.clone(),
                                            repository.clone(),
                                            *number,
                                            check,
                                        ) {
                                            draw.out.push(Msg::Show {
                                                thing,
                                                place: None,
                                                how: Some(Opening::Existing),
                                            });
                                        } else if !check.link.is_empty() {
                                            draw.out.push(Msg::OpenLink {
                                                environment: environment.clone(),
                                                url: check.link.clone(),
                                                modifier: false,
                                            });
                                        }
                                    }
                                }
                            }
                            ui.add_space(space::XXL);
                        });
                    });
                });
                if let Some((idx, key)) = card_action {
                    self.selected = Some(idx);
                    draw.out.push(Msg::WindowFocus(id));
                    self.action(key, thread, draw.out);
                }
                if let Some((pull, path, viewed)) = viewed_toggle {
                    draw.out.extend([
                        Msg::WindowFocus(id),
                        Msg::GitHubWrite(Write::Viewed { pull, path, viewed }),
                    ]);
                }
            }
        }
        self.read = Some(read);
    }
}

pub(super) fn has_failing_checks(thread: &Thread) -> bool {
    thread.checks.iter().any(|c| c.outcome == Outcome::Failed)
}

pub(super) fn has_unresolved_threads(thread: &Thread) -> bool {
    thread
        .posts()
        .any(|p| p.thread.as_ref().is_some_and(|t| !t.resolved))
}

pub(super) fn draft_ready_label(stage: Option<PullStage>) -> Option<&'static str> {
    match stage? {
        PullStage::Draft => Some("Mark ready"),
        PullStage::Closed | PullStage::Merged => None,
        _ => Some("Convert to draft"),
    }
}

pub(super) fn close_reopen_label(
    is_pull: bool,
    state: &str,
    stage: Option<PullStage>,
) -> Option<&'static str> {
    if is_pull {
        match stage {
            Some(PullStage::Merged) => None,
            Some(PullStage::Closed) => Some("Reopen"),
            Some(_) => Some("Close"),
            None => None,
        }
    } else if state == "closed" {
        Some("Reopen")
    } else {
        Some("Close")
    }
}

pub(super) fn merge_methods(thread: &Thread) -> Vec<Method> {
    thread
        .merge
        .as_ref()
        .and_then(|m| m.methods.as_ref())
        .map(|m| m.allowed.clone())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| Method::ALL.to_vec())
}

pub(super) fn reaction_emoji(content: &str) -> &str {
    match content {
        "+1" => "👍",
        "-1" => "👎",
        "laugh" => "😄",
        "confused" => "😕",
        "heart" => "❤️",
        "hooray" => "🎉",
        "rocket" => "🚀",
        "eyes" => "👀",
        other => other,
    }
}

fn gutter(width: f32) -> f32 {
    ((width - 860.) / 2.).max(space::XL)
}
fn metadata_width(available: f32, actions: f32) -> Option<f32> {
    (available >= actions + 180.).then_some(available - actions - space::BASE)
}
fn label_width(left: f32, right: f32) -> f32 {
    (right - left - space::BASE).max(0.)
}

const TOP: CornerRadius = CornerRadius {
    nw: radius::MD as u8,
    ne: radius::MD as u8,
    sw: 0,
    se: 0,
};

fn divider(ui: &mut Ui, theme: &theme::Theme) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter().rect_filled(rect, 0., theme.var("--divider"));
}

fn band(ui: &mut Ui, theme: &theme::Theme, fill: &str, add: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .fill(theme.var(fill))
        .inner_margin(Margin::symmetric(16, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(space::MD, space::MD);
            ui.horizontal_wrapped(add);
        });
    divider(ui, theme);
}

fn identifier(ui: &mut Ui, theme: &theme::Theme, id: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(id)
                .font(FontId::monospace(12.5))
                .color(theme.var("--text-2")),
        )
        .truncate(),
    )
    .on_hover_text(id);
}

fn pill(ui: &mut Ui, label: &str, font: FontId, ink: Color32, fill: Color32, line: Color32) {
    let text = theme::line(ui.painter(), label, font, ink, ui.max_rect().width() - 12.);
    let (rect, r) = ui.allocate_exact_size(text.size() + vec2(12., 4.), Sense::hover());
    ui.painter()
        .rect(rect, radius::SM, fill, (1., line), StrokeKind::Inside);
    if text.elided {
        r.on_hover_text(label);
    }
    ui.painter().galley(rect.min + vec2(6., 2.), text, ink);
}

fn heading(ui: &mut Ui, theme: &theme::Theme, thread: &Thread, stage: Option<PullStage>) {
    ui.add(
        egui::Label::new(
            RichText::new(&thread.item.title)
                .font(theme::bold(22.))
                .line_height(Some(28.))
                .color(theme.var("--text")),
        )
        .wrap(),
    );
    ui.add_space(space::BASE);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(space::BASE, space::MD);
        state_pill(ui, theme, &thread.state, stage);
        if let Some(pull) = &thread.item.pull {
            pill(
                ui,
                &format!("{} → {}", pull.head, pull.base),
                FontId::monospace(12.),
                theme.var("--text-2"),
                theme.var("--raised"),
                theme.var("--line"),
            );
            for (label, color) in [
                (format!("+{}", pull.additions), "--done"),
                (format!("−{}", pull.deletions), "--fail"),
            ] {
                ui.label(
                    RichText::new(label)
                        .font(FontId::monospace(12.))
                        .color(theme.var(color)),
                );
            }
            if let Some(m) = &thread.merge {
                if m.conflicting {
                    pill(
                        ui,
                        "Conflicts",
                        FontId::proportional(11.5),
                        theme.var("--fail"),
                        theme.var("--fail-tint"),
                        Color32::TRANSPARENT,
                    );
                }
                if let Some(method) = m.auto {
                    pill(
                        ui,
                        &format!("Auto-merge ({})", method.label()),
                        FontId::proportional(11.5),
                        theme.var("--coord"),
                        theme.var("--coord-tint"),
                        Color32::TRANSPARENT,
                    );
                }
            }
        }
        for label in &thread.item.labels {
            pill(
                ui,
                &label.name,
                FontId::proportional(11.5),
                theme.var("--text-2"),
                Color32::TRANSPARENT,
                theme.var("--line-strong"),
            );
        }
    });
}

fn post_header(
    ui: &mut Ui,
    draw: &Draw<'_>,
    p: &tsumugi_model::github::Post,
    now: u64,
) -> (bool, Option<Github>) {
    let theme = draw.theme;
    let mut buttons = vec![("Reply", "Reply to post", Github::Reply)];
    if !p.id.is_empty() {
        buttons.push(("React", "React to post", Github::React));
    }
    if let Some(t) = &p.thread {
        let label = if t.resolved { "Unresolve" } else { "Resolve" };
        buttons.push((label, label, Github::Resolve));
    }
    let buttons = buttons
        .into_iter()
        .map(|(word, name, key)| {
            let g = ui.painter().layout_no_wrap(
                word.into(),
                FontId::proportional(11.5),
                theme.var("--text-2"),
            );
            (g, name, key)
        })
        .collect::<Vec<_>>();
    let total = buttons
        .iter()
        .map(|(g, ..)| g.size().x + 12. + space::SM)
        .sum::<f32>()
        - space::SM;
    let width = ui.available_width();
    let available = (width - 28.).max(0.);
    let meta = metadata_width(available, total);
    let h = height::BAND_BUTTON;
    let (rect, row) = ui.allocate_exact_size(
        vec2(
            width,
            16. + h + if meta.is_none() { h + space::SM } else { 0. },
        ),
        Sense::click(),
    );
    ui.painter().rect_filled(rect, TOP, theme.var("--raised"));
    let mut action = None;
    let scale = (available / total).min(1.);
    let mut x = rect.right() - 14. - total * scale;
    for (g, name, key) in buttons {
        let w = (g.size().x + 12.) * scale;
        let slot = Rect::from_min_size(egui::pos2(x, rect.bottom() - 8. - h), vec2(w, h));
        let r = ui.interact(slot, row.id.with(key), Sense::click());
        a11y::button(&r, name);
        if r.clicked() {
            action = Some(key);
        }
        if r.hovered() || r.has_focus() {
            ui.painter()
                .rect_filled(slot, radius::SM, theme.var("--select"));
        }
        ui.painter_at(slot)
            .galley(slot.center() - g.size() / 2., g, theme.var("--text-2"));
        if scale < 1. {
            r.on_hover_text(name);
        }
        x += w + space::SM * scale;
    }
    let left = rect.left() + 14.;
    let y = rect.top() + 8. + h / 2.;
    let mut right = left + meta.unwrap_or(available);
    let author = format!("@{}", p.author);
    let mut info = p.did.words().to_owned();
    if let Some(at) = parse_utc(&p.at) {
        info.push_str(&format!(" · {}", ago(now.saturating_sub(at))));
    }
    let mut hint = format!("{author} {info}");
    if let Some(t) = &p.thread {
        let (word, color) = if t.resolved {
            ("Resolved", "--done")
        } else {
            ("Open", "--wait")
        };
        hint.push_str(&format!(" {} {word}", t.path));
        let ink = theme.var(color);
        let g = ui
            .painter()
            .layout_no_wrap(word.into(), FontId::proportional(11.5), ink);
        let size = g.size() + vec2(12., 4.);
        if right - left > size.x + 80. {
            let badge = Rect::from_center_size(egui::pos2(right - size.x / 2., y), size);
            ui.painter()
                .rect_filled(badge, radius::SM, ink.gamma_multiply(0.12));
            ui.painter().galley(badge.center() - g.size() / 2., g, ink);
            right = badge.left() - space::MD;
        }
    }
    let g = theme::line(
        ui.painter(),
        &author,
        theme::bold(13.),
        theme.var("--text"),
        (right - left) * 0.5,
    );
    let slot = Rect::from_min_size(egui::pos2(left, y - g.size().y / 2.), g.size());
    let r = ui.interact(slot, row.id.with("author"), Sense::click());
    a11y::button(&r, &author);
    ui.painter().galley_with_override_text_color(
        slot.min,
        g,
        if r.hovered() {
            theme.accent
        } else {
            theme.var("--text")
        },
    );
    let mut x = slot.right() + space::MD;
    let room = (right - x).max(0.);
    let max = if p.thread.is_some() {
        room * 0.65
    } else {
        room
    };
    if max >= 12. {
        let ink = theme.var("--text-3");
        let g = theme::line(ui.painter(), &info, FontId::proportional(12.), ink, max);
        let at = egui::pos2(x, y - g.size().y / 2.);
        x += g.size().x + space::MD;
        ui.painter().galley(at, g, ink);
    }
    if let Some(t) = &p.thread
        && right - x >= 12.
    {
        let ink = theme.var("--coord");
        let g = theme::line(
            ui.painter(),
            &t.path,
            FontId::monospace(12.),
            ink,
            right - x,
        );
        ui.painter()
            .galley(egui::pos2(x, y - g.size().y / 2.), g, ink);
    }
    let selected = row.clicked() || r.clicked();
    row.on_hover_text(hint);
    r.on_hover_text(author);
    (selected, action)
}

fn state_pill(ui: &mut Ui, theme: &theme::Theme, state: &str, stage: Option<PullStage>) {
    let (label, ink_var, tint_var) = match stage {
        Some(PullStage::Draft) => ("Draft", "--text-2", "--raised"),
        Some(PullStage::Merged) => ("Merged", "--coord", "--coord-tint"),
        Some(PullStage::Closed) => ("Closed", "--fail", "--fail-tint"),
        Some(_) => ("Open", "--done", "--done-tint"),
        None => match state {
            "closed" => ("Closed", "--fail", "--fail-tint"),
            "merged" => ("Merged", "--coord", "--coord-tint"),
            "draft" => ("Draft", "--text-2", "--raised"),
            _ => ("Open", "--done", "--done-tint"),
        },
    };
    let ink = theme.var(ink_var);
    let fill = theme.var(tint_var);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::bold(12.), ink);
    let size = vec2(galley.size().x + 16., 20.);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect(
        rect,
        radius::LG,
        fill,
        (1., ink.gamma_multiply(0.35)),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() / 2., galley, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_column_keeps_a_gutter_at_every_width() {
        assert_eq!(gutter(320.), 16.);
        assert_eq!(gutter(892.), 16.);
        assert_eq!(gutter(1400.), 270.);
    }

    #[test]
    fn post_actions_move_below_metadata_only_under_the_threshold() {
        assert_eq!(metadata_width(360., 180.), Some(172.));
        assert_eq!(metadata_width(359., 180.), None);
        assert_eq!(metadata_width(800., 100.), Some(692.));
    }

    #[test]
    fn a_long_check_cannot_take_the_byline_or_its_gap() {
        assert_eq!(label_width(30., 130.), 92.);
        assert_eq!(label_width(30., 35.), 0.);
        assert_eq!(label_width(30., 20.), 0.);
    }
}
