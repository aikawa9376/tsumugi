//! Single-line controls shared by the issue list and the tree.
use crate::{
    forms::parts,
    theme::{self, Theme},
    tokens::{height, issues, space},
};
use eframe::egui::{
    self, Color32, Rect, Sense, Ui, pos2,
    scroll_area::{ScrollBarVisibility, ScrollSource},
    vec2,
};

pub(crate) struct SelectionBar {
    pub all: bool,
    pub clear: bool,
    pub actions: egui::Response,
}

fn row(ui: &mut Ui, rect: Rect) -> Ui {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child
}

pub(super) fn scroll(
    ui: &mut Ui,
    rect: Rect,
    id: &'static str,
    theme: &Theme,
    sidebar: bool,
    add: impl FnOnce(&mut Ui),
) {
    let mut strip = row(ui, rect);
    strip.style_mut().always_scroll_the_only_direction = sidebar;
    let out = egui::ScrollArea::horizontal()
        .id_salt(id)
        .min_scrolled_width(0.)
        .auto_shrink([false, false])
        .scroll_source(ScrollSource::MOUSE_WHEEL)
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
        .animated(false)
        .show(&mut strip, add);
    let ground = theme.var(if sidebar { "--panel" } else { "--raised" });
    let width = space::XL.min(rect.width() / 2.);
    for (x, dx, more) in [
        (rect.left(), width, out.state.clamped_offset().x > 0.),
        (
            rect.right(),
            -width,
            out.state.clamped_offset().x + out.inner_rect.width() < out.content_size.x,
        ),
    ] {
        if more {
            let mut mesh = egui::Mesh::default();
            for (x, color) in [(x, ground), (x + dx, Color32::TRANSPARENT)] {
                mesh.colored_vertex(pos2(x, rect.top()), color);
                mesh.colored_vertex(pos2(x, rect.bottom()), color);
            }
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(2, 1, 3);
            strip.painter().add(mesh);
        }
    }
}

pub(crate) fn selection(
    ui: &mut Ui,
    theme: &Theme,
    count: usize,
    selectable: bool,
    sidebar: bool,
) -> SelectionBar {
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), height::SELECTION),
        Sense::hover(),
    );
    let name = format!("{count} selected");
    let ink = theme.var("--text");
    let layout = |s| {
        ui.painter()
            .layout_no_wrap(s, theme::bold(issues::BUTTON_FONT), ink)
    };
    let mut text = layout(name.clone());
    let action_width = parts::band_width(ui, "Actions…");
    let middle = parts::band_width(ui, "Select all") + space::XS + parts::band_width(ui, "Clear");
    if text.size().x + action_width + middle + 2. * space::BASE > rect.width() {
        text = layout(count.to_string());
    }
    let label = Rect::from_center_size(
        pos2(rect.left() + text.size().x / 2., rect.center().y),
        text.size(),
    );
    let response = ui.interact(label, ui.scope_id().with("selection-count"), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &name));
    ui.painter().galley(label.min, text, ink);
    let mut end = rect;
    end.min.x = rect.right() - action_width;
    let mut center = rect;
    center.min.x = label.right() + space::BASE;
    center.max.x = (end.left() - space::BASE).max(center.min.x);
    let (mut all, mut clear) = (false, false);
    scroll(ui, center, "issue-selection", theme, sidebar, |ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        all = parts::band_button(ui, theme, "Select all", selectable, true, "Select all (*)")
            .clicked();
        clear = parts::band_button(ui, theme, "Clear", count > 0, true, "Clear (Esc)").clicked();
    });
    let actions = parts::band_button(
        &mut row(ui, end),
        theme,
        "Actions…",
        count > 0,
        false,
        "Actions (F2)",
    );
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        (1., theme.var("--divider")),
    );
    SelectionBar {
        all,
        clear,
        actions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_selection_bars_keep_the_action_at_the_right_without_moving_rows() {
        let ctx = egui::Context::default();
        let theme = Theme::apply(&ctx, &tsumugi_term::Palette::default());
        let mut drawn = ctx.run_ui(Default::default(), |ui| {
            for width in [120, 208, 276, 600] {
                ui.push_id(width, |ui| {
                    ui.set_width(width as f32);
                    ui.spacing_mut().item_spacing.y = 0.;
                    let before = ui.available_rect_before_wrap();
                    let bar = selection(ui, &theme, 123, true, true);
                    let target = bar.actions.rect;
                    assert!((target.right() - before.right()).abs() < 1.);
                    assert!(target.left() >= before.left());
                    assert_eq!(target.height(), 30.);
                    assert_eq!(ui.available_rect_before_wrap().top() - before.top(), 30.);
                });
            }
        });
        drawn.textures_delta.clear();
    }
}
