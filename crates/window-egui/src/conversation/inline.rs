use super::document::Span;
use crate::{emoji, theme};
use eframe::egui::{
    self, Color32, FontId, Ui,
    text::{LayoutJob, TextFormat},
};
use std::{ops::Range, sync::Arc};

pub type Links = Vec<(Range<usize>, String)>;
#[derive(Default, PartialEq)]
pub struct Ink {
    pub link: Color32,
    pub code: Color32,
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
    ) -> (Arc<egui::Galley>, Links) {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        let plain = TextFormat::simple(font, ui.visuals().text_color());
        let mut at = 0;
        let end = start + cell.len();
        let mut links = vec![];
        for span in &spans[spans.partition_point(|s| s.bytes.end <= start)..] {
            if span.bytes.start >= end {
                break;
            }
            let a = span.bytes.start.max(start) - start;
            let b = span.bytes.end.min(end) - start;
            if a > at {
                job.append(&emoji::gapped(&cell[at..a]).0, 0., plain.clone())
            }
            let mut format = plain.clone();
            if span.bold {
                format.font_id = theme::bold(format.font_id.size);
            }
            if span.code {
                format.font_id = FontId::monospace(14.);
                format.background = self.code;
            }
            if let Some(url) = &span.url {
                format.color = self.link;
                links.push((span.bytes.clone(), url.clone()));
            }
            job.append(&emoji::gapped(&cell[a..b]).0, 0., format);
            at = b;
        }
        if at < cell.len() || job.sections.is_empty() {
            job.append(&emoji::gapped(&cell[at..]).0, 0., plain)
        }
        (ui.painter().layout_job(job), links)
    }
}
