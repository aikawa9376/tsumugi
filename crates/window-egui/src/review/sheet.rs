//! What the lines of a diff are drawn from, and the pieces both the padded and
//! the aligned arrangement draw.
use super::{
    FILE_H, Look, State, cards, code, pictures, render,
    render::{FOLD_H, Laid},
};
use crate::{focus_trail, sidebar::Draw, syntax, theme::Theme};
use eframe::egui::{self, Pos2, Rect, Ui, vec2};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::Path,
};
use tsumugi_core::{diff_view::DiffView, review};
use tsumugi_model::{
    EnvironmentId,
    repository::{Change, DiffKind, DiffLine, Rev},
    review as notes,
};

/// What the presses of a frame ask for.
#[derive(Default)]
pub(super) struct Pressed {
    /// Show this file whole.
    pub unfold: Option<String>,
    pub fold: Option<String>,
    pub viewed: Option<String>,
    /// Put the cursor on this line.
    pub line: Option<usize>,
    /// The files of code with lines in sight.
    pub code: BTreeSet<String>,
}

impl Pressed {
    fn sees_code(&mut self, path: &str) {
        if !self.code.contains(path) {
            self.code.insert(path.to_owned());
        }
    }
}

pub(super) struct Sheet<'a> {
    pub reading: &'a review::Reading<'a>,
    pub lines: &'a [DiffLine],
    pub numbers: &'a [notes::Numbers],
    pub breaks: &'a [Vec<usize>],
    pub marks: &'a [Vec<(usize, usize)>],
    pub by: &'a [Option<String>],
    pub standing: &'a [bool],
    /// The lines that are of a replacement; empty in one column.
    pub changed: &'a [bool],
    pub stats: &'a HashMap<String, (usize, usize)>,
    /// The height of the picture comparison under each heading that has one.
    pub pictured: &'a HashMap<usize, f32>,
    pub images: &'a HashMap<&'a str, &'a Change>,
    pub seen: &'a BTreeSet<String>,
    pub collapsed: &'a BTreeSet<String>,
    pub codes: &'a code::Codes,
    pub palette: &'a syntax::Palette,
    /// The files drawn as code, where any is.
    pub coded: Option<&'a HashSet<String>>,
    pub focus: Option<&'a focus_trail::Frame>,
    pub cursor: usize,
    pub span: (usize, usize),
    pub across: f32,
    pub view: DiffView,
    pub state: &'a State,
    pub environment: &'a EnvironmentId,
    pub worktree: &'a Path,
    pub rev: &'a Rev,
}

impl<'a> Sheet<'a> {
    pub fn laid(&self, i: usize) -> Laid<'a> {
        Laid {
            focus: self.focus,
            by: self.by.get(i).and_then(Option::as_deref),
            marks: self.marks.get(i).map_or(&[][..], Vec::as_slice),
            breaks: self.breaks.get(i).map_or(&[][..], Vec::as_slice),
            across: self.across,
            strong: false,
            code: self.code(i, false),
        }
    }

    /// The colours of the line `i`, as it stands in the `old` column or not;
    /// none where it is not of a file of code.
    pub fn code(&self, i: usize, old: bool) -> Option<render::Code<'a>> {
        let line = &self.lines[i];
        let written = match line.kind {
            DiffKind::Added | DiffKind::Removed => true,
            DiffKind::Context => line.text.starts_with(' '),
            _ => false,
        };
        let path = self.reading.path_at(i);
        (written && self.coded.is_some_and(|files| files.contains(path))).then(|| render::Code {
            spans: self.codes.of(path, line, self.numbers[i], old),
            palette: self.palette,
        })
    }

    pub fn look(&self, i: usize) -> Look {
        Look {
            lead: i == self.cursor,
            marked: self.span.0 != self.span.1 && (self.span.0..=self.span.1).contains(&i),
            noted: self.standing.get(i).copied().unwrap_or(false),
            changed: self.changed.get(i).copied().unwrap_or(false),
        }
    }

    pub fn fold_bar(
        &self,
        ui: &mut Ui,
        rect: Rect,
        hidden: u32,
        i: usize,
        theme: &Theme,
        pressed: &mut Pressed,
    ) {
        let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let path = self.reading.path_at(i);
        let place = self
            .coded
            .is_some_and(|files| files.contains(path))
            .then(|| {
                pressed.sees_code(path);
                let next = i + 1;
                self.codes
                    .place(path, &self.lines[next..], &self.numbers[next..], hidden)
            })
            .flatten();
        let size = vec2(rect.width(), FOLD_H);
        if render::fold_bar(&mut bar, size, hidden, path, place.as_deref(), theme) {
            pressed.unfold = Some(path.to_owned());
        }
    }

    /// The heading of a file at `at`, with its pictures under it.
    #[allow(clippy::too_many_arguments)]
    pub fn file(
        &self,
        ui: &mut Ui,
        at: Pos2,
        width: f32,
        i: usize,
        draw: &mut Draw<'_>,
        gallery: &mut HashMap<String, pictures::Pair>,
        pressed: &mut Pressed,
    ) {
        let size = vec2(width, FILE_H);
        let rect = Rect::from_min_size(at, size);
        let mut row_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let path = &self.lines[i].text;
        let counts = self.stats.get(path).copied().unwrap_or((0, 0));
        if i == self.cursor
            && let Some(focus) = self.focus
        {
            focus.row(ui, egui::pos2(rect.left() + 16., rect.center().y));
        }
        let header = render::file_header(
            &mut row_ui,
            size,
            path,
            counts,
            self.collapsed.contains(path),
            self.seen.contains(path),
            self.look(i),
            draw,
        );
        if header.fold {
            pressed.fold = Some(path.clone());
        }
        if header.viewed {
            pressed.viewed = Some(path.clone());
        }
        if header.select {
            pressed.line = Some(i);
        }
        if let Some(&height) = self.pictured.get(&i) {
            let pair = gallery.entry(path.clone()).or_insert_with(|| {
                pictures::Pair::read(
                    self.state,
                    self.environment,
                    self.worktree,
                    self.rev,
                    self.images[path.as_str()],
                    ui.input(|input| input.max_texture_side as u32),
                )
            });
            let under = Rect::from_min_size(rect.left_bottom(), vec2(width, height));
            pair.show(ui, under, self.view.pictures, draw.theme);
        }
    }

    /// One line in `ui`, with the numbers of both sides or of `single` alone.
    #[allow(clippy::too_many_arguments)]
    pub fn line(
        &self,
        ui: &mut Ui,
        size: egui::Vec2,
        i: usize,
        single: Option<Option<u32>>,
        laid: Laid<'_>,
        theme: &Theme,
        pressed: &mut Pressed,
    ) {
        if laid.code.is_some() {
            pressed.sees_code(self.reading.path_at(i));
        }
        let r = render::diff_line(
            ui,
            size,
            &self.lines[i],
            self.numbers[i],
            single,
            laid,
            self.look(i),
            theme,
        );
        if r.clicked() {
            pressed.line = Some(i);
        }
    }
}

/// A comment or the box for one, drawn when it is in sight. The box is always
/// drawn, so that it keeps the keyboard.
pub(super) fn card(
    ui: &mut Ui,
    card: &cards::Card<'_>,
    rect: Rect,
    mode: &mut tsumugi_core::review::Mode,
    edit: egui::Id,
    theme: &Theme,
    said: &mut cards::Said,
) {
    if ui.clip_rect().intersects(rect) || card.note.is_none() {
        card.show(ui, rect, mode, edit, theme, said);
    }
}
