//! What a diff tab compares and how it is drawn, over the diff.
use super::{Page, ask};
use crate::{a11y, forms::parts, sidebar::Draw, theme::Theme};
use eframe::egui::{self, FontId, RichText, Sense, StrokeKind, Ui, vec2};
use std::path::Path;
use tsumugi_core::{
    content::{Opening, Tab, WindowId},
    diff_view::{self, Choice, Columns, DiffMode, DiffView},
    msg::Msg,
    viewers::{Diff, ViewerAction as V},
};
use tsumugi_model::{
    EnvironmentId,
    repository::{Change, Rev, Spot},
    review::Judged,
};
use tsumugi_protocol::{Answer, Ask};

const KEYS: &str =
    "c comment · v mark lines · Enter edit · dd delete · r resolve · s send · / find";

pub(super) struct Shown<'a> {
    pub id: WindowId,
    pub environment: &'a EnvironmentId,
    pub worktree: &'a Path,
    pub rev: &'a Rev,
    pub view: DiffView,
    /// Where the branch left its base, when it has one.
    pub base: Option<&'a str>,
    pub files: Option<&'a [Change]>,
    /// One file of the change was opened, not all of it.
    pub opened: bool,
    /// The tab is wide enough, or told, to draw two columns.
    pub two_columns: bool,
}

pub(super) fn field_id(id: WindowId) -> egui::Id {
    egui::Id::unique(("review-compare", id))
}

impl Shown<'_> {
    /// Another change, at the file in sight where it has that too.
    fn switch(&self, page: &Page, to: Rev, draw: &mut Draw<'_>) {
        let here = page.here.as_deref();
        let file = self
            .files
            .and_then(|all| all.iter().find(|f| Some(f.path.as_str()) == here));
        let spot = match file {
            Some(file) => Spot::Lines(to, file.clone()),
            None => Spot::Files(to),
        };
        draw.out.push(Msg::Show {
            thing: Tab::Diff {
                environment: self.environment.clone(),
                worktree: self.worktree.to_path_buf(),
                spot: Box::new(spot),
            },
            place: None,
            how: Some(Opening::InWindow(self.id)),
        });
    }

    fn choose(&self, choice: Choice, draw: &mut Draw<'_>) {
        draw.out.push(Msg::DiffView {
            environment: self.environment.clone(),
            worktree: self.worktree.to_path_buf(),
            choice,
        });
    }

    /// Takes what the keys ask of the toolbar out of `actions`, and draws it.
    pub fn show(&self, ui: &mut Ui, page: &mut Page, actions: &mut Vec<V>, draw: &mut Draw<'_>) {
        let mut choices = diff_view::changes(self.base);
        if !choices.contains(self.rev) {
            choices.push(self.rev.clone());
        }
        let mut to = None;
        actions.retain(|action| match action {
            V::Diff(Diff::Choose(choice)) => {
                self.choose(*choice, draw);
                false
            }
            V::Diff(Diff::Change) => {
                let at = choices.iter().position(|c| c == self.rev).unwrap_or(0);
                to = Some(choices[(at + 1) % choices.len()].clone());
                false
            }
            V::Diff(Diff::Compare) => {
                page.comparing = Some(String::new());
                false
            }
            V::Close if page.comparing.is_some() => {
                page.comparing = None;
                false
            }
            _ => true,
        });
        if let Some(rx) = page.compared.take() {
            match rx.try_recv() {
                Ok(Answer::Compared { from, to: end }) => {
                    page.comparing = None;
                    to = Some(Rev::Range(from, end));
                }
                Ok(Answer::Failed { text } | Answer::Unconfirmed { text }) => {
                    page.pane.notice = Some(text);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => page.compared = Some(rx),
                _ => page.pane.notice = Some("The work host did not answer".into()),
            }
        }
        let theme = draw.theme;
        let guided = self.view.mode == DiffMode::Guide;
        egui::Frame::NONE.inner_margin(4).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4., 4.);
                for choice in &choices {
                    let tip = match choice {
                        Rev::Base(_) => "The worktree against the branch's base, committed or not",
                        Rev::WorkingCopy => "What is not committed",
                        Rev::Branch(_) => "What the branch committed",
                        _ => "",
                    };
                    let on = choice == self.rev;
                    if tool(ui, theme, on, &diff_view::called(choice), tip) && !on {
                        to = Some(choice.clone());
                    }
                }
                self.compare(ui, page, draw);
                ui.add_space(8.);
                for (label, on, tip) in [
                    ("Files", !guided, "Read the diff in file order (g r)"),
                    ("Guide", guided, "Read the diff in guide order (g r)"),
                ] {
                    if tool(ui, theme, on, label, tip) && !on {
                        self.choose(Choice::Mode, draw);
                    }
                }
                ui.add_space(8.);
                let view = &self.view;
                if tool(ui, theme, view.files, "List", "Show or hide the list (f)") {
                    self.choose(Choice::Files, draw);
                }
                if self.files.is_some_and(|files| {
                    files
                        .iter()
                        .any(|f| page.here.as_ref() == Some(&f.path) && diff_view::is_picture(f))
                }) && tool(
                    ui,
                    theme,
                    false,
                    view.pictures.label(),
                    "Compare the pictures another way (m)",
                ) {
                    self.choose(Choice::Pictures, draw);
                }
                let columns = match view.columns {
                    Columns::Auto => "Columns: auto",
                    Columns::One => "One column",
                    Columns::Two => "Two columns",
                };
                let tip =
                    "Draw the lines in two columns where there is room, in one, or in two (|)";
                if tool(ui, theme, false, columns, tip) {
                    self.choose(Choice::Columns, draw);
                }
                let tip = "Align two-column code without empty padding rows and connect hunks across the middle gutter (A)";
                if self.two_columns
                    && !guided
                    && !(self.opened && view.structural)
                    && tool(ui, theme, view.aligned, "Aligned", tip)
                {
                    self.choose(Choice::Aligned, draw);
                }
                let tip = "Show this file as difftastic reads it (D)";
                if self.opened && !guided && tool(ui, theme, view.structural, "Difftastic", tip) {
                    self.choose(Choice::Structural, draw);
                }
                if tool(ui, theme, view.wrap, "Wrap", "Wrap long lines (w)") {
                    self.choose(Choice::Wrap, draw);
                }
            });
        });
        if let Some(to) = to
            && to != *self.rev
        {
            self.switch(page, to, draw);
        }
    }

    fn compare(&self, ui: &mut Ui, page: &mut Page, draw: &mut Draw<'_>) {
        let theme = draw.theme;
        let Some(text) = &mut page.comparing else {
            if tool(ui, theme, false, "Compare…", "Compare two revisions") {
                page.comparing = Some(String::new());
            }
            return;
        };
        let edit = ui.add(
            egui::TextEdit::singleline(text)
                .id(field_id(self.id))
                .hint_text("main..HEAD — Enter compares, Escape gives up")
                .desired_width(280.)
                .frame(parts::boxed(theme)),
        );
        a11y::field(&edit, "Two revisions to compare");
        let (enter, escape) = ui.input(|i| {
            let pressed = |key| i.key_pressed(key);
            (pressed(egui::Key::Enter), pressed(egui::Key::Escape))
        });
        if escape {
            page.comparing = None;
            page.pane.notice = None;
        } else if enter && edit.lost_focus() {
            match diff_view::compared(text) {
                Some((from, to)) => {
                    let worktree = self.worktree.to_path_buf();
                    let asked = Ask::Compare { worktree, from, to };
                    page.compared = Some(ask(draw.state, self.environment, asked));
                    page.pane.notice = None;
                }
                None => page.pane.notice = Some("Write two revisions, as main..HEAD".into()),
            }
            edit.request_focus();
        } else if !edit.has_focus() {
            edit.request_focus();
        }
    }
}

