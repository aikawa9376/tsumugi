//! The list of a repository's worktrees to clean up, and what deleting the
//! chosen ones asks of the host. The core holds it and reads its keys.
use super::{
    composer::refused,
    parts::{self, Weight},
};
use crate::{client::State, sidebar::Draw, theme};
use eframe::egui::{self, RichText, Sense, Ui};
use tsumugi_core::{
    effect::Effect,
    msg::Msg,
    overlay::{confirm, hints},
    worktree::{Cleanup, cleanup_size},
};
use tsumugi_model::{EnvironmentId, Key};
use tsumugi_protocol::{Answer, Ask, Request};
use tsumugi_window_shared::worktrees::cleanup_name;

#[derive(Default)]
pub struct Form {
    cursor: usize,
    /// The sessions the question shown says deleting will stop: no other is
    /// stopped from here.
    doomed: Vec<(EnvironmentId, String)>,
}

impl Form {
    /// Keeps what the question on screen would end, until it is answered.
    fn watch(&mut self, question: Option<&confirm::Ask>) {
        self.doomed.clear();
        match question {
            Some(confirm::Ask::DeleteWorktree {
                environment,
                sessions,
                ..
            }) => {
                let ids = sessions.iter().map(|s| (environment.clone(), s.id.clone()));
                self.doomed.extend(ids);
            }
            Some(confirm::Ask::CleanUpWorktrees {
                environment,
                doomed,
            }) => {
                let ids = doomed.iter().flat_map(|d| &d.sessions);
                self.doomed
                    .extend(ids.map(|s| (environment.clone(), s.id.clone())));
            }
            _ => {}
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        self.watch(draw.state.view.overlays.confirm.as_ref());
        let Some(cleanup) = draw.state.view.overlays.cleanup.clone() else {
            self.cursor = 0;
            return;
        };
        let moved = std::mem::replace(&mut self.cursor, cleanup.cursor) != cleanup.cursor;
        let title = format!(
            "Clean up the worktrees of {}",
            crate::emoji::plain(&cleanup.project)
        );
        let pins = cleanup.pins_supported(&draw.state.view.hosts);
        let closed = parts::Sheet::new("cleanup-sheet", &title).width(720.).show(
            ctx,
            draw,
            |ui, draw| body(ui, draw, &cleanup, pins, moved),
            |ui, draw| {
                let theme = draw.theme;
                let chosen = format!(
                    "{} chosen, {} to be freed",
                    cleanup.chosen(),
                    cleanup_size(cleanup.reclaimed())
                );
                ui.vertical(|ui| {
                    parts::note(ui, theme, &chosen);
                    ui.horizontal_wrapped(|ui| {
                        let keymap = &draw.state.view.chrome.keymap;
                        for hint in hints::cleanup(keymap, pins) {
                            theme::keycap(ui, &hint.keys, theme);
                            parts::note(ui, theme, hint.does);
                        }
                    });
                });
            },
        );
        if closed {
            draw.out.push(Msg::CleanupKey(Key::new("Escape")));
        }
    }

    /// Carries out the listing, pinning and deleting, and the stops the
    /// confirmed question named.
    pub fn effect(&mut self, state: &State, effect: Effect) -> Option<Effect> {
        match effect {
            Effect::Host {
                environment,
                request: Request::Stop { session },
            } if state.reaches(&environment)
                && self
                    .doomed
                    .iter()
                    .any(|(e, id)| *e == environment && *id == session.id) =>
            {
                if let Some(link) = state.link_in(&environment) {
                    link.send(Request::Stop { session });
                }
                None
            }
            Effect::CleanupScan {
                environment,
                repository,
            } if state.reaches(&environment) => {
                let ask = Ask::CleanupEntries {
                    repository: repository.clone(),
                };
                let env = environment.clone();
                state.ask_in(&env, ask, move |answer| {
                    let result = match answer {
                        Answer::CleanupEntries { entries } => Ok(entries),
                        other => Err(refused(other)),
                    };
                    vec![Msg::CleanupRead {
                        environment,
                        repository,
                        result,
                    }]
                });
                None
            }
            Effect::CleanupSetPinned {
                environment,
                path,
                pinned,
            } if state.reaches(&environment) => {
                let ask = Ask::SetWorktreePinned {
                    path: path.clone(),
                    pinned,
                };
                let env = environment.clone();
                state.ask_in(&env, ask, move |answer| {
                    let result = match answer {
                        Answer::Done => Ok(pinned),
                        other => Err(refused(other)),
                    };
                    vec![Msg::CleanupPinned {
                        environment,
                        path,
                        result,
                    }]
                });
                None
            }
            Effect::WorktreeInspect { environment, path } if state.reaches(&environment) => {
                let ask = Ask::WorktreeStanding { path: path.clone() };
                let env = environment.clone();
                state.ask_in(&env, ask, move |answer| {
                    let result = match answer {
                        Answer::WorktreeStanding { standing } => Ok(standing),
                        other => Err(refused(other)),
                    };
                    vec![Msg::WorktreeInspected {
                        environment,
                        path,
                        result,
                    }]
                });
                None
            }
            Effect::WorktreeDelete {
                environment,
                path,
                force,
                branch,
            } if state.reaches(&environment) => {
                let ask = Ask::DeleteWorktree {
                    path: path.clone(),
                    force,
                    branch,
                };
                let env = environment.clone();
                state.ask_in(&env, ask, move |answer| {
                    let result = match answer {
                        Answer::WorktreeRemoved { removed } => Ok(removed),
                        other => Err(refused(other)),
                    };
                    vec![Msg::WorktreeDeleted {
                        environment,
                        path,
                        result,
                    }]
                });
                None
            }
            other => Some(other),
        }
    }
}

fn body(ui: &mut Ui, draw: &mut Draw<'_>, cleanup: &Cleanup, pins: bool, moved: bool) {
    let theme = draw.theme;
    let large = cleanup.large_finished_bytes();
    if large > 0 {
        let words = format!("Large finished worktrees use {}", cleanup_size(large));
        ui.label(RichText::new(words).size(12.).color(theme.var("--wait")));
    }
    if let Some(why) = cleanup.failed() {
        parts::failed(
            ui,
            theme,
            &format!("The worktrees could not be listed: {why}"),
        );
    }
    if cleanup.reading() {
        parts::note(ui, theme, "Reading the worktrees…");
    } else if cleanup.failed().is_none() && cleanup.rows().is_empty() {
        parts::note(
            ui,
            theme,
            "This repository has no worktree but its main checkout.",
        );
    }
    let now = tsumugi_model::time::now_ms() / 1000;
    for (at, row) in cleanup.rows().iter().enumerate() {
        let name = cleanup_name(&row.entry);
        let mark = if row.selected {
            "[x]"
        } else if row.choosable() {
            "[ ]"
        } else {
            "[-]"
        };
        let fill = if at == cleanup.cursor {
            theme.var("--select")
        } else {
            egui::Color32::TRANSPARENT
        };
        // Sensed before its contents, so the pin button keeps its own presses.
        let row_of = egui::UiBuilder::new()
            .id_salt(("cleanup-row", at))
            .sense(Sense::click());
        let pressed = ui
            .scope_builder(row_of, |ui| {
                egui::Frame::new()
                    .fill(fill)
                    .corner_radius(6.)
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.monospace(mark);
                            let ink = if row.large_finished() {
                                theme.var("--wait")
                            } else {
                                theme.var("--text")
                            };
                            ui.label(RichText::new(&name).color(ink));
                            parts::note(ui, theme, &row.entry.path.display().to_string());
                            if pins && row.can_pin() {
                                let pin = if row.entry.standing.pinned {
                                    "Unpin"
                                } else {
                                    "Pin"
                                };
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let free = !row.pin_pending;
                                        if parts::button(ui, theme, Weight::Plain, pin, free) {
                                            draw.out.push(Msg::CleanupPin(at));
                                        }
                                    },
                                );
                            }
                        });
                        parts::note(ui, theme, &row.facts(now).join(" · "));
                    });
            })
            .response;
        let said = format!("{mark} {name}");
        pressed.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &said));
        if pressed.clicked() {
            draw.out.push(Msg::CleanupToggle(at));
        }
        if pressed.secondary_clicked() && pins {
            draw.out.push(Msg::CleanupPin(at));
        }
        if moved && at == cleanup.cursor {
            pressed.scroll_to_me(None);
        }
    }
}
