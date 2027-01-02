use crate::{client::State, machines::ui as machine_ui, sidebar::Draw, tokens::radius};
use eframe::egui::{self, ViewportCommand as Command, pos2, vec2};
use std::time::{Duration, Instant};
use tsumugi_core::{
    actions::Action, capture::Stage, details::Component, icons::Icon, msg::Msg,
    overlay::context_menu::Reach, tree,
};
use tsumugi_model::EnvironmentId;
use tsumugi_window_shared::{connection::Note, unsettled};

#[test]
fn branch_crumb_uses_the_small_monospace_face() {
    assert_eq!(crumb_font(Icon::GitBranch), egui::FontId::monospace(12.));
    assert_eq!(crumb_font(Icon::Folder), egui::FontId::proportional(13.));
}

#[test]
fn switches_use_core_actions() {
    assert!(matches!(
        perform(Action::TreeToggle),
        Msg::Perform {
            action: Action::TreeToggle,
            key: None,
            ..
        }
    ));
}

#[test]
fn a_countdown_shows_the_seconds_begun_and_waits_for_the_next_border() {
    let now = Instant::now();
    let left = |millis| countdown(now + Duration::from_millis(millis), now);

    assert_eq!(left(5000), (5, Duration::from_secs(1)));
    assert_eq!(left(2300), (3, Duration::from_millis(300)));
    assert_eq!(left(0), (1, Duration::ZERO));
}

/// The whole seconds left of a countdown, at least one, and how long until
/// that number changes.
fn countdown(deadline: Instant, now: Instant) -> (u64, Duration) {
    let left = deadline.saturating_duration_since(now);
    let seconds = (left.as_millis().div_ceil(1000) as u64).max(1);
    (
        seconds,
        left.saturating_sub(Duration::from_secs(seconds - 1)),
    )
}

/// Something timed that can be given up: an icon, what it says and a button
/// that cancels. Returns whether that was clicked.
fn timing_pill(
    ui: &mut egui::Ui,
    d: &mut Draw<'_>,
    icon: Icon,
    text: String,
    cancel: &str,
) -> bool {
    let color = d.theme.var("--wait");
    let font = egui::FontId::new(12., egui::FontFamily::Name("Bold Code".into()));
    let galley = ui.painter().layout_no_wrap(text, font, color);
    // 8 before the icon, 6 between the parts and 4 after the button.
    let width = 8. + 12. + 6. + galley.size().x + 6. + 20. + 4.;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 24.), egui::Sense::hover());
    ui.painter().rect(
        rect,
        radius::MD,
        d.theme.var("--wait-tint"),
        egui::Stroke::new(1., color.gamma_multiply(0.35)),
        egui::StrokeKind::Inside,
    );
    let mark = egui::Rect::from_center_size(rect.left_center() + vec2(14., 0.), vec2(12., 12.));
    d.pictures.icon(ui, icon, mark, color);
    ui.painter().galley(
        rect.left_center() + vec2(26., -galley.size().y / 2.),
        galley,
        color,
    );
    let button = egui::Rect::from_min_size(
        pos2(rect.right() - 24., rect.center().y - 10.),
        vec2(20., 20.),
    );
    cancel_button(ui, d, button, cancel)
}

/// The cross of a pill, at `button`. Returns whether it was clicked.
fn cancel_button(ui: &mut egui::Ui, d: &mut Draw<'_>, button: egui::Rect, cancel: &str) -> bool {
    let r = ui.interact(
        button,
        ui.make_persistent_id(("timing-cancel", cancel)),
        egui::Sense::click(),
    );
    crate::a11y::button(&r, cancel);
    let ink = if r.hovered() {
        ui.painter()
            .rect_filled(button, radius::SM, d.theme.var("--select"));
        "--text"
    } else {
        "--text-2"
    };
    let cross = egui::Rect::from_center_size(button.center(), vec2(12., 12.));
    d.pictures.icon(ui, Icon::X, cross, d.theme.var(ink));
    r.on_hover_text(cancel).clicked()
}