/// What the diff answered last or its keys, and how many comments stand.
pub(super) fn foot(
    ui: &mut Ui,
    id: WindowId,
    notice: Option<&str>,
    comments: &[Judged],
    can_copy: bool,
    hide_notes: &mut bool,
    draw: &Draw<'_>,
) -> bool {
    let mut copy = false;
    let theme = draw.theme;
    let (github, own): (Vec<_>, Vec<_>) = comments.iter().partition(|c| c.comment.is_github());
    let resolved = own.iter().filter(|c| c.comment.resolved).count();
    let mut count = format!("{} open · {resolved} resolved", own.len() - resolved);
    if !github.is_empty() {
        count = format!("{} on GitHub · {count}", github.len());
    }
    let frame = egui::Frame::NONE
        .fill(theme.var("--raised"))
        .inner_margin(egui::Margin::symmetric(12, 4));
    let quiet = |text: &str| RichText::new(text).size(12.).color(theme.var("--text-3"));
    egui::Panel::bottom(("review-foot", id))
        .resizable(false)
        .frame(frame)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if can_copy {
                    copy = tool(
                        ui,
                        theme,
                        false,
                        "Copy who wrote",
                        "Copy, as JSON, which lines of these files agents wrote and who wrote each",
                    );
                }
                if comments.iter().any(|j| j.comment.is_note())
                    && tool(
                        ui,
                        theme,
                        !*hide_notes,
                        if *hide_notes {
                            "Notes hidden"
                        } else {
                            "Notes shown"
                        },
                        "Show or hide the notes agents left",
                    )
                {
                    *hide_notes = !*hide_notes;
                }
                let words = match notice {
                    Some(notice) => quiet(notice).color(theme.accent),
                    None => quiet(KEYS),
                };
                let line = ui.painter().layout_no_wrap(
                    count.clone(),
                    FontId::proportional(12.),
                    theme.var("--text-3"),
                );
                let room = (ui.available_width() - line.size().x - 12.).max(0.);
                ui.allocate_ui(vec2(room, 20.), |ui| {
                    ui.set_min_width(room);
                    ui.add(egui::Label::new(words).truncate());
                });
                ui.label(quiet(&count));
            });
        });
    copy
}

/// A button of the toolbar, edged in the accent while it is on.
fn tool(ui: &mut Ui, theme: &Theme, on: bool, label: &str, tip: &str) -> bool {
    let font = FontId::proportional(13.);
    let ink = theme.var("--text");
    let text = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
    let (rect, r) = ui.allocate_exact_size(vec2(text.size().x + 20., 28.), Sense::click());
    a11y::toggle(&r, on, label);
    let fill = if on || r.hovered() {
        "--select"
    } else {
        "--raised"
    };
    let edge = if on || r.has_focus() {
        theme.accent
    } else {
        theme.var("--line")
    };
    let painter = ui.painter();
    painter.rect(rect, 4., theme.var(fill), (1., edge), StrokeKind::Inside);
    painter.galley(rect.center() - text.size() / 2., text, ink);
    let clicked = r.clicked();
    if !tip.is_empty() {
        r.on_hover_text(tip);
    }
    clicked
}
