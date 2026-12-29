use super::*;
use crate::sidebar::Draw;
use tsumugi_core::{actions::Action, floating};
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
pub fn panel(ctx: &egui::Context, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    if !view.floating.open {
        return;
    }
    let env = floating::environment(view);
    let tab = floating::shown(view);
    let size = ctx.content_rect().size() * 0.8;
    let response = egui::Area::new(egui::Id::unique("floating terminal"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            egui::Frame::popup(&ctx.global_style()).show(ui, |ui| {
                ui.set_min_size(size);
                ui.set_max_size(size);
                ui.horizontal(|ui| {
                    for shell in floating::shells(view, &env) {
                        if ui
                            .selectable_label(
                                tab.as_ref() == Some(&Tab::Terminal(env.clone(), shell.id)),
                                &shell.name,
                            )
                            .clicked()
                        {
                            draw.out.push(Msg::FloatingSelect {
                                environment: env.clone(),
                                id: shell.id,
                            });
                        }
                    }
                    if ui.button("＋").clicked() {
                        draw.out.push(Msg::Window(Action::FloatingNew));
                    }
                    if ui.button("End shell").clicked() {
                        draw.out.push(Msg::Window(Action::FloatingCloseTab));
                    }
                    if ui.button("Hide").clicked() {
                        draw.out.push(Msg::FloatingClose);
                    }
                });
                if let Some(t @ Tab::Terminal(_, id)) = &tab
                    && draw.state.reaches(&env)
                {
                    let area = ui.available_rect_before_wrap();
                    let hub = draw.state.terminals.clone();
                    hub.0.borrow_mut().show(ui, area, None, t, *id, draw);
                } else {
                    ui.spinner();
                }
            });
        });
    if view.floating.focused && response.response.clicked_elsewhere() {
        draw.out.push(Msg::FloatingBlur);
    }
}
