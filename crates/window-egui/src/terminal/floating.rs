use super::*;
use crate::sidebar::Draw;
use tsumugi_core::chrome::panels::layout::FloatingRect;
use tsumugi_core::{actions::Action, floating, icons::Icon};
use tsumugi_protocol::{Answer, Ask, TerminalStart};

pub(crate) fn started(
    environment: tsumugi_model::EnvironmentId,
    floating: bool,
    answer: Answer,
) -> Vec<Msg> {
    match answer {
        Answer::Terminal { terminal } => {
            let id = terminal.id;
            let mut msgs = vec![Msg::TerminalOpened {
                environment: environment.clone(),
                terminal,
            }];
            if floating {
                msgs.push(Msg::FloatingStarted { environment, id });
            } else {
                msgs.extend([
                    Msg::Show {
                        thing: Tab::Terminal(environment, id),
                        place: None,
                        how: None,
                    },
                    Msg::Focus(Area::Console),
                ]);
            }
            msgs
        }
        other => {
            let mut msgs = Vec::new();
            if floating {
                msgs.push(Msg::FloatingFailed { environment });
            }
            msgs.push(Msg::Notice(
                tsumugi_window_shared::link::failure(other)
                    .unwrap_or_else(|| "Cannot start the terminal".into()),
            ));
            msgs
        }
    }
}
pub fn start_floating(
    state: &State,
    environment: tsumugi_model::EnvironmentId,
    out: &mut Vec<Msg>,
) {
    if !state.connected_in(&environment) {
        out.push(Msg::FloatingFailed { environment });
        out.push(Msg::Notice("Floating terminal host unavailable".into()));
        return;
    }
    let start = TerminalStart {
        name: "floating".into(),
        cwd: start::floating_directory(&state.view, &environment),
        floating: true,
        cols: 100,
        rows: 30,
        ..Default::default()
    };
    let env = environment.clone();
    state.ask_in(&env, Ask::StartTerminal(Box::new(start)), move |ans| {
        started(environment, true, ans)
    });
}

pub(super) fn panel_size(room: egui::Vec2) -> egui::Vec2 {
    vec2((room.x * 0.8).min(900.), (room.y * 0.62).min(520.))
}

fn action(ui: &mut egui::Ui, draw: &mut Draw<'_>, icon: Icon, label: &str, hint: &str) -> bool {
    let (slot, r) = ui.allocate_exact_size(vec2(28., 28.), egui::Sense::click());
    crate::a11y::button(&r, label);
    let hot = r.hovered() || r.has_focus();
    if hot {
        ui.painter()
            .rect_filled(slot, 6, draw.theme.var("--select"));
    }
    draw.pictures.icon(
        ui,
        icon,
        slot.shrink(6.),
        draw.theme.var(if hot { "--text" } else { "--text-2" }),
    );
    r.on_hover_text(hint).clicked()
}

#[derive(Clone, Copy)]
struct Drag {
    from: FloatingRect,
    origin: egui::Pos2,
    edges: [i8; 2],
}

fn dragging() -> egui::Id {
    egui::Id::unique("floating terminal drag")
}

fn handle(ui: &egui::Ui, rect: Rect, from: FloatingRect, edges: [i8; 2]) -> bool {
    use egui::CursorIcon::*;
    if !rect.is_positive() {
        return false;
    }
    let cursor = match edges {
        [0, 0] => Grab,
        [0, _] => ResizeVertical,
        [_, 0] => ResizeHorizontal,
        [x, y] if x == y => ResizeNwSe,
        _ => ResizeNeSw,
    };
    // The click too: one that only drags leaves it to the pane behind.
    let sense = egui::Sense::click_and_drag();
    let r = ui
        .interact(rect, ui.scope_id().with(("floating", edges)), sense)
        .on_hover_cursor(cursor);
    if r.drag_started_by(egui::PointerButton::Primary)
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        ui.data_mut(|d| {
            d.insert_temp(
                dragging(),
                Drag {
                    from,
                    origin,
                    edges,
                },
            )
        });
        ui.ctx().request_repaint();
    }
    r.double_clicked()
}

