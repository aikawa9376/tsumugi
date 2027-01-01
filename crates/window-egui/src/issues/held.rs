//! The start of an issue the usage guard keeps waiting, answered where the
//! issue is read.
use super::{answered, ask};
use crate::{forms::parts, sidebar::Draw, tokens::space};
use eframe::egui::{self, Ui};
use std::sync::mpsc;
use tsumugi_core::{actions::Action, icons::Icon, msg::Msg, question::Draft};
use tsumugi_model::{EnvironmentId, time};
use tsumugi_protocol::{Answer, Ask, HeldStart};

/// The way from a held start with no usable fallback to where one is set.
pub(crate) fn fallbacks_link(ui: &mut Ui, draw: &mut Draw<'_>) {
    if parts::link(ui, draw, Icon::Settings, "Configure fallbacks").clicked() {
        draw.out.push(Msg::Perform {
            action: Action::SettingsOpen,
            key: None,
            probe: Box::default(),
        });
    }
}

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
            // One that cannot be opened has nowhere else to show it.
            if held.no_configured_fallbacks && read.questions.is_empty() {
                fallbacks_link(ui, draw);
            }
            return;
        }
        let Some((_, draft)) = &mut self.draft else {
            return;
        };
        let busy = self.waiting.is_some() || self.sent;
        ui.add_enabled_ui(!busy, |ui| {
            // Several profiles to choose from would make the card tall.
            ui.spacing_mut().item_spacing.y = space::SM;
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
        let mut answer = false;
        ui.horizontal(|ui| {
            answer = parts::button(ui, theme, parts::Weight::Primary, "Answer", ready);
            if held.no_configured_fallbacks {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    fallbacks_link(ui, draw);
                });
            }
        });
        if answer {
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

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, pos2};
    use tsumugi_model::{Agent, usage::Window};
    use tsumugi_protocol::{ChoiceOption, ChoiceQuestion, QuestionRead};

    fn held(paused: bool, no_configured_fallbacks: bool) -> HeldStart {
        HeldStart {
            id: HeldStart::id_of("1"),
            name: "Fix the login".into(),
            issue: Some("i".into()),
            opener: None,
            profile: "Main".into(),
            agent: Agent::Claude,
            window: Window::Session,
            left: 14,
            resets_ms: None,
            paused,
            no_configured_fallbacks,
            question: QuestionRead {
                wait: 1,
                questions: vec![ChoiceQuestion {
                    header: "Usage".into(),
                    text: "Held.".into(),
                    options: vec![ChoiceOption {
                        label: "Start it as it is".into(),
                        about: String::new(),
                    }],
                    multiple: false,
                    allows_own: false,
                }],
                secrets: Vec::new(),
            },
        }
    }

    /// Draws the card of `held`, pressing its link where there is one: whether
    /// there is, and what was asked for.
    fn link(held: &HeldStart) -> (bool, Vec<Msg>) {
        let (state, ctx) = (crate::client::State::default(), egui::Context::default());
        let theme = crate::theme::Theme::apply(&ctx, &tsumugi_term::Palette::default());
        crate::theme::fonts(&ctx);
        let mut pictures = crate::pictures::Pictures::default();
        let (mut card, env) = (Card::default(), EnvironmentId::default());
        let mut out = Vec::new();
        let mut draw_once = |events: Vec<Event>| -> Option<Pos2> {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_max(pos2(0., 0.), pos2(800., 600.))),
                events,
                ..RawInput::default()
            };
            let mut drawn = ctx.run_ui(input, |ui| {
                let mut draw = Draw {
                    state: &state,
                    gpu: None,
                    theme: &theme,
                    pictures: &mut pictures,
                    out: &mut out,
                };
                card.show(ui, &mut draw, &env, held, &mut false);
            });
            drawn.textures_delta.clear();
            drawn
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    Shape::Text(text) if text.galley.text() == "Configure fallbacks" => {
                        Some(text.pos + text.galley.size() / 2.)
                    }
                    _ => None,
                })
        };
        draw_once(Vec::new());
        let Some(at) = draw_once(Vec::new()) else {
            return (false, out);
        };
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for events in [
            vec![Event::PointerMoved(at)],
            vec![button(true)],
            vec![button(false)],
        ] {
            draw_once(events);
        }
        (true, out)
    }

    #[test]
    fn a_held_card_links_to_the_settings_only_opened_and_without_a_configured_fallback() {
        let (shown, out) = link(&held(false, true));
        assert!(shown);
        assert!(matches!(
            out.as_slice(),
            [Msg::Perform {
                action: Action::SettingsOpen,
                ..
            }]
        ));
        assert!(!link(&held(false, false)).0);
        // Waiting for its reset, it is folded.
        assert!(!link(&held(true, true)).0);
    }
}
