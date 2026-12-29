//! A lesson candidate, reworded and sent where the user chooses, or
//! dismissed. The work host writes it; the window only asks.
use super::parts::{self, Pending, Weight};
use crate::sidebar::Draw;
use eframe::egui::{self, Ui};
use tsumugi_core::{lesson::LessonSheet, msg::Msg};
use tsumugi_model::{
    LessonDestination,
    time::{ago, now_ms},
};
use tsumugi_protocol::Answer;
use tsumugi_window_shared::lesson::{places, settle_ask};

struct Sheet {
    of: LessonSheet,
    fresh: bool,
    title: String,
    words: String,
    place: LessonDestination,
    change: Pending,
}

impl Sheet {
    fn new(of: LessonSheet) -> Self {
        Self {
            title: of.lesson.title.clone(),
            words: of.lesson.lesson.clone(),
            place: of.lesson.destination,
            fresh: true,
            change: Pending::default(),
            of,
        }
    }

    fn is(&self, of: &LessonSheet) -> bool {
        self.of.environment == of.environment && self.of.lesson.id == of.lesson.id
    }

    fn body(&mut self, ui: &mut Ui, draw: &Draw<'_>, editing: &mut bool) {
        let theme = draw.theme;
        let lesson = &self.of.lesson;
        let when = ago(now_ms().saturating_sub(lesson.at_ms));
        let said = format!("{} · {} · {when}", lesson.source(), lesson.origin.label());
        parts::note(ui, theme, &said);
        ui.add_enabled_ui(!self.change.busy(), |ui| {
            let title = parts::field(ui, theme, editing, "Title", &mut self.title, 1);
            if std::mem::take(&mut self.fresh) {
                title.request_focus();
            }
            parts::field(ui, theme, editing, "Lesson", &mut self.words, 4);
            parts::note(ui, theme, "Save to");
            for (each, label) in places(lesson) {
                ui.radio_value(&mut self.place, each, label);
            }
        });
        self.change.status(ui, theme);
    }
}

#[derive(Default)]
pub struct Form(Option<Sheet>);

impl Form {
    pub fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>, editing: &mut bool) {
        let Some(asked) = draw.state.view.overlays.lesson.as_ref() else {
            self.0 = None;
            return;
        };
        // The candidate may be listed anew while it is reworded.
        if !self.0.as_ref().is_some_and(|sheet| sheet.is(asked)) {
            self.0 = Some(Sheet::new(asked.clone()));
        }
        let Some(sheet) = &mut self.0 else {
            return;
        };
        match sheet.change.receive() {
            Some(Answer::Done | Answer::Kept { .. }) => draw.out.push(Msg::LessonSettled(
                sheet.of.environment.clone(),
                sheet.of.lesson.id,
            )),
            Some(_) => draw.out.push(Msg::Notice(
                "The work host returned an unexpected reply".into(),
            )),
            None => {}
        }
        let can = !sheet.change.busy();
        let ready = can && !sheet.title.trim().is_empty() && !sheet.words.trim().is_empty();
        let mut save = false;
        let mut dismiss = false;
        let closed = parts::Sheet::new("lesson-sheet", "Lesson").show(
            ctx,
            draw,
            |ui, draw| sheet.body(ui, draw, editing),
            |ui, draw| {
                let theme = draw.theme;
                save = parts::button(ui, theme, Weight::Primary, "Save", ready);
                dismiss = parts::button(ui, theme, Weight::Plain, "Dismiss", can);
                parts::closes(ui, draw);
            },
        );
        if save || dismiss {
            let written = save.then(|| (sheet.title.clone(), sheet.words.clone(), sheet.place));
            let ask = settle_ask(&sheet.of.lesson, written);
            sheet.change.send(draw.state, &sheet.of.environment, ask);
        }
        if closed {
            draw.out.push(Msg::LessonClose);
        }
    }
}
