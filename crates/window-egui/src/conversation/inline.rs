use super::document::Span;
use crate::{
    diagrams::{self, Kind as DiagramKind, Picture, State as DiagramState},
    emoji, theme,
};
use eframe::egui::{
    self, Color32, FontId, Ui, Vec2,
    text::{LayoutJob, TextFormat},
};
use std::{ops::Range, sync::Arc};
use tsumugi_term::Palette;
use unicode_segmentation::UnicodeSegmentation;

pub type Links = Vec<(Range<usize>, String)>;
pub type Codes = Vec<Range<usize>>;

/// A rendered inline formula placed over a 2-glyph unbreakable gap in a galley.
pub struct InlineFormula {
    pub glyph: usize,
    pub picture: Picture,
    pub size: Vec2,
}

/// An inline formula whose render failed or whose renderer is unavailable.
pub struct InlineFailure {
    pub bytes: Range<usize>,
    pub note: String,
}

pub struct LaidOut {
    pub galley: Arc<egui::Galley>,
    pub links: Links,
    pub codes: Codes,
    pub formulas: Vec<InlineFormula>,
    pub failures: Vec<InlineFailure>,
    pub bytes: Vec<usize>,
    pub pictures: Vec<Option<char>>,
    pub has_math: bool,
}

#[derive(Default, PartialEq)]
pub struct Ink {
    pub link: Color32,
    pub body: Color32,
    pub code: Color32,
    pub muted: Color32,
    pub syntax: [Color32; 8],
}

impl Ink {
    /// Keep all cached glyph colours in the transcript cache key.
    pub fn new(theme: &theme::Theme) -> Self {
        Self {
            link: theme.var("--accent"),
            body: Color32::PLACEHOLDER,
            code: theme.var("--hue-project"),
            muted: theme.var("--text-3"),
            syntax: [
                theme.var("--text"),
                theme.var("--text-3"),
                theme.var("--done"),
                theme.var("--usage-cpu"),
                theme.var("--coord"),
                theme.var("--hue-issue"),
                theme.var("--done"),
                theme.var("--fail"),
            ],
        }
    }

    /// Apply inline styles identically beside text and formula placeholders.
    pub fn styled(&self, plain: &TextFormat, span: &Span) -> TextFormat {
        let mut format = plain.clone();
        if span.bold {
            format.font_id = theme::bold(format.font_id.size);
        }
        if span.code {
            format.font_id = FontId::monospace(format.font_id.size * 0.88);
            format.color = self.code;
        }
        if span.url.is_some() {
            format.color = self.link;
        }
        format.italics = span.italic;
        if span.strike {
            format.color = self.muted;
            format.strikethrough = egui::Stroke::new(1., self.muted);
        }
        format
    }