/// The countdown of a capture of the screen, in the header where it covers
/// nothing of what is captured and takes no key.
fn capture_countdown(ui: &mut egui::Ui, d: &mut Draw<'_>, length: Duration, narrow: bool) {
    let now = Instant::now();
    let deadline = crate::capture::deadline(ui.ctx()).unwrap_or(now + length);
    let (seconds, next) = countdown(deadline, now);
    if !next.is_zero() {
        // Just past the border, as egui may paint a little early.
        ui.ctx()
            .request_repaint_after(next + Duration::from_millis(20));
    }
    let text = if narrow {
        format!("{seconds}s")
    } else {
        format!("Capturing in {seconds}s")
    };
    if timing_pill(ui, d, Icon::Clock, text, "Cancel screenshot") {
        d.out.push(Msg::CaptureCancel);
    }
}

/// A recording under way for at most `length`, in the header as the countdown
/// is: the time recorded, and buttons that stop it or give it up.
fn recording_pill(ui: &mut egui::Ui, d: &mut Draw<'_>, length: Duration, narrow: bool) {
    let now = Instant::now();
    let deadline = crate::capture::deadline(ui.ctx()).unwrap_or(now + length);
    let (left, next) = countdown(deadline, now);
    if !next.is_zero() {
        ui.ctx()
            .request_repaint_after(next + Duration::from_millis(20));
    }
    let most = length.as_secs();
    let recorded = most.saturating_sub(left);
    let text = if narrow {
        format!("00:{recorded:02}")
    } else {
        format!("00:{recorded:02} / 00:{most:02}")
    };
    let fail = d.theme.var("--fail");
    let bold = |size| egui::FontId::new(size, egui::FontFamily::Name("Bold Code".into()));
    let painter = ui.painter();
    let rec = painter.layout_no_wrap("REC".into(), bold(11.), fail);
    let time = painter.layout_no_wrap(text, egui::FontId::monospace(12.), d.theme.var("--text"));
    let stop = painter.layout_no_wrap("Stop".into(), bold(11.5), fail);
    // 6 beside the square's sides and 4 between it and the word.
    let stop_width = 6. + 7. + 4. + stop.size().x + 6.;
    // 8 before the dot, 4 inside the label, 6 between the parts, 4 at the end.
    let width = 8. + 6. + 6. + rec.size().x + 4. + time.size().x + 6. + stop_width + 6. + 20. + 4.;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 24.), egui::Sense::hover());
    ui.painter().rect(
        rect,
        radius::MD,
        d.theme.var("--fail-tint"),
        egui::Stroke::new(1., fail.gamma_multiply(0.35)),
        egui::StrokeKind::Inside,
    );
    let mut x = rect.left() + 8.;
    let y = rect.center().y;
    ui.painter().circle_filled(pos2(x + 3., y), 3., fail);
    x += 6. + 6.;
    for (galley, gap) in [(rec, 4.), (time, 6.)] {
        let size = galley.size();
        ui.painter().galley(pos2(x, y - size.y / 2.), galley, fail);
        x += size.x + gap;
    }

    let button = egui::Rect::from_min_size(pos2(x, y - 10.), vec2(stop_width, 20.));
    let r = ui.interact(
        button,
        ui.make_persistent_id("recording-stop"),
        egui::Sense::click(),
    );
    crate::a11y::button(&r, "Stop recording");
    let tint = d.theme.var("--fail-tint");
    let ground = if r.hovered() {
        tint.lerp_to_gamma(fail, 0.14)
    } else {
        tint
    };
    ui.painter().rect(
        button,
        radius::SM,
        ground,
        egui::Stroke::new(1., fail.gamma_multiply(0.45)),
        egui::StrokeKind::Inside,
    );
    let square = egui::Rect::from_center_size(pos2(button.left() + 9.5, y), vec2(7., 7.));
    ui.painter().rect_filled(square, 1.5, fail);
    ui.painter().galley(
        pos2(square.right() + 4., y - stop.size().y / 2.),
        stop,
        fail,
    );
    if r.clicked() {
        d.out.push(Msg::CaptureStop);
    }

    let cross = egui::Rect::from_min_size(pos2(rect.right() - 24., y - 10.), vec2(20., 20.));
    if cancel_button(ui, d, cross, "Cancel recording (discard frames)") {
        d.out.push(Msg::CaptureCancel);
    }
}

