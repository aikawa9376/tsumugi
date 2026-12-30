//! The comments of a diff, each under the line it ends at, and the box one is
//! written in.
use crate::forms::parts;
use crate::theme::{self, Theme};
use crate::tokens::{radius, space};
use eframe::egui::{self, Align2, FontId, Galley, Rect, StrokeKind, Ui, pos2, vec2};
use std::sync::Arc;
use tsumugi_core::review::Mode;
use tsumugi_model::review::{Freshness, Judged};

const HEADER: f32 = space::LG + space::MD;
const BODY: f32 = HEADER + space::MD;
const LEFT: f32 = 76.;
const WIDE: f32 = 760.;
const WRITING: f32 = 128.;

fn comment_height(text: f32) -> f32 {
    2. * (space::BASE + space::MD) + BODY + text
}

pub struct Card<'a> {
    /// The row it is drawn under.
    pub row: usize,
    pub height: f32,
    /// None for the box a comment is written in.
    pub note: Option<&'a Judged>,
    text: Option<Arc<Galley>>,
    /// Whether the cursor is on it.
    on: bool,
}

/// What was pressed in the box.
#[derive(Default)]
pub struct Said {
    pub save: bool,
    pub cancel: bool,
}

fn across(width: f32) -> f32 {
    (width - LEFT - 16.).clamp(120., WIDE)
}

/// Who a comment is of, and how it stands.
fn told(note: &Judged) -> (String, Vec<(&'static str, &'static str)>) {
    let comment = &note.comment;
    let said = tsumugi_core::review::said(&comment.anchor);
    let by = match &comment.author {
        Some(author) => format!("{author} · {said}"),
        None => said,
    };
    let states = [
        (comment.is_github(), "GitHub", "--coord"),
        (note.freshness == Freshness::Outdated, "outdated", "--wait"),
        (comment.resolved, "resolved", "--done"),
        (comment.sent, "sent", "--run"),
    ];
    let states = states.into_iter().filter(|(on, ..)| *on);
    (by, states.map(|(_, word, ink)| (word, ink)).collect())
}

impl<'a> Card<'a> {
    pub fn of(ui: &Ui, note: &'a Judged, row: usize, on: bool, width: f32, theme: &Theme) -> Self {
        let ink = theme.var(if note.comment.resolved {
            "--text-3"
        } else {
            "--text"
        });
        let text = ui.painter().layout(
            note.comment.text.clone(),
            FontId::proportional(13.),
            ink,
            across(width) - 2. * space::LG,
        );
        Self {
            row,
            height: comment_height(text.size().y),
            note: Some(note),
            text: Some(text),
            on,
        }
    }

    pub fn writing(row: usize) -> Self {
        Self {
            row,
            height: WRITING,
            note: None,
            text: None,
            on: true,
        }
    }

    pub fn show(
        &self,
        ui: &mut Ui,
        rect: Rect,
        mode: &mut Mode,
        edit: egui::Id,
        theme: &Theme,
        said: &mut Said,
    ) {
        let card = Rect::from_min_size(
            rect.min + vec2(LEFT, space::BASE),
            vec2(across(rect.width()), rect.height() - 2. * space::BASE),
        );
        let edge = if self.on {
            theme.accent
        } else {
            theme.var("--line")
        };
        let painter = ui.painter().with_clip_rect(card.intersect(ui.clip_rect()));
        painter.rect_filled(card, radius::MD, theme.var("--raised"));
        painter.rect_stroke(card, radius::MD, (1., edge), StrokeKind::Inside);
        let inner = card.shrink2(vec2(space::LG, space::MD));
        if let (Some(note), Some(text)) = (self.note, &self.text) {
            let tint = if self.on {
                theme.accent
            } else if note.freshness == Freshness::Outdated {
                theme.var("--fail")
            } else if note.comment.is_github() {
                theme.var("--text-2")
            } else {
                theme.var("--wait")
            };
            painter.rect_filled(
                Rect::from_min_size(card.min + vec2(0., 2.), vec2(3., card.height() - 4.)),
                1.,
                tint,
            );
            let (by, states) = told(note);
            let y = inner.top() + HEADER / 2.;
            let by = theme::line(
                &painter,
                &by,
                theme::bold(12.),
                theme.var("--text-2"),
                inner.width() * 0.6,
            );
            let mut x = inner.left() + by.size().x + 8.;
            painter.galley(pos2(inner.left(), y - by.size().y / 2.), by, theme.accent);
            for (word, ink) in states {
                let font = FontId::proportional(12.);
                let ink = theme.var(ink);
                x = painter
                    .text(pos2(x, y), Align2::LEFT_CENTER, word, font, ink)
                    .right()
                    + 8.;
            }
            painter.galley(
                pos2(inner.left(), inner.top() + BODY),
                text.clone(),
                theme.accent,
            );
            return;
        }
        let Mode::Writing { text, .. } = mode else {
            return;
        };
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        ui.spacing_mut().item_spacing.y = space::MD;
        egui::ScrollArea::vertical()
            .id_salt("comment")
            .max_height(66.)
            .show(&mut ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(text)
                        .id(edit)
                        .frame(
                            egui::Frame::NONE
                                .stroke((1., theme.var("--line-strong")))
                                .corner_radius(radius::MD)
                                .inner_margin(egui::Margin::symmetric(8, 5)),
                        )
                        .hint_text("Comment on this line")
                        .desired_width(f32::INFINITY)
                        .desired_rows(3),
                )
                .request_focus();
            });
        ui.horizontal(|ui| {
            let keys = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::Escape),
                    i.modifiers.command && i.key_pressed(egui::Key::Enter),
                )
            });
            said.save = parts::compact(ui, theme, "Save comment", true).clicked() || keys.1;
            said.cancel = parts::compact(ui, theme, "Cancel", true).clicked() || keys.0;
            ui.weak("Ctrl+Enter saves");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::{
        repository::Rev,
        review::{Anchor, Comment, Side},
    };

    #[test]
    fn comment_height_reserves_both_margins_and_the_body_gap() {
        assert_eq!(BODY - HEADER, 6.);
        assert_eq!(comment_height(40.), 8. + 6. + HEADER + 6. + 40. + 6. + 8.);
    }

    #[test]
    fn a_comment_says_who_left_it_and_how_it_stands() {
        let mut note = Judged {
            comment: Comment {
                id: 1,
                rev: Rev::WorkingCopy,
                anchor: Anchor {
                    path: "a.rs".into(),
                    side: Side::New,
                    start: 1,
                    end: 1,
                },
                quoted: Vec::new(),
                text: "fix".into(),
                resolved: false,
                sent: true,
                author: None,
                github: None,
            },
            freshness: Freshness::Current,
        };
        assert_eq!(
            told(&note),
            ("after, line 1".into(), vec![("sent", "--run")])
        );
        note.freshness = Freshness::Outdated;
        note.comment.sent = false;
        note.comment.author = Some("abcd".into());
        assert_eq!(
            told(&note),
            ("abcd · after, line 1".into(), vec![("outdated", "--wait")])
        );
    }
}