fn edges(ui: &egui::Ui, rect: Rect, from: FloatingRect) {
    let ranges = |lo: f32, hi: f32, edge: i8, other: i8| {
        let grip = if other == 0 { 4. } else { 10. };
        match edge {
            -1 => lo..=lo + grip,
            1 => hi - grip..=hi,
            _ => lo + 10. ..=hi - 10.,
        }
    };
    for x in -1..=1 {
        for y in -1..=1 {
            if [x, y] != [0, 0] {
                let grip = Rect::from_x_y_ranges(
                    ranges(rect.left(), rect.right(), x, y),
                    ranges(rect.top(), rect.bottom(), y, x),
                );
                handle(ui, grip, from, [x, y]);
            }
        }
    }
}

pub fn panel(ctx: &egui::Context, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    if !view.floating.open {
        ctx.data_mut(|d| d.remove::<Drag>(dragging()));
        return;
    }
    let env = floating::environment(view);
    let tab = floating::shown(view);
    let room = ctx.content_rect();
    let bounds = [room.width(), room.height()];
    let size = panel_size(room.size());
    let mut chosen = view
        .chrome
        .panels
        .layout
        .floating
        .unwrap_or(FloatingRect {
            right: 28.,
            bottom: 44.,
            width: size.x,
            height: size.y,
        })
        .fit(bounds);
    let drag = ctx.data(|d| d.get_temp::<Drag>(dragging()));
    if let Some(drag) = drag {
        let (pos, down) = ctx.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
        let delta = pos.unwrap_or(drag.origin) - drag.origin;
        chosen = drag.from.dragged(bounds, drag.edges, [delta.x, delta.y]);
        if !down {
            ctx.data_mut(|d| d.remove::<Drag>(dragging()));
            if chosen != drag.from {
                draw.out.push(Msg::FloatingPlaced(Some(chosen)));
            }
        }
    }
    let bottom = room.max - vec2(chosen.right, chosen.bottom);
    let rect = Rect::from_min_max(bottom - vec2(chosen.width, chosen.height), bottom);
    draw.state.focus_frame.floating(rect, drag.is_some());
    let size = rect.size() - vec2(2., 2.);
    if size.x <= 0. || size.y <= 0. {
        return;
    }
    let theme = draw.theme;
    let response = egui::Area::new(egui::Id::unique("floating terminal"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .default_size(rect.size())
        .constrain(false)
        .show(ctx, |ui| {
            ui.shrink_clip_rect(rect);
            egui::Frame::NONE
                .fill(theme.var("--panel"))
                .stroke((1., theme.var("--line-strong")))
                .corner_radius(10)
                .show(ui, |ui| {
                    ui.set_min_size(size);
                    ui.set_max_size(size);
                    ui.spacing_mut().item_spacing = vec2(4., 0.);
                    ui.allocate_ui_with_layout(
                        vec2(size.x, 32.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add_space(6.);
                            egui::ScrollArea::horizontal()
                                .id_salt("floating tabs")
                                .max_width((size.x - 192.).max(0.))
                                .min_scrolled_width(0.)
                                .scroll_bar_visibility(
                                    egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                                )
                                .show(ui, |ui| {
                                    for (index, shell) in
                                        floating::shells(view, &env).into_iter().enumerate()
                                    {
                                        let on = tab.as_ref()
                                            == Some(&Tab::Terminal(env.clone(), shell.id));
                                        use tsumugi_core::overlay::rename::{Place, Target};
                                        if let Some(edit) = &view.overlays.rename
                                            && edit.is_for(
                                                &env,
                                                &Target::Terminal(shell.id),
                                                Place::Floating,
                                            )
                                        {
                                            let (rect, _) = ui.allocate_exact_size(
                                                vec2(144., 24.),
                                                egui::Sense::hover(),
                                            );
                                            ui.scroll_to_rect(rect, None);
                                            crate::sidebar::filter::rename(
                                                ui, rect, edit, draw.out,
                                            );
                                            continue;
                                        }
                                        let (slot, r) = ui.allocate_exact_size(
                                            vec2(if index < 9 { 24. } else { 30. }, 24.),
                                            egui::Sense::click(),
                                        );
                                        let name = view.content.terminal_signals.name(&env, shell);
                                        crate::a11y::tab(&r, on, &name);
                                        let hot = on || r.hovered() || r.has_focus();
                                        if on {
                                            ui.painter().hline(
                                                slot.x_range(),
                                                slot.bottom(),
                                                (1.5, theme.accent),
                                            );
                                        } else if hot {
                                            ui.painter().rect_filled(
                                                slot,
                                                6,
                                                theme.var("--select"),
                                            );
                                        }
                                        ui.painter().text(
                                            slot.center(),
                                            egui::Align2::CENTER_CENTER,
                                            index + 1,
                                            egui::FontId::monospace(11.),
                                            theme.var(if hot { "--text" } else { "--text-2" }),
                                        );
                                        if r.double_clicked() {
                                            draw.out.push(Msg::FloatingSelect {
                                                environment: env.clone(),
                                                id: shell.id,
                                            });
                                            draw.out.push(Msg::RenameStart {
                                                environment: env.clone(),
                                                id: Target::Terminal(shell.id),
                                                place: Place::Floating,
                                            });
                                        } else if r.on_hover_text(&name).clicked() {
                                            draw.out.push(Msg::FloatingSelect {
                                                environment: env.clone(),
                                                id: shell.id,
                                            });
                                        }
                                    }
                                });
                            if action(ui, draw, Icon::Plus, "＋", "New shell") {
                                draw.out.push(Msg::Window(Action::FloatingNew));
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add_space(6.);
                                    if action(
                                        ui,
                                        draw,
                                        Icon::X,
                                        "Hide",
                                        "Close, leaving the shells running",
                                    ) {
                                        draw.out.push(Msg::FloatingClose);
                                    }
                                    if action(
                                        ui,
                                        draw,
                                        Icon::Terminal,
                                        "End shell",
                                        "End this shell",
                                    ) {
                                        draw.out.push(Msg::Window(Action::FloatingCloseTab));
                                    }
                                    if action(
                                        ui,
                                        draw,
                                        Icon::SquareArrowDown,
                                        "Dock shell",
                                        "Dock in the current tab group",
                                    ) {
                                        draw.out.push(Msg::FloatingDock);
                                    }
                                    let free =
                                        ui.available_rect_before_wrap().shrink2(vec2(0., 4.));
                                    if handle(ui, free, chosen, [0, 0]) {
                                        draw.out.push(Msg::FloatingPlaced(None));
                                    }
                                },
                            );
                        },
                    );
                    let top = ui.available_rect_before_wrap().left_top();
                    ui.painter()
                        .line_segment([top, top + vec2(size.x, 0.)], (1., theme.var("--line")));
                    if size.y < 80. || size.x < 80. {
                        return;
                    }
                    if let Some(t @ Tab::Terminal(_, id)) = &tab
                        && draw.state.reaches(&env)
                    {
                        let area = ui.available_rect_before_wrap();
                        let hub = draw.state.terminals.clone();
                        hub.0.borrow_mut().show(ui, area, None, t, *id, draw);
                    } else {
                        ui.label("Starting a shell…");
                    }
                });
            if view.floating.focused {
                crate::shell::focus_line(ui, rect.shrink2(vec2(9., 1.)), theme);
            }
            edges(ui, rect, chosen);
        });
    if drag.is_none() && view.floating.focused && response.response.clicked_elsewhere() {
        draw.out.push(Msg::FloatingBlur);
    }
}