/// The sheet of a recording being built.
fn composing_pill(ui: &mut egui::Ui, d: &mut Draw<'_>) {
    let color = d.theme.var("--text-2");
    let text = ui.painter().layout_no_wrap(
        "Building clip…".into(),
        egui::FontId::proportional(12.),
        color,
    );
    let width = 8. + 12. + 6. + text.size().x + 8.;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 24.), egui::Sense::hover());
    ui.painter().rect(
        rect,
        radius::MD,
        d.theme.var("--raised"),
        egui::Stroke::new(1., d.theme.var("--line")),
        egui::StrokeKind::Inside,
    );
    let mark = egui::Rect::from_center_size(rect.left_center() + vec2(14., 0.), vec2(12., 12.));
    working_mark(ui, d, mark);
    ui.painter().galley(
        rect.left_center() + vec2(26., -text.size().y / 2.),
        text,
        color,
    );
}

/// The arc that marks work going on.
fn working_mark(ui: &egui::Ui, d: &Draw<'_>, mark: egui::Rect) {
    // Follow existing repaints without starting another animation clock.
    let phase = if ui.style().animation_time > 0. {
        ui.input(|i| (i.time.rem_euclid(2.) * 20.).floor() as f32 / 40.)
    } else {
        0.
    };
    let points = (0..=16)
        .map(|i| {
            let angle = std::f32::consts::TAU * (phase + i as f32 / 20.);
            mark.center() + vec2(angle.cos(), angle.sin()) * 4.5
        })
        .collect();
    ui.painter()
        .add(egui::Shape::line(points, (1., d.theme.var("--run"))));
}

fn perform(action: Action) -> Msg {
    Msg::Perform {
        action,
        key: None,
        probe: Box::default(),
    }
}

fn crumb_font(icon: Icon) -> egui::FontId {
    if matches!(icon, Icon::GitBranch | Icon::MessagePlus) {
        egui::FontId::monospace(12.)
    } else {
        egui::FontId::proportional(13.)
    }
}

fn divider(ui: &mut egui::Ui, d: &Draw<'_>) {
    let (rect, _) = ui.allocate_exact_size(vec2(5., 16.), egui::Sense::hover());
    ui.painter().line_segment(
        [rect.center_top(), rect.center_bottom()],
        (1., d.theme.var("--line")),
    );
}

fn button(ui: &mut egui::Ui, d: &mut Draw<'_>, icon: Icon, title: &str) -> bool {
    let window = matches!(icon, Icon::X | Icon::Square);
    let (rect, r) = ui.allocate_exact_size(
        vec2(30., if window { 28. } else { 30. }),
        egui::Sense::click(),
    );
    crate::a11y::button(&r, title);
    let layout = &d.state.view.chrome.panels.layout;
    let on = match icon {
        Icon::LayoutSidebar => layout.show_sidebar,
        Icon::LayoutSidebarRight => layout.show_details,
        _ => false,
    };
    let color = if r.hovered() {
        ui.painter().rect_filled(
            rect,
            6.,
            d.theme.var(if icon == Icon::X {
                "--fail-tint"
            } else {
                "--select"
            }),
        );
        d.theme
            .var(if icon == Icon::X { "--fail" } else { "--text" })
    } else {
        d.theme.var(if on { "--text-2" } else { "--text-3" })
    };
    d.pictures.icon(
        ui,
        icon,
        egui::Rect::from_center_size(
            rect.center(),
            egui::Vec2::splat(if window { 14. } else { 16. }),
        ),
        color,
    );
    r.on_hover_text(title).clicked()
}

