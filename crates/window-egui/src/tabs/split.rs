use crate::tokens::{height, space};
use crate::{pane_router::Router, sidebar::Draw};
use eframe::egui::{self, CursorIcon, Rect, Sense, UiBuilder, pos2, vec2};
use tsumugi_core::{
    actions::Action,
    content::{self, Axis, DropAt},
    icons::Icon,
    keymap::Context,
    msg::Msg,
    overlay::rename::{Place, Target},
};

fn split_rect(rect: Rect) -> (Rect, Rect) {
    let y = (rect.top() + height::WIN_BAR).min(rect.bottom());
    (rect.with_max_y(y), rect.with_min_y(y))
}

fn bar_parts(bar: Rect) -> (Rect, Rect, Rect) {
    let close = Rect::from_center_size(
        bar.right_center() - vec2(space::XL, 0.),
        vec2(space::XXL, space::XXL),
    );
    let zoom = close.translate(vec2(-space::XXL, 0.));
    (
        bar.with_max_x(zoom.left().max(bar.left())),
        zoom.intersect(bar),
        close.intersect(bar),
    )
}

pub(super) fn bounds(area: Rect, r: content::Rect) -> Rect {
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
        let body = crate::conversation::scratch_prompt(ui, draw);
        if body.is_positive() {
            let mut page = ui.new_child(UiBuilder::new().id_salt("empty-page").max_rect(body));
            page.shrink_clip_rect(body);
            crate::chrome::empty::show(&mut page, draw);
        }
        return;
    };
    let area = ui.available_rect_before_wrap();
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let panes = tab.rects();
    let split = tab.zoomed() || panes.len() > 1;
    let targets = draw.state.terminals.broadcast_targets(view);
    for &(id, r) in &panes {
        let Some(thing) = windows.shows(id) else {
            continue;
        };
        let broadcasting = targets.contains(&thing);
        let docked = content::shows_prompt(Some(thing));
        let mut rect = bounds(area, r);
        if !docked {
            rect = rect.shrink(space::MD * 0.5);
        }
        if !rect.is_positive() {
            continue;
        }
        if let Some(p) = pointer.filter(|p| rect.contains(*p)) {
            let x = (p.x - rect.left()) / rect.width();
            let y = (p.y - rect.top()) / rect.height();
            *over = content::side_at(x.into(), y.into()).map(|side| DropAt::Side(id, side));
        }
        // At the press, so that what the pane itself makes of it comes after.
        if id == tab.focused().id {
            draw.state.focus_frame.split(rect);
        }
        let pane = ui.interact(rect, ui.make_persistent_id(("focus", id)), Sense::click());
        if pane.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
            draw.out.push(Msg::WindowFocus(id));
        }
        let body = if split {
            let (bar, body) = split_rect(rect);
            let paint = ui.painter_at(bar);
            let theme = draw.theme;
            paint.rect_filled(
                bar,
                0.,
                theme.var(if broadcasting {
                    "--fail-tint"
                } else {
                    "--panel"
                }),
            );
            let title = crate::pane_router::title(view, thing);
            let (heading, zoom, close) = bar_parts(bar);
            let handle = ui.interact(
                heading,
                ui.make_persistent_id(("move split", id)),
                Sense::click_and_drag(),
            );
            crate::a11y::button_for(&handle, "Focus or drag split", &title);
            let rename = Target::pane(thing);
            let start_rename = |id| Msg::RenameStart {
                environment: thing.environment().clone(),
                id,
                place: Place::Pane,
            };
            if handle.double_clicked()
                && let Some(target) = rename.clone()
            {
                draw.out.push(Msg::WindowFocus(id));
                draw.out.push(start_rename(target));
            } else if handle.clicked() {
                draw.out.push(Msg::WindowFocus(id));
            }
            if handle.drag_started()
                && let Some(start) = ui.input(|i| i.pointer.press_origin())
            {
                draw.out.push(Msg::WindowMoveStart {
                    window: id,
                    tab: None,
                    x: start.x.into(),
                    y: start.y.into(),
                });
            }
            let (label, icon) = if tab.zoomed() {
                ("Restore splits", Icon::Minimize)
            } else {
                ("Zoom pane", Icon::Maximize)
            };
            let toggle = Action::WindowZoomToggle;
            let zoom_button = ui.interact(
                zoom,
                ui.make_persistent_id(("zoom split", id)),
                Sense::click(),
            );
            crate::a11y::button_for(&zoom_button, label, &title);
            if zoom_button.hovered() {
                paint.rect_filled(zoom, crate::tokens::radius::SM, theme.var("--raised"));
            }
            if zoom.width() >= space::XL {
                draw.pictures.icon(
                    ui,
                    icon,
                    Rect::from_center_size(zoom.center(), vec2(space::XL, space::XL)),
                    theme.var("--text-2"),
                );
            }
            let mut requested = zoom_button.clicked().then_some(toggle.clone());
            zoom_button.on_hover_text(label);
            handle.context_menu(|ui| {
                if let Some(target) = rename.clone()
                    && ui.button("Rename pane…").clicked()
                {
                    draw.out.push(Msg::WindowFocus(id));
                    draw.out.push(start_rename(target));
                    ui.close();
                }
                for (action, text) in [
                    (toggle, label),
                    (Action::ShellVsplit, "Split shell right"),
                    (Action::ShellSplit, "Split shell below"),
                    (Action::ConsoleBroadcastToggle, "Broadcast input"),
                ] {
                    let mut item = egui::Button::new(text);
                    if let Some(keys) = view.chrome.keymap.keys_for(Context::Global, &action) {
                        item = item.shortcut_text(keys);
                    }
                    if ui.add(item).clicked() {
                        requested = Some(action);
                        ui.close();
                    }
                }
            });
            if let Some(action) = requested {
                draw.out.push(Msg::WindowFocus(id));
                if action == Action::ConsoleBroadcastToggle {
                    draw.out.push(Msg::Perform {
                        action,
                        key: None,
                        probe: Box::default(),
                    });
                } else {
                    draw.out.push(Msg::Window(action));
                }
            }
            let button = ui.interact(
                close,
                ui.make_persistent_id(("close split", id)),
                Sense::click(),
            );
            crate::a11y::button_for(&button, "Close split", &title);
            if button.hovered() {
                paint.rect_filled(close, crate::tokens::radius::SM, theme.var("--raised"));
            }
            paint.text(
                close.center(),
                egui::Align2::CENTER_CENTER,
                "×",
                egui::FontId::proportional(space::XL),
                theme.var("--text-2"),
            );
            if button.clicked() {
                draw.out.push(Msg::WindowFocus(id));
                draw.out.push(Msg::Window(Action::WindowQuit));
            }
            let mut start = bar.left_center() + vec2(space::BASE, 0.);
            if broadcasting {
                let badge = paint.with_clip_rect(heading).text(
                    start,
                    egui::Align2::LEFT_CENTER,
                    "BROADCAST",
                    egui::FontId::new(11., egui::FontFamily::Name("Bold Code".into())),
                    theme.var("--fail"),
                );
                start.x = badge.right() + space::BASE;
            }
            if let Some(status) = crate::pane_router::status(view, thing)
                && let Some(icon) = status.icon
                && heading.right() - start.x >= space::XXL
            {
                let center = start + vec2(space::BASE, 0.);
                let ink = theme.tone(status.tone);
                if status.tone == tsumugi_core::standing::Tone::Working {
                    crate::sidebar::working_dot(ui, center, ink);
                } else {
                    draw.pictures.icon(
                        ui,
                        icon,
                        Rect::from_center_size(center, vec2(space::XL, space::XL)),
                        ink,
                    );
                }
                start.x += space::XL + space::MD;
            }
            if let Some(edit) = &view.overlays.rename
                && let Some(target) = rename
                && edit.is_for(thing.environment(), &target, Place::Pane)
            {
                // As tall as a name's field in the sidebar; its text has no other place in a
                // taller one than the top.
                let field = Rect::from_min_max(
                    pos2(start.x - 4., heading.center().y - 11.),
                    pos2(heading.right(), heading.center().y + 11.),
                );
                crate::sidebar::filter::rename(ui, field, edit, draw.out);
            } else {
                draw.pictures.emoji.line(
                    &paint.with_clip_rect(heading),
                    start,
                    &title,
                    crate::theme::bold(13.),
                    theme.var("--text"),
                    (heading.right() - start.x).max(0.),
                );
            }
            body
        } else {
            rect
        };
        let content = if docked { body } else { body.shrink(space::SM) };
        if !content.is_positive() {
            continue;
        }
        let mut child = ui.new_child(UiBuilder::new().id_salt(("pane", id)).max_rect(content));
        child.shrink_clip_rect(body);
        router.draw(&mut child, id, thing, draw);
        if broadcasting {
            ui.painter().rect_stroke(
                rect,
                0.,
                egui::Stroke::new(1.5, draw.theme.var("--fail")),
                egui::StrokeKind::Inside,
            );
        } else if split && id == tab.focused().id {
            crate::shell::focus_line(ui, rect, draw.theme);
        }
    }
    if let Some(hints) = &view.overlays.pane_hints {
        super::pane_hints::paint(ui, area, &panes, hints, draw.theme);
    }
    draw.state.focus_frame.panes.set(panes);
    for (index, border) in tab.borders().into_iter().enumerate() {
        let r = bounds(area, border.within);
        let row = border.axis == Axis::Row;
        let (center, size, cursor, px) = if row {
            (
                pos2(r.left() + r.width() * border.at as f32, r.center().y),
                vec2(space::MD, r.height()),
                CursorIcon::ResizeHorizontal,
                r.width(),
            )
        } else {
            (
                pos2(r.center().x, r.top() + r.height() * border.at as f32),
                vec2(r.width(), space::MD),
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
        let active = response.hovered() || response.dragged();
        let segment = if row {
            [rect.center_top(), rect.center_bottom()]
        } else {
            [rect.left_center(), rect.right_center()]
        };
        ui.painter().line_segment(
            segment,
            if active {
                (space::XS, draw.theme.accent)
            } else {
                (1., draw.theme.var("--divider"))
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

#[test]
fn split_title_reserves_room_even_in_a_short_pane() {
    let rect = Rect::from_min_size(egui::Pos2::ZERO, vec2(80., 50.));
    let (bar, body) = split_rect(rect);
    assert_eq!(bar.height(), 32.);
    assert_eq!(bar.bottom(), body.top());
    assert_eq!(split_rect(bar).1.height(), 0.);
}

#[test]
fn split_zoom_and_close_leave_the_title_its_own_hit_area() {
    let bar = Rect::from_min_size(egui::Pos2::ZERO, vec2(110., height::WIN_BAR));
    let (title, zoom, close) = bar_parts(bar);
    assert!(title.is_positive());
    assert_eq!(zoom.size(), close.size());
    assert_eq!(title.right(), zoom.left());
    assert!(zoom.right() <= close.left());
    assert_eq!(close.center().y, bar.center().y);
}
