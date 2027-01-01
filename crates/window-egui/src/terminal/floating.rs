use super::*;
use crate::sidebar::Draw;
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

pub fn panel(ctx: &egui::Context, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    if !view.floating.open {
        return;
    }
    let env = floating::environment(view);
    let tab = floating::shown(view);
    let size = panel_size(ctx.content_rect().size()) - vec2(2., 2.);
    let theme = draw.theme;
    let edge = if view.floating.focused {
        "--focus-frame"
    } else {
        "--line-strong"
    };
    let response = egui::Area::new(egui::Id::unique("floating terminal"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-28., -44.))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(theme.var("--panel"))
                .stroke((1., theme.var(edge)))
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
                            for (index, shell) in
                                floating::shells(view, &env).into_iter().enumerate()
                            {
                                let on =
                                    tab.as_ref() == Some(&Tab::Terminal(env.clone(), shell.id));
                                let (slot, r) = ui.allocate_exact_size(
                                    vec2(if index < 9 { 24. } else { 30. }, 24.),
                                    egui::Sense::click(),
                                );
                                crate::a11y::tab(&r, on, &shell.name);
                                let hot = on || r.hovered() || r.has_focus();
                                if hot {
                                    ui.painter().rect_filled(slot, 6, theme.var("--select"));
                                }
                                ui.painter().text(
                                    slot.center(),
                                    egui::Align2::CENTER_CENTER,
                                    index + 1,
                                    egui::FontId::monospace(11.),
                                    theme.var(if hot { "--text" } else { "--text-2" }),
                                );
                                if r.on_hover_text(&shell.name).clicked() {
                                    draw.out.push(Msg::FloatingSelect {
                                        environment: env.clone(),
                                        id: shell.id,
                                    });
                                }
                            }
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
                                },
                            );
                        },
                    );
                    let top = ui.available_rect_before_wrap().left_top();
                    ui.painter()
                        .line_segment([top, top + vec2(size.x, 0.)], (1., theme.var("--line")));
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
        });
    if view.floating.focused && response.response.clicked_elsewhere() {
        draw.out.push(Msg::FloatingBlur);
    }
}