fn chip(ui: &mut egui::Ui, d: &mut Draw<'_>, label: String, waiting: bool) -> bool {
    let color = d.theme.var(if waiting { "--wait" } else { "--text-2" });
    let text = ui
        .painter()
        .layout_no_wrap(label.clone(), egui::FontId::proportional(12.), color);
    let (rect, r) = ui.allocate_exact_size(
        vec2(text.size().x + 38., 28.),
        if waiting {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    if !waiting {
        ui.painter().rect_filled(rect, 10., d.theme.var("--panel"));
    }
    let mark = egui::Rect::from_center_size(rect.left_center() + vec2(16., 0.), vec2(12., 12.));
    if waiting {
        d.pictures.icon(ui, Icon::Bell, mark, color);
    } else {
        working_mark(ui, d, mark);
    }
    ui.painter().galley(
        rect.left_center() + vec2(28., -text.size().y / 2.),
        text,
        color,
    );
    if waiting {
        crate::a11y::button(&r, &label);
    }
    r.clicked()
}

pub(crate) fn logo(px: u32) -> Option<resvg::tiny_skia::Pixmap> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_str(
        include_str!("../../../../assets/logo/tsumugi-icon.svg"),
        &usvg::Options::default(),
    )
    .ok()?;
    let mut image = tiny_skia::Pixmap::new(px, px)?;
    let scale = px as f32 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut image.as_mut(),
    );
    Some(image)
}

fn brand(ui: &mut egui::Ui, d: &mut Draw<'_>) {
    let px = (23. * ui.ctx().pixels_per_point()).round() as u32;
    let id = ui.make_persistent_id(("brand", px));
    let logo = ui
        .data(|data| data.get_temp::<egui::TextureHandle>(id))
        .or_else(|| {
            let image = logo(px)?;
            let texture = ui.ctx().load_texture(
                "Tsumugi",
                egui::ColorImage::from_rgba_premultiplied([px as usize; 2], image.data()),
                Default::default(),
            );
            ui.data_mut(|data| data.insert_temp(id, texture.clone()));
            Some(texture)
        });
    if let Some(tex) = logo {
        ui.image((tex.id(), vec2(23., 23.)));
    }
    super::bar::show(ui, d);
}

