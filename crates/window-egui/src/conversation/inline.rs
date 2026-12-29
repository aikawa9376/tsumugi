use super::document::Span;
use crate::{emoji, theme};
use eframe::egui::{
    self, Color32, FontId, Ui,
    text::{LayoutJob, TextFormat},
};
use std::{ops::Range, sync::Arc};

pub type Links = Vec<(Range<usize>, String)>;
pub type Codes = Vec<Range<usize>>;
#[derive(Default, PartialEq)]
pub struct Ink {
    pub link: Color32,
}
impl Ink {
    pub fn layout(
        &self,
        ui: &Ui,
        cell: &str,
        start: usize,
        spans: &[Span],
        font: FontId,
        width: f32,
    ) -> (Arc<egui::Galley>, Links, Codes) {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        let mut plain = TextFormat::simple(font, ui.visuals().text_color());
        plain.line_height = Some((plain.font_id.size * 1.5).round());
        plain.valign = egui::Align::Center;
        // Room beside a piece of code for the edge of its ground.
        let mut room = 0.;
        let mut at = 0;
        let end = start + cell.len();
        let mut links = vec![];
        let mut codes = vec![];
        for span in &spans[spans.partition_point(|s| s.bytes.end <= start)..] {
            if span.bytes.start >= end {
                break;
            }
            let a = span.bytes.start.max(start) - start;
            let b = span.bytes.end.min(end) - start;
            if a > at {
                job.append(
                    &emoji::gapped(&cell[at..a]).0,
                    std::mem::take(&mut room),
                    plain.clone(),
                )
            }
            let mut format = plain.clone();
            if span.bold {
                format.font_id = theme::bold(format.font_id.size);
            }
            if span.code {
                format.font_id = FontId::monospace(14.);
                codes.push(span.bytes.start.max(start)..span.bytes.end.min(end));
                room += 5.;
            }
            if let Some(url) = &span.url {
                format.color = self.link;
                links.push((span.bytes.clone(), url.clone()));
            }
            job.append(&emoji::gapped(&cell[a..b]).0, room, format);
            room = if span.code { 5. } else { 0. };
            at = b;
        }
        if at < cell.len() || job.sections.is_empty() {
            job.append(&emoji::gapped(&cell[at..]).0, room, plain)
        }
        (ui.painter().layout_job(job), links, codes)
    }
}
