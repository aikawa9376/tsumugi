//! A local issue opened from the tree or a conversation, to be read.
use crate::{
    conversation::document::{self, Style, Target},
    conversation::inline::Ink,
    sidebar::Draw,
    theme,
};
use eframe::egui::{self, FontId, OpenUrl, RichText, Sense};
use tsumugi_core::msg::Msg;
use tsumugi_model::LocalIssue;

/// The issue the core has open to be read.
pub fn open(view: &tsumugi_core::state::ViewState) -> Option<&LocalIssue> {
    let sheet = view.overlays.local_issues.as_ref()?;
    let id = sheet.selected.as_ref()?;
    let work = view.hosts.work(&sheet.place.environment)?;
    work.tree.local_issues.iter().find(|i| i.id == *id)
}

pub fn show(ctx: &egui::Context, draw: &mut Draw<'_>) {
    let Some(issue) = open(&draw.state.view) else {
        return;
    };
    let room = ctx.content_rect().size();
    let quiet = draw.theme.quiet;
    let response = egui::Modal::new(egui::Id::unique("issue"))
        .frame(egui::Frame::popup(&ctx.global_style()).inner_margin(18.))
        .show(ctx, |ui| {
            ui.set_width((room.x - 80.).min(820.));
            ui.horizontal(|ui| {
                if let Some(tag) = issue.tag() {
                    ui.colored_label(quiet, tag);
                }
                ui.colored_label(quiet, issue.state.word());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        draw.out.push(Msg::LocalIssuesClose);
                    }
                });
            });
            ui.label(RichText::new(&issue.title).font(theme::bold(20.)));
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height((room.y - 220.).max(120.))
                .auto_shrink([false, true])
                .show(ui, |ui| body(ui, &issue.body, draw));
        });
    if response.should_close() {
        draw.out.push(Msg::LocalIssuesClose);
    }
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
