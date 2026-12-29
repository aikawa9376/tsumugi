//! A local issue opened from the tree or a conversation, to be read.
use crate::{sidebar::Draw, theme};
use eframe::egui::{self, RichText};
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

pub(crate) fn body(ui: &mut egui::Ui, text: &str, draw: &mut Draw<'_>) {
    crate::markdown::show(ui, text, 14.5, draw)
}