pub fn show(ui: &mut egui::Ui, d: &mut Draw<'_>) {
    let state = d.state;
    let hosts = &state.hosts;
    let showing = state.view.content.showing();
    let env = hosts.environment_of(showing.tab.as_ref());
    let header = egui::Panel::top("header")
        .show_separator_line(false)
        .exact_size(crate::tokens::height::HEADER)
        .frame(
            egui::Frame::NONE
                .fill(d.theme.var("--panel"))
                .inner_margin(egui::Margin {
                    left: 14,
                    right: 10,
                    top: 0,
                    bottom: 0,
                }),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 8.;
                brand(ui, d);
                ui.spacing_mut().item_spacing.x = 10.;
                divider(ui, d);
                if button(ui, d, Icon::LayoutSidebar, "Toggle sidebar") {
                    d.out.push(perform(Action::TreeToggle));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Elsewhere the system's own title bar has these.
                    if cfg!(target_os = "linux") {
                        ui.spacing_mut().item_spacing.x = 3.;
                        if button(ui, d, Icon::X, "Close window") {
                            ui.ctx().send_viewport_cmd(Command::Close);
                        }
                        if button(ui, d, Icon::Square, "Maximize or restore") {
                            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
                            ui.ctx().send_viewport_cmd(Command::Maximized(!max));
                        }
                        ui.spacing_mut().item_spacing.x = 10.;
                        let (rect, min) =
                            ui.allocate_exact_size(vec2(30., 28.), egui::Sense::click());
                        if min.hovered() {
                            ui.painter().rect_filled(rect, 6., d.theme.var("--select"));
                        }
                        ui.painter().line_segment(
                            [rect.center() - vec2(5., 0.), rect.center() + vec2(5., 0.)],
                            (
                                1.,
                                d.theme
                                    .var(if min.hovered() { "--text" } else { "--text-3" }),
                            ),
                        );
                        divider(ui, d);
                        crate::a11y::button(&min, "Minimize");
                        if min.on_hover_text("Minimize").clicked() {
                            ui.ctx().send_viewport_cmd(Command::Minimized(true));
                        }
                    }
                    if button(ui, d, Icon::Settings, "Settings") {
                        d.out.push(perform(Action::SettingsOpen));
                    }
                    if button(ui, d, Icon::LayoutSidebarRight, "Toggle details") {
                        d.out.push(perform(Action::DetailsToggle));
                    }
                    let key = ui.make_persistent_id("working");
                    let working = ui.data_mut(|data| {
                        let (rev, count) = data.get_temp_mut_or(key, (None, 0usize));
                        if *rev != Some(state.revision) {
                            *rev = Some(state.revision);
                            *count = hosts
                                .each()
                                .map(|(_, h)| tree::working(h.work.as_ref()))
                                .sum();
                        }
                        *count
                    });
                    let waiting = state.view.tree.waiting().len();
                    let capturing = state
                        .view
                        .overlays
                        .capture
                        .as_ref()
                        .map(|c| &c.stage)
                        .filter(|stage| {
                            matches!(
                                stage,
                                Stage::Counting { .. } | Stage::Recording { .. } | Stage::Composing
                            )
                        });
                    // Where there is no room for both, a capture under way
                    // goes before what is working.
                    let narrow = ui.available_width() < 260.;
                    if working > 0
                        && ui.available_width() > 170.
                        && !(narrow && capturing.is_some())
                    {
                        chip(ui, d, format!("{working} working"), false);
                    }
                    if waiting > 0 && chip(ui, d, format!("{waiting} waiting"), true) {
                        d.out.push(perform(Action::WaitingNext));
                    }
                    match capturing {
                        Some(Stage::Counting { length, .. }) => {
                            capture_countdown(ui, d, *length, narrow);
                        }
                        Some(Stage::Recording { length }) => {
                            recording_pill(ui, d, *length, narrow);
                        }
                        Some(Stage::Composing) => composing_pill(ui, d),
                        _ => {}
                    }
                    let rect = ui.available_rect_before_wrap();
                    if rect.width() < 20. {
                        return;
                    }
                    let title = ui.interact(
                        rect,
                        ui.make_persistent_id("move-window"),
                        egui::Sense::click_and_drag(),
                    );
                    crate::a11y::button(
                        &title,
                        "Move window or double-click to maximize or restore",
                    );
                    if title.double_clicked() {
                        let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
                        ui.ctx().send_viewport_cmd(Command::Maximized(!max));
                    } else if title.drag_started() {
                        ui.ctx().send_viewport_cmd(Command::StartDrag);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                        ui.spacing_mut().item_spacing.x = 6.;
                        environment(ui, d, env);
                        if let Some(c) = tree::crumbs(
                            &d.state.view.content.terminal_signals,
                            &showing,
                            hosts.work(env),
                            tree::listed_issues(hosts.own().work.as_ref()),
                        ) {
                            let mut crumb = |icon, name: String| {
                                for (mark, size) in [(Icon::ChevronRight, 12.), (icon, 14.)] {
                                    let (slot, _) = ui.allocate_exact_size(
                                        vec2(size, size),
                                        egui::Sense::hover(),
                                    );
                                    d.pictures.icon(
                                        ui,
                                        mark,
                                        slot,
                                        d.theme.var(if mark == Icon::ChevronRight {
                                            "--text-4"
                                        } else {
                                            "--text-3"
                                        }),
                                    );
                                }
                                if ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(crate::emoji::plain(&name))
                                                .font(crumb_font(icon))
                                                .color(d.theme.var("--text-2")),
                                        )
                                        .sense(egui::Sense::click())
                                        .truncate(),
                                    )
                                    .clicked()
                                {
                                    d.out.push(perform(Action::TreeRevealCurrent));
                                }
                            };
                            if let Some((name, scratch)) = c.workspace {
                                crumb(if scratch { Icon::Notes } else { Icon::Folder }, name);
                            }
                            crumb(
                                if c.bot {
                                    Icon::MessagePlus
                                } else {
                                    Icon::GitBranch
                                },
                                c.named.unwrap_or_else(|| {
                                    tsumugi_core::picker::short(
                                        &c.worktree,
                                        &state.view.picker.home,
                                    )
                                }),
                            );
                        }
                    });
                });
            });
        });
    let rect = header.response.rect;
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        (1., d.theme.var("--divider")),
    );
}

