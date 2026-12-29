//! The local issue the core has open, and the Markdown of a description;
//! the sheet itself is in `issues/`.
use crate::{
    conversation::document::{self, Style, Target},
    conversation::inline::Ink,
    sidebar::Draw,
    theme,
};
use eframe::egui::{self, FontId, OpenUrl, Sense};
use tsumugi_model::LocalIssue;

/// The issue the core has open to be read.
pub fn open(view: &tsumugi_core::state::ViewState) -> Option<&LocalIssue> {
    let sheet = view.overlays.local_issues.as_ref()?;
    let id = sheet.selected.as_ref()?;
    let work = view.hosts.work(&sheet.place.environment)?;
    work.tree.local_issues.iter().find(|i| i.id == *id)
}

pub(crate) fn body(ui: &mut egui::Ui, text: &str, draw: &Draw<'_>) {
    let doc = document::parse(text);
    let ink = Ink {
        link: draw.theme.var("--accent"),
    };
    for (row, (range, style)) in doc.rows.iter().enumerate() {
        let font = match style {
            Style::Heading => theme::bold(17.),
            Style::Code | Style::Table => FontId::monospace(13.),
            _ => FontId::proportional(15.),
        };
        let depth = doc.lists.get(&row).map_or(0, |(depth, _)| *depth);
        ui.horizontal_top(|ui| {
            ui.add_space(depth as f32 * 14.);
            let text = &doc.text[range.clone()];
            let width = ui.available_width();
            let (galley, links, _) =
                ink.layout(ui, text, range.start, &doc.spans, font, width.max(1.));
            let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
            ui.painter()
                .galley(rect.min, galley.clone(), ui.visuals().text_color());
            // The character under the pointer, to the byte the links count by.
            let link = response.hover_pos().and_then(|p| {
                let at = galley.cursor_from_pos(p - rect.min).index.0;
                let byte = range.start + text.char_indices().nth(at)?.0;
                let (_, url) = links.iter().find(|(r, _)| r.contains(&byte))?;
                match document::target(url, std::path::Path::new(""))? {
                    Target::Web(url) => Some(url),
                    _ => None,
                }
            });
            if let Some(url) = link {
                let clicked = response.clicked();
                response.on_hover_cursor(egui::CursorIcon::PointingHand);
                if clicked {
                    ui.ctx().open_url(OpenUrl::new_tab(url));
                }
            }
        });
        ui.add_space(3.);
    }
}
