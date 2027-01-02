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

        let Some(read) = self.read.take() else {
            ui.horizontal(|ui| {
                ui.strong(format!("{slug}#{number}"));
                ui.spinner();
            });
            return;
        };

        let mut viewed_toggle: Option<(String, String, bool)> = None;
        let mut card_action: Option<(usize, Github)> = None;

        match &read {
            Err(e) => {
                ui.horizontal(|ui| {
                    ui.strong(format!("{slug}#{number}"));
                    let r = parts::compact(ui, draw.theme, "Refresh", true);
                    a11y::button(&r, "Refresh thread");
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
                let failing_checks = has_failing_checks(thread);
                let unresolved_threads = has_unresolved_threads(thread);

                // Top action toolbar.
                ui.horizontal_wrapped(|ui| {
                    ui.strong(if slug.is_empty() {
                        format!("#{number}")
                    } else {
                        format!("{slug}#{number}")
                    });
                    if self.pending.is_some() {
                        ui.spinner();
                    }
                    let refresh_r = parts::compact(ui, draw.theme, "Refresh", true);
                    a11y::button(&refresh_r, "Refresh thread");
                    if refresh_r.clicked() {
                        actions.push(V::Reload);
                    }
                    if !thread.item.url.is_empty() {
                        let open_r = parts::compact(ui, draw.theme, "Open on GitHub", true);
                        a11y::button(&open_r, "Open on GitHub");
                        if open_r.clicked() {
                            draw.out.push(Msg::OpenLink {
                                environment: environment.clone(),
                                url: thread.item.url.clone(),
                                modifier: false,
                            });
                        }
                    }
                    if is_pull
                        && let Some(label) = tsumugi_window_shared::pull_comments::label(
                            &state.hosts,
                            environment,
                            slug,
                            *number,
                        )
                    {
                        let button = parts::compact(ui, draw.theme, &label, true);
                        a11y::button(&button, &label);
                        if button.clicked() {
                            draw.out.push(Msg::WindowFocus(id));
                            self.feedback = Some(crate::review::Feedback::open(
                                state,
                                environment,
                                slug,
                                *number,
                            ));
                            ui.ctx().request_repaint();
                        }
                    }
                    for (label, key) in [
                        ("Comment", Github::Comment),
                        ("Reply", Github::Reply),
                        ("React", Github::React),
                    ] {
                        let r = parts::compact(ui, draw.theme, label, true);
                        a11y::button(&r, label);
                        if r.clicked() {
                            actions.push(V::Github(key));
                        }
                    }
                    if is_pull {
                        for (label, key) in
                            [("Review", Github::Review), ("Resolve", Github::Resolve)]
                        {
                            let r = parts::compact(ui, draw.theme, label, true);
                            a11y::button(&r, label);
                            if r.clicked() {
                                actions.push(V::Github(key));
                            }
                        }
                        if let Some(label) = draft_ready_label(stage) {
                            let r = parts::compact(ui, draw.theme, label, true);
                            a11y::button(&r, label);
                            if r.clicked() {
                                actions.push(V::Github(Github::Ready));
                            }
                        }
                        if reviewers_supported && is_open && stage != Some(PullStage::Draft) {
                            let r = parts::compact(ui, draw.theme, "Request reviewers", true);
                            a11y::button(&r, "Request reviewers");
                            if r.clicked() {
                                actions.push(V::Github(Github::Reviewers));
                            }
                        }
                        if can_merge {
                            let methods = merge_methods(thread);
                            let merge = parts::compact(ui, draw.theme, "Merge ▾", true);
                            egui::Popup::from_toggle_button_response(&merge).show(|ui| {
                                for m in &methods {
                                    let label = m.label();
                                    let r = parts::compact(ui, draw.theme, label, true);
                                    a11y::button(&r, label);
                                    if r.clicked() {
                                        actions.push(V::Github(Github::Merge(Some(*m))));
                                        ui.close();
                                    }
                                }
                                ui.separator();
                                let auto_label =
                                    if thread.merge.as_ref().and_then(|m| m.auto).is_some() {
                                        "Cancel auto-merge"
                                    } else {
                                        "Enable auto-merge"
                                    };
                                let ar = parts::compact(ui, draw.theme, auto_label, true);
                                a11y::button(&ar, auto_label);
                                if ar.clicked() {
                                    actions.push(V::Github(Github::AutoMerge));
                                    ui.close();
                                }
                            });
                        }
                        if failing_checks {
                            let r = parts::compact(ui, draw.theme, "Fix checks", true);
                            a11y::button(&r, "Ask agent to fix failing checks");
                            if r.clicked() {
                                actions.push(V::Github(Github::FixChecks));
                            }
                        }
                        if unresolved_threads {
                            let r = parts::compact(ui, draw.theme, "Fix threads", true);
                            a11y::button(&r, "Ask agent to address review threads");
                            if r.clicked() {
                                actions.push(V::Github(Github::FixThreads));
                            }
                        }
                    }
                    if let Some(label) = close_reopen_label(is_pull, &thread.state, stage) {
                        let r = parts::compact(ui, draw.theme, label, true);
                        a11y::button(&r, label);
                        if r.clicked() {
                            actions.push(V::Github(Github::Close));
                        }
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
                    ui.horizontal(|ui| {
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

                ui.separator();
                let now = now_ms();
                let theme = draw.theme;

                area.show(ui, |ui| {
                    if delta != 0. {
                        ui.scroll_with_delta(egui::vec2(0., delta))
                    }
                    // Thread header: title, state badge, branch, changes, labels.
                    ui.label(RichText::new(&thread.item.title).font(theme::bold(1.6 * 16.)));
                    ui.horizontal_wrapped(|ui| {
                        state_pill(ui, theme, &thread.state, stage);
                        if let Some(pull) = &thread.item.pull {
                            ui.label(
                                RichText::new(format!("{} → {}", pull.head, pull.base))
                                    .monospace()
                                    .size(12.)
                                    .color(theme.var("--text-2")),
                            );
                            ui.label(
                                RichText::new(format!("+{}", pull.additions))
                                    .monospace()
                                    .size(12.)
                                    .color(theme.var("--done")),
                            );
                            ui.label(
                                RichText::new(format!("−{}", pull.deletions))
                                    .monospace()
                                    .size(12.)
                                    .color(theme.var("--fail")),
                            );
                            if let Some(m) = &thread.merge {
                                if m.conflicting {
                                    ui.label(
                                        RichText::new("Conflicts")
                                            .size(12.)
                                            .color(theme.var("--fail")),
                                    );
                                }
                                if let Some(method) = m.auto {
                                    ui.label(
                                        RichText::new(format!("Auto-merge ({})", method.label()))
                                            .size(12.)
                                            .color(theme.var("--coord")),
                                    );
                                }
                            }
                        }
                        for label in &thread.item.labels {
                            egui::Frame::NONE
                                .stroke((1., theme.var("--line-strong")))
                                .corner_radius(8.)
                                .inner_margin(egui::Margin::symmetric(6, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(&label.name)
                                            .size(11.)
                                            .color(theme.var("--text-2")),
                                    );
                                });
                        }
                    });
                    ui.add_space(6.);

                    // Conversation posts.
                    for (i, p) in thread.posts().enumerate() {
                        let is_selected = self.selected == Some(i);
                        let border = if is_selected {
                            theme.accent
                        } else {
                            theme.var("--line")
                        };
                        let frame = egui::Frame::NONE
                            .fill(theme.var("--ground"))
                            .stroke((if is_selected { 2. } else { 1. }, border))
                            .corner_radius(6.);
                        let card_r = frame.show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 0.;
                            egui::Frame::NONE
                                .fill(theme.var("--raised"))
                                .inner_margin(egui::Margin::symmetric(16, 8))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        let head_r = parts::option(
                                            ui,
                                            theme,
                                            false,
                                            RichText::new(format!("@{}", p.author))
                                                .font(theme::bold(13.)),
                                        );
                                        if head_r.clicked() {
                                            self.selected = Some(i);
                                            draw.out.push(Msg::WindowFocus(id));
                                        }
                                        ui.label(
                                            RichText::new(p.did.words())
                                                .size(12.)
                                                .color(theme.var("--text-3")),
                                        );
                                        if let Some(at) = parse_utc(&p.at) {
                                            ui.label(
                                                RichText::new(ago(now.saturating_sub(at)))
                                                    .size(12.)
                                                    .color(theme.var("--text-3")),
                                            );
                                        }
                                        if let Some(t) = &p.thread {
                                            ui.label(
                                                RichText::new(&t.path)
                                                    .monospace()
                                                    .size(12.)
                                                    .color(theme.var("--coord")),
                                            );
                                            let (word, ink) = if t.resolved {
                                                ("Resolved", theme.var("--done"))
                                            } else {
                                                ("Open", theme.var("--wait"))
                                            };
                                            ui.label(RichText::new(word).size(12.).color(ink));
                                        }
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if let Some(t) = &p.thread {
                                                    let lbl = if t.resolved {
                                                        "Unresolve"
                                                    } else {
                                                        "Resolve"
                                                    };
                                                    let r =
                                                        parts::compact(ui, draw.theme, lbl, true);
                                                    a11y::button(&r, lbl);
                                                    if r.clicked() {
                                                        card_action = Some((i, Github::Resolve));
                                                    }
                                                }
                                                if !p.id.is_empty() {
                                                    let r = parts::compact(
                                                        ui, draw.theme, "React", true,
                                                    );
                                                    a11y::button(&r, "React to post");
                                                    if r.clicked() {
                                                        card_action = Some((i, Github::React));
                                                    }
                                                }
                                                let r =
                                                    parts::compact(ui, draw.theme, "Reply", true);
                                                a11y::button(&r, "Reply to post");
                                                if r.clicked() {
                                                    card_action = Some((i, Github::Reply));
                                                }
                                            },
                                        );
                                    });
                                });
                            if !p.body.trim().is_empty() {
                                egui::Frame::NONE.inner_margin(16.).show(ui, |ui| {
                                    crate::details::markdown(ui, &p.body, draw);
                                });
                            }
                            if !p.reactions.is_empty() {
                                let margin = egui::Margin {
                                    left: 16,
                                    right: 16,
                                    top: if p.body.trim().is_empty() { 8 } else { 0 },
                                    bottom: 12,
                                };
                                egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        for rx in &p.reactions {
                                            egui::Frame::NONE
                                                .stroke((1., theme.var("--line-strong")))
                                                .corner_radius(8.)
                                                .inner_margin(egui::Margin::symmetric(6, 1))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{} {}",
                                                            reaction_emoji(&rx.content),
                                                            rx.count
                                                        ))
                                                        .size(12.),
                                                    );
                                                });
                                        }
                                    });
                                });
                            }
                        });
                        if self.follow && is_selected {
                            card_r.response.scroll_to_me(Some(egui::Align::Min));
                            self.follow = false;
                        }
                        ui.add_space(16.);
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
                                    a11y::toggle(&cb, f.viewed, &format!("Mark {} viewed", f.path));
                                    if cb.changed() {
                                        viewed_toggle =
                                            Some((thread.pull_id.clone(), f.path.clone(), v));
                                    }
                                }
                                ui.collapsing(
                                    format!("{}  +{} −{}", f.path, f.additions, f.deletions),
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
        .layout_no_wrap(label.to_owned(), FontId::proportional(13.), ink);
    let size = galley.size() + vec2(24., 6.);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, rect.height() / 2., fill);
    ui.painter()
        .galley(rect.min + vec2(12., 3.), galley, Color32::WHITE);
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
