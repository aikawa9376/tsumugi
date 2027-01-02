//! The sheet asking for a new worktree: its name, where it starts and the
//! branch it works on. The core holds it; this draws it and hands it the
//! keys that move in it.
use super::parts;
use crate::theme::ScrollExt;
use crate::{client::State, sidebar::Draw, theme};
use eframe::egui::{self, Ui};
use tsumugi_core::{
    actions::Action,
    effect::Effect,
    msg::Msg,
    overlay::{self, Holder, hints},
    state::ViewState,
    worktree::{Composer, Field, Starts},
};
use tsumugi_model::Key;
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::worktrees::start_kind;

/// A key while the sheet is on top: those that move in it are the core's,
/// the rest are the field's.
pub fn key(view: &ViewState, event: &egui::Event, out: &mut Vec<Msg>) -> bool {
    let egui::Event::Key {
        key,
        modifiers,
        pressed: true,
        ..
    } = event
    else {
        return false;
    };
    let code = crate::input::key(*key, *modifiers);
    let bound = matches!(
        overlay::action_over(&view.chrome.keymap, Holder::Composer, &code),
        Some(
            Action::OverlayUp | Action::OverlayDown | Action::OverlayChoose | Action::OverlayClose
        )
    );
    let own = matches!(
        key,
        egui::Key::Tab
            | egui::Key::Escape
            | egui::Key::Enter
            | egui::Key::ArrowUp
            | egui::Key::ArrowDown
    );
    if bound || own {
        out.push(Msg::ComposerKey(code));
    }
    bound || own
}

#[derive(Default)]
pub struct Form {
    /// The field and row last shown, to move the keys and the list after it.
    shown: Option<(Field, usize)>,
}

impl Form {
    pub fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>, editing: &mut bool) {
        let Some(composer) = draw.state.view.overlays.composer.clone() else {
            self.shown = None;
            return;
        };
        let now = (composer.field, composer.cursor);
        let before = self.shown.replace(now);
        let focus = before.is_none_or(|(field, _)| field != composer.field);
        let moved = before.is_some_and(|(_, cursor)| cursor != composer.cursor);
        let title = format!("New worktree of {}", crate::emoji::plain(&composer.project));
        let closed = parts::Sheet::new("composer-sheet", &title)
            .width(560.)
            .show(
                ctx,
                draw,
                |ui, draw| body(ui, draw, editing, &composer, focus, moved),
                |ui, draw| {
                    let theme = draw.theme;
                    for hint in hints::composer(&draw.state.view.chrome.keymap) {
                        theme::keycap(ui, &hint.keys, theme);
                        parts::note(ui, theme, hint.does);
                    }
                },
            );
        if closed {
            draw.out.push(Msg::ComposerKey(Key::new("Escape")));
        }
    }
}

fn body(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    editing: &mut bool,
    composer: &Composer,
    focus: bool,
    moved: bool,
) {
    let theme = draw.theme;
    let mut field = |ui: &mut Ui, draw: &mut Draw<'_>, which, label, value: &str| {
        let mut text = value.to_owned();
        let response = parts::field(ui, draw.theme, editing, label, &mut text, 1);
        if focus && composer.field == which {
            response.request_focus();
        } else if response.gained_focus() && composer.field != which {
            draw.out.push(Msg::ComposerFocus(which));
        }
        if text != value {
            draw.out.push(Msg::ComposerText { field: which, text });
        }
    };
    field(ui, draw, Field::Name, "Name", &composer.name);
    field(
        ui,
        draw,
        Field::Start,
        "Start from: a branch, or a commit to type",
        &composer.query,
    );
    // One child whatever it lists, so that the field under it keeps its id.
    egui::ScrollArea::vertical()
        .id_salt("composer-starts")
        .max_height(220.)
        .content_margin(egui::Margin {
            right: 12,
            ..Default::default()
        })
        .show_scroll(ui, theme, |ui| {
            match &composer.starts {
                Starts::Failed(why) => {
                    parts::failed(ui, theme, &format!("Branches could not be listed: {why}"));
                }
                Starts::Reading => parts::note(ui, theme, "Reading the branches…"),
                Starts::Read(_) => {}
            }
            for (at, row) in composer.rows().into_iter().enumerate() {
                let text = format!(
                    "{}   {}   — {}",
                    row.point.name(),
                    crate::emoji::plain(&row.subject),
                    start_kind(&row.point)
                );
                let shown = crate::forms::parts::option(ui, theme, at == composer.cursor, text);
                if moved && at == composer.cursor {
                    shown.scroll_to_me(None);
                }
                if shown.clicked() {
                    draw.out.push(Msg::ComposerCursor(at));
                }
            }
        });
    field(
        ui,
        draw,
        Field::Branch,
        "New branch (named after the directory when blank)",
        &composer.branch,
    );
}

/// Carries out what the sheet and the worktree it asked for need of the host.
pub fn effect(state: &State, effect: Effect) -> Option<Effect> {
    match effect {
        Effect::WorktreeStarts {
            environment,
            repository,
        } if state.reaches(&environment) => {
            let ask = Ask::WorktreeStarts {
                repository: repository.clone(),
            };
            let env = environment.clone();
            state.ask_in(&env, ask, move |answer| {
                let result = match answer {
                    Answer::WorktreeStarts { starts } => Ok(starts),
                    other => Err(refused(other)),
                };
                vec![Msg::WorktreeStarts {
                    environment,
                    repository,
                    result,
                }]
            });
            None
        }
        Effect::WorktreeCreate {
            environment,
            repository,
            id,
            new,
        } if state.reaches(&environment) => {
            state.ask_in(
                &environment,
                Ask::CreateWorktree { repository, new },
                move |answer| {
                    let result = match answer {
                        Answer::Worktree { path } => Ok(path),
                        other => Err(refused(other)),
                    };
                    vec![Msg::WorktreeMade { id, result }]
                },
            );
            None
        }
        Effect::WorktreeSetup {
            environment,
            repository,
            worktree,
            id,
            choice,
        } if state.reaches(&environment) => {
            let ask = Ask::SetupWorktree {
                repository,
                worktree,
                choice,
            };
            state.ask_in(&environment, ask, move |answer| {
                let result = match answer {
                    Answer::WorktreeSetup { setup } => Ok(setup),
                    other => Err(refused(other)),
                };
                vec![Msg::WorktreeSetUp { id, result }]
            });
            None
        }
        other => Some(other),
    }
}

pub fn refused(answer: Answer) -> String {
    match answer {
        Answer::Failed { text } | Answer::Unconfirmed { text } => text,
        answer => format!("the work host answered {answer:?}"),
    }
}
