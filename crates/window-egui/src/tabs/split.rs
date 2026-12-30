use crate::{pane_router::Router, sidebar::Draw};
use eframe::egui::{self, CursorIcon, Rect, Sense, UiBuilder, pos2, vec2};
use tsumugi_core::{
    content::{self, Axis, DropAt},
    msg::Msg,
};

fn bounds(area: Rect, r: content::Rect) -> Rect {
    Rect::from_min_size(
        area.min + vec2(area.width() * r.left as f32, area.height() * r.top as f32),
        vec2(
            area.width() * r.width as f32,
            area.height() * r.height as f32,
        ),
    )
}

pub(super) fn show(
    ui: &mut egui::Ui,
    draw: &mut Draw<'_>,
    router: &mut Router,
    over: &mut Option<DropAt>,
) {
    let view = &draw.state.view;
    let windows = &view.content.windows;
    let Some(tab) = windows.current() else {
        crate::chrome::empty::show(ui, draw);
        return;
    };
    let area = ui.available_rect_before_wrap();
    let pointer = ui.input(|i| i.pointer.interact_pos());
    for (id, r) in tab.rects() {
        let rect = bounds(area, r).shrink(3.);
        if !rect.is_positive() {
            continue;
        }
        let Some(thing) = windows.shows(id) else {
            continue;
        };
        if let Some(p) = pointer.filter(|p| rect.contains(*p)) {
            let x = (p.x - rect.left()) / rect.width();
            let y = (p.y - rect.top()) / rect.height();
            *over = content::side_at(x.into(), y.into()).map(|side| DropAt::Side(id, side));
        }
        // At the press, so that what the pane itself makes of it comes after.
        let pane = ui.interact(rect, ui.make_persistent_id(("focus", id)), Sense::click());
        if pane.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
            draw.out.push(Msg::WindowFocus(id));
        }
        if tab.rects().len() > 1 && id == tab.focused().id {
            ui.painter()
                .line_segment([rect.left_top(), rect.right_top()], (1., draw.theme.accent));
        }
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt(("pane", id))
                .max_rect(rect.shrink(4.)),
        );
        child.shrink_clip_rect(rect);
        router.draw(&mut child, id, thing, draw);
    }
    for (index, border) in tab.borders().into_iter().enumerate() {
        let r = bounds(area, border.within);
        let row = border.axis == Axis::Row;
        let (center, size, cursor, px) = if row {
            (
                pos2(r.left() + r.width() * border.at as f32, r.center().y),
                vec2(6., r.height()),
                CursorIcon::ResizeHorizontal,
                r.width(),
            )
        } else {
            (
                pos2(r.center().x, r.top() + r.height() * border.at as f32),
                vec2(r.width(), 6.),
                CursorIcon::ResizeVertical,
                r.height(),
            )
        };
        let rect = Rect::from_center_size(center, size);
        let response = ui
            .interact(
                rect,
                ui.make_persistent_id(("border", index)),
                Sense::drag(),
            )
            .on_hover_and_drag_cursor(cursor);
        ui.painter().rect_filled(
            rect,
            0.,
            if response.hovered() {
                draw.theme.accent
            } else {
                draw.theme.quiet.gamma_multiply(0.15)
            },
        );
        if response.drag_started()
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
        {
            let from = if row { p.x } else { p.y };
            draw.out.push(Msg::WindowDragStart {
                border,
                from: from.into(),
                px: px.into(),
            });
        }
        if response.dragged()
            && let Some(p) = pointer
        {
            draw.out.push(Msg::WindowDragMove(if row {
                p.x.into()
            } else {
                p.y.into()
            }));
        }
        if response.drag_stopped() {
            draw.out.push(Msg::WindowDragEnd);
        }
    }
}