/// Shows the active environment's icon, standing dot/pill, and name — with a
/// switcher menu whenever paired machines are linked beside this computer.
fn environment(ui: &mut egui::Ui, d: &mut Draw<'_>, env: &EnvironmentId) {
    let state = d.state;
    let standing = state.standing(env);
    let label = state.name(env);
    machine_ui::dot(ui, d.theme, standing.mark);
    let (slot, _) = ui.allocate_exact_size(vec2(14., 14.), egui::Sense::hover());
    d.pictures
        .icon(ui, standing.kind.icon(), slot, d.theme.var("--text-2"));
    let listed: Vec<_> = state
        .hosts
        .each()
        .map(|(id, _)| {
            let standing = state.standing(id);
            let retryable = matches!(state.reach(id), Reach::Machine { retryable: true });
            (id.clone(), state.name(id), standing, retryable)
        })
        .collect();
    if listed.len() > 1 {
        let mut switched = None;
        let mut retry = None;
        let mut add = false;
        egui::containers::menu::MenuButton::from_button(
            egui::Button::new(egui::RichText::new(&label).size(13.)).frame(false),
        )
        .ui(ui, |ui| {
            ui.set_min_width(220.);
            for (id, name, st, retryable) in &listed {
                ui.horizontal(|ui| {
                    machine_ui::dot(ui, d.theme, st.mark);
                    let (slot, _) = ui.allocate_exact_size(vec2(14., 14.), egui::Sense::hover());
                    d.pictures
                        .icon(ui, st.kind.icon(), slot, d.theme.var("--text-2"));
                    let selected = id == env;
                    let label = if selected {
                        egui::RichText::new(name).font(crate::theme::bold(13.))
                    } else {
                        egui::RichText::new(name).size(13.)
                    };
                    if ui
                        .add(egui::Label::new(label).sense(egui::Sense::click()))
                        .clicked()
                    {
                        switched = Some(id.clone());
                        ui.close();
                    }
                    if let Some(note) = st.note {
                        machine_ui::pill(ui, d, note);
                    }
                    let status = state.remote_status(id);
                    if let Some(count) = status.as_ref().and_then(unsettled::count) {
                        let count = egui::RichText::new(count).size(11.);
                        ui.label(count.color(d.theme.var("--wait")));
                    }
                    if *retryable
                        && crate::forms::parts::compact(ui, d.theme, "Retry", true).clicked()
                    {
                        retry = Some(id.clone());
                        ui.close();
                    }
                });
            }
            ui.separator();
            if crate::forms::parts::compact(ui, d.theme, "Pair with a work machine…", true)
                .clicked()
            {
                add = true;
                ui.close();
            }
        });
        if let Some(target) = switched {
            switch_environment(state, &target, d.out);
        }
        if let Some(target) = retry {
            state.retry_remote(&target);
        }
        if add {
            d.out.push(Msg::AddingOpen);
        }
    } else {
        ui.label(&label);
    }
    let count = state.remote_status(env).as_ref().and_then(unsettled::count);
    // The count says what the note would, and how much of it.
    if let Some(note) = standing.note
        && (count.is_none() || note != Note::SendUnconfirmed)
    {
        machine_ui::pill(ui, d, note);
    }
    if let Some(count) = count
        && chip(ui, d, count, true)
    {
        if !state.view.details.shown.open {
            d.out.push(perform(Action::DetailsToggle));
        }
        let waiting = Component::EnvironmentWaiting;
        d.out.push(Msg::DetailsShowComponent(waiting));
    }
}

/// Switches focus to a tab or tree row of `target`.
fn switch_environment(state: &State, target: &EnvironmentId, out: &mut Vec<Msg>) {
    if let Some(tab) = state
        .view
        .content
        .windows
        .tabs()
        .iter()
        .find(|t| t.focused().shows.environment() == target)
    {
        out.push(Msg::TabReveal(tab.focused().shows.clone()));
        return;
    }
    let rows = state.view.tree.rows();
    let item = rows
        .iter()
        .find(|i| {
            i.environment() == target
                && matches!(
                    i.own(),
                    tree::nav::Item::Session(..) | tree::nav::Item::Workspace(..)
                )
        })
        .or_else(|| rows.iter().find(|i| i.environment() == target));
    if let Some(item) = item {
        out.push(Msg::RowClicked(item.clone()));
    } else {
        out.push(Msg::Notice(format!(
            "{} has no workspaces in the tree yet",
            state.name(target)
        )));
    }
}
