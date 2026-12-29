//! The start of an issue the usage guard keeps waiting, answered where the
//! issue is read.
use super::{answered, ask};
use crate::{forms::parts, sidebar::Draw};
use eframe::egui::{self, Ui};
use std::sync::mpsc;
use tsumugi_core::question::Draft;
use tsumugi_model::{EnvironmentId, time};
use tsumugi_protocol::{Answer, Ask, HeldStart};

#[derive(Default)]
pub(super) struct Card {
    /// What was chosen, and the wait it was chosen for.
    draft: Option<(u64, Draft)>,
    open: bool,
    waiting: Option<mpsc::Receiver<Answer>>,
    sent: bool,
    refusal: Option<String>,
}

impl Card {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        env: &EnvironmentId,
        held: &HeldStart,
        editing: &mut bool,
    ) {
        let theme = draw.theme;
        let read = &held.question;
        if self
            .draft
            .as_ref()
            .is_none_or(|(wait, _)| *wait != read.wait)
        {
            *self = Self {
                draft: Some((read.wait, Draft::new(read))),
                open: !held.paused,
                ..Self::default()
            };
        }
        match answered(&mut self.waiting) {
            Some(Answer::Done) => self.sent = true,
            Some(Answer::Failed { text } | Answer::Unconfirmed { text }) => {
                self.refusal = Some(text);
            }
            Some(_) => self.refusal = Some("The work host did not answer".into()),
            None => {}
        }
        let about = tsumugi_core::held::about(held, time::now_ms());
        let waits = if held.paused {
            "A start waits for usage"
        } else {
            "A start waits for your choice"
        };
        parts::section(ui, theme, waits);
        ui.label(about);
        if !self.open {
            let label = if held.paused {
                "Start it now"
            } else {
                "Choose here"
            };
            if parts::button(ui, theme, parts::Weight::Primary, label, true) {
                self.open = true;
            }
            return;
        }
        let Some((_, draft)) = &mut self.draft else {
            return;
        };
        let busy = self.waiting.is_some() || self.sent;
        ui.add_enabled_ui(!busy, |ui| {
            for (at, question) in read.questions.iter().enumerate() {
                if !question.header.is_empty() {
                    parts::note(ui, theme, &question.header);
                }
                ui.label(&question.text);
                for (index, option) in question.options.iter().enumerate() {
                    let number = u8::try_from(index + 1).unwrap_or(u8::MAX);
                    let picked = draft
                        .choices
                        .get(at)
                        .is_some_and(|c| c.picked.contains(&number));
                    let pressed = if question.multiple {
                        let mut on = picked;
                        parts::check(ui, &mut on, option.label.as_str()).clicked()
                    } else {
                        ui.radio(picked, option.label.as_str()).clicked()
                    };
                    if pressed {
                        draft.pick(read, at, number);
                    }
                    if !option.about.is_empty() {
                        parts::note(ui, theme, &option.about);
                    }
                }
                if question.allows_own {
                    let mut own = draft
                        .choices
                        .get(at)
                        .map(|c| c.own.clone())
                        .unwrap_or_default();
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut own)
                            .hint_text("Or write your own answer…")
                            .desired_width(f32::INFINITY),
                    );
                    field.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Your own answer")
                    });
                    *editing |= field.has_focus();
                    if field.changed() {
                        draft.write(read, at, &own);
                    }
                }
            }
        });
        if let Some(text) = &self.refusal {
            parts::failed(ui, theme, text);
        }
        if self.sent {
            parts::note(ui, theme, "Sent.");
            return;
        }
        let ready = !busy && draft.ready(read);
        if parts::button(ui, theme, parts::Weight::Primary, "Answer", ready) {
            match draft.replies(read) {
                Ok(replies) => {
                    let answer = Ask::AnswerQuestions {
                        session: held.id.clone(),
                        agent: held.agent,
                        wait: read.wait,
                        replies,
                    };
                    self.refusal = None;
                    self.waiting = Some(ask(draw.state, env, answer));
                }
                Err(why) => self.refusal = Some(why),
            }
        }
    }
}
