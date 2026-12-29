//! The field that takes a link or a path to attach, while one is asked.
use super::parts::{self, Weight};
use crate::sidebar::Draw;
use eframe::egui;
use tsumugi_core::{
    attach::{Input, typed_link},
    msg::Msg,
};

#[derive(Default)]
pub struct Form {
    opened: Option<Input>,
    typed: String,
}

impl Form {
    pub fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>, editing: &mut bool) {
        let Some(input) = draw.state.view.overlays.linking else {
            self.opened = None;
            return;
        };
        let focus = self.opened != Some(input);
        if focus {
            self.opened = Some(input);
            self.typed.clear();
        }
        let mut attach = false;
        let mut pressed = false;
        let mut cancel = false;
        let ready = typed_link(&self.typed).is_some();
        let typed = &mut self.typed;
        let closed = parts::Sheet::new("linking-sheet", "Attach a link or a path")
            .width(460.)
            .show(
                ctx,
                draw,
                |ui, draw| {
                    let theme = draw.theme;
                    let label = "https://… or /path/to/notes.md";
                    let response = parts::field(ui, theme, editing, label, typed, 1);
                    if focus {
                        response.request_focus();
                    }
                    attach |=
                        response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    parts::note(
                        ui,
                        theme,
                        "Named in the text when it is sent or saved, for the agent to read \
                         itself.",
                    );
                },
                |ui, draw| {
                    let theme = draw.theme;
                    pressed = parts::button(ui, theme, Weight::Primary, "Attach", ready);
                    cancel = parts::button(ui, theme, Weight::Plain, "Cancel", true);
                },
            );
        if (attach || pressed)
            && let Some(path) = typed_link(&self.typed)
        {
            draw.out.push(Msg::Attach {
                into: input,
                paths: vec![path],
            });
        } else if cancel || closed {
            draw.out.push(Msg::LinkClose);
        }
    }
}
