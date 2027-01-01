//! The core holds the choice until the switching modifiers are released.
use crate::{pane_router, sidebar::Draw, theme};
use eframe::egui::{self, Align2, FontId, Rect, Role, Sense, WidgetInfo, vec2};
use tsumugi_core::{
    content::{Tab, TabKind},
    icons::Icon,
};

fn capacity(height: f32) -> usize {
    (((height * 0.6).min(320.) - 32.) / 28.).floor() as usize
}

fn mark(tab: &Tab) -> (Icon, &'static str) {
    match tab {
        Tab::Session(..) => (Icon::Message, "--hue-session"),
        Tab::Draft { .. } => (Icon::MessagePlus, "--hue-session"),
        Tab::Terminal(..) => (Icon::Terminal2, "--text-3"),
        Tab::Browser { .. } => (Icon::World, "--hue-port"),
        Tab::Viewer(..) => (Icon::FileText, "--text-3"),
        Tab::Drawn { .. } => (Icon::Photo, "--text-3"),
        Tab::Diff { .. } => (Icon::FileDiff, "--hue-repo"),
        Tab::GitHub { .. } => (Icon::BrandGithub, "--hue-repo"),
        Tab::CheckLog { .. } => (Icon::ListTree, "--hue-repo"),
        Tab::Board(_) => (Icon::LayoutDashboard, "--hue-project"),
        Tab::BotHome { .. } => (Icon::MessagePlus, "--hue-bot"),
    }
}

pub(super) fn show(ctx: &egui::Context, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    let Some(open) = &view.overlays.switcher else {
        return;
    };
    let room = ctx.content_rect().size();
    let width = (room.x - 48.).clamp(100., 360.) - 10.;
    let quiet = draw.theme.var("--text-3");
    let rows = capacity(room.y);
    let first = (open.at + 1).saturating_sub(rows);
    let area = egui::Area::new(egui::Id::unique("tab-switcher"))
        .order(egui::Order::Foreground)
        .interactable(false)
        .anchor(Align2::CENTER_TOP, vec2(0., room.y * 0.12))
        .show(ctx, |ui| {
            super::sheets::frame(draw.theme)
                .inner_margin(4.)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    let (title, _) = ui.allocate_exact_size(vec2(width, 22.), Sense::hover());
                    ui.painter().text(
                        title.left_center() + vec2(8., 0.),
                        Align2::LEFT_CENTER,
                        "Switch Tab",
                        FontId::proportional(11.),
                        quiet,
                    );
                    let mut selection = crate::motion::Selection::new(
                        ui,
                        "switcher",
                        ui.scope_id(),
                        draw.state.view.config.settings.smooth_selection,
                    );
                    selection.offset(first as f32 * 28.);
                    let tabs = view.content.windows.tabs();
                    for (i, key) in open.tabs.iter().enumerate().skip(first).take(rows) {
                        let Some(tab) = tabs.iter().find(|t| t.key() == *key) else {
                            continue;
                        };
                        let shows = &tab.focused().shows;
                        let name = tab.shown_title().map(str::to_owned).unwrap_or_else(|| {
                            let name = pane_router::title(view, shows);
                            let count = tab.windows().len();
                            if count > 1 {
                                format!("{name} · {count}")
                            } else {
                                name
                            }
                        });
                        let kind = match shows.kind() {
                            TabKind::Session => "Session",
                            TabKind::Terminal => "Terminal",
                            TabKind::File => "File",
                            TabKind::Browser => "Browser",
                            TabKind::Other => "",
                        };
                        let on = i == open.at;
                        let (slot, r) = ui.allocate_exact_size(vec2(width, 28.), Sense::hover());
                        r.widget_info(|| {
                            WidgetInfo::selected(Role::ListBoxOption, true, on, &name)
                        });
                        let painter = ui.painter();
                        if on {
                            crate::motion::Selection::row(
                                ui,
                                egui::Id::unique(key),
                                slot,
                                draw.theme.var("--select"),
                                6,
                                Some(draw.theme.accent),
                            );
                        }
                        let (icon, hue) = mark(shows);
                        draw.pictures.icon(
                            ui,
                            icon,
                            Rect::from_center_size(
                                slot.left_center() + vec2(14.5, 0.),
                                vec2(13., 13.),
                            ),
                            draw.theme.var(hue),
                        );
                        let badge = painter.text(
                            slot.right_center() - vec2(8., 0.),
                            Align2::RIGHT_CENTER,
                            kind,
                            FontId::proportional(11.),
                            quiet,
                        );
                        let ink = draw.theme.var(if on { "--text" } else { "--text-2" });
                        let label = theme::line(
                            painter,
                            &name,
                            FontId::proportional(13.),
                            ink,
                            badge.left() - slot.left() - 37.,
                        );
                        painter.galley(
                            slot.left_center() + vec2(29., -label.size().y / 2.),
                            label,
                            ink,
                        );
                    }
                });
        });
    area.response
        .widget_info(|| WidgetInfo::labeled(Role::ListBox, true, "Switch tabs"));
}

#[test]
fn switcher_reserves_its_title_and_shows_whole_tabs() {
    assert_eq!(capacity(1080.), 10);
    assert_eq!(capacity(300.), 5);
}