    pub fn layout(
        &self,
        ui: &Ui,
        cell: &str,
        start: usize,
        spans: &[Span],
        font: FontId,
        width: f32,
    ) -> (Arc<egui::Galley>, Links, Codes) {
        let laid = self.layout_inner(ui, cell, start, spans, font, width, None, self.body);
        (laid.galley, laid.links, laid.codes)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn layout_with_math(
        &self,
        ui: &Ui,
        cell: &str,
        start: usize,
        spans: &[Span],
        font: FontId,
        width: f32,
        palette: Option<&Palette>,
    ) -> LaidOut {
        self.layout_inner(
            ui,
            cell,
            start,
            spans,
            font,
            width,
            palette,
            Color32::PLACEHOLDER,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_inner(
        &self,
        ui: &Ui,
        cell: &str,
        start: usize,
        spans: &[Span],
        font: FontId,
        width: f32,
        palette: Option<&Palette>,
        text_color: Color32,
    ) -> LaidOut {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        let mut plain = TextFormat::simple(font.clone(), text_color);
        let base_line = (plain.font_id.size * 1.5).round();
        plain.line_height = Some(base_line);
        plain.valign = egui::Align::Center;
        // Room beside a piece of code or inline formula for its ground/breathing space.
        let mut room = 0.;
        let mut at = 0;
        let end = start + cell.len();
        let mut links = vec![];
        let mut codes = vec![];
        let mut formulas = vec![];
        let mut failures = vec![];
        let mut bytes = vec![];
        let mut pictures = vec![];
        let mut has_math = false;
        let scale = ui.ctx().pixels_per_point();
        let mut nb_unit: Option<f32> = None;

        let push_slice = |job: &mut LayoutJob,
                          bytes: &mut Vec<usize>,
                          pictures: &mut Vec<Option<char>>,
                          slice: &str,
                          base_offset: usize,
                          leading: f32,
                          format: TextFormat| {
            let (gapped, pics) = emoji::gapped(slice);
            pictures.extend(pics);
            for (g_at, g) in slice.grapheme_indices(true) {
                if emoji::gapped(g).1.is_empty() {
                    bytes.extend(g.char_indices().map(|(j, _)| base_offset + g_at + j));
                } else {
                    bytes.push(base_offset + g_at);
                }
            }
            job.append(&gapped, leading, format);
        };

        for span in &spans[spans.partition_point(|s| s.bytes.end <= start)..] {
            if span.bytes.start >= end {
                break;
            }
            let a = span.bytes.start.max(start) - start;
            let b = span.bytes.end.min(end) - start;
            if a > at {
                push_slice(
                    &mut job,
                    &mut bytes,
                    &mut pictures,
                    &cell[at..a],
                    start + at,
                    std::mem::take(&mut room),
                    plain.clone(),
                );
            }
            if span.math {
                has_math = true;
                let formula_src = &cell[a..b];
                let state = palette.map(|p| {
                    diagrams::get(
                        ui.ctx(),
                        DiagramKind::InlineMath,
                        formula_src,
                        p,
                        font.size,
                        scale,
                    )
                });
                match state {
                    Some(DiagramState::Ready(picture)) => {
                        let fitted = diagrams::fit(picture.size, (width - 4.).max(1.));
                        let unit = *nb_unit.get_or_insert_with(|| {
                            ui.painter()
                                .layout_no_wrap(
                                    "\u{00A0}\u{00A0}".into(),
                                    FontId::monospace(1.0),
                                    Color32::TRANSPARENT,
                                )
                                .size()
                                .x
                        });
                        let glyph = bytes.len();
                        let mut format = plain.clone();
                        format.font_id = FontId::monospace(1.0);
                        format.color = Color32::TRANSPARENT;
                        format.line_height = Some(fitted.y.max(base_line));
                        // Non-zero leading space prevents LayoutJob::append from merging two
                        // adjacent formula placeholders into one section.
                        let leading = std::mem::take(&mut room).max(1.5);
                        job.append("\u{00A0}", leading, format.clone());
                        // egui spaces the first glyph of a section too, so the
                        // width goes between the two.
                        format.extra_letter_spacing = (fitted.x - unit).max(0.01);
                        job.append("\u{00A0}", 0., format);
                        let mid = formula_src.floor_char_boundary(formula_src.len() / 2);
                        bytes.push(start + a);
                        bytes.push(start + a + mid);
                        formulas.push(InlineFormula {
                            glyph,
                            picture,
                            size: fitted,
                        });
                        room = 1.5;
                    }
                    other => {
                        if let Some(DiagramState::Failed(note)) = other {
                            failures.push(InlineFailure {
                                bytes: (start + a)..(start + b),
                                note,
                            });
                        }
                        let mut format = plain.clone();
                        format.font_id = FontId::monospace((font.size * 0.88).round());
                        codes.push((start + a)..(start + b));
                        room += 5.;
                        push_slice(
                            &mut job,
                            &mut bytes,
                            &mut pictures,
                            formula_src,
                            start + a,
                            room,
                            format,
                        );
                        room = 5.;
                    }
                }
                at = b;
                continue;
            }
            let format = self.styled(&plain, span);
            if span.code {
                codes.push(span.bytes.start.max(start)..span.bytes.end.min(end));
                room += 5.;
            }
            if let Some(url) = &span.url {
                links.push((span.bytes.clone(), url.clone()));
            }
            push_slice(
                &mut job,
                &mut bytes,
                &mut pictures,
                &cell[a..b],
                start + a,
                room,
                format,
            );
            room = if span.code { 5. } else { 0. };
            at = b;
        }
        if at < cell.len() || job.sections.is_empty() {
            push_slice(
                &mut job,
                &mut bytes,
                &mut pictures,
                &cell[at..],
                start + at,
                room,
                plain,
            );
        }
        bytes.push(start + cell.len());
        LaidOut {
            galley: ui.painter().layout_job(job),
            links,
            codes,
            formulas,
            failures,
            bytes,
            pictures,
            has_math,
        }
    }
}
