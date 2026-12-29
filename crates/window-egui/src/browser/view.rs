//! A page under its toolbar, and what lies over it.
use super::{Pool, chromium::Link, keys, toolbar};
use crate::{client::State, sidebar::Draw};
use eframe::egui::{self, Align2, Area, Key, Order, Rect, TextEdit, Ui, vec2};
use tsumugi_cef::{Ask, Input, PageId, Reply, Surface};
use tsumugi_core::{
    content::{BrowserId, WindowId},
    msg::Msg,
};
use tsumugi_window_shared::browser::viewport;

pub(super) fn sheet(
    pool: &mut Pool,
    ui: &mut Ui,
    window: WindowId,
    id: BrowserId,
    draw: &mut Draw<'_>,
) {
    toolbar::show(pool, ui, window, id, draw);
    let room = ui.available_rect_before_wrap();
    ui.painter()
        .rect_filled(room, 0., draw.theme.var("--ground"));
    let fits = viewport::chosen(id).and_then(viewport::preset);
    let [x, y, w, h] = viewport::fit(
        [room.min.x, room.min.y, room.width(), room.height()].map(f64::from),
        fits,
    )
    .map(|n| n as f32);
    let rect = Rect::from_min_size(egui::pos2(x.round(), y.round()), vec2(w, h));
    let (Some(link), Some(sheet)) = (&pool.link, pool.sheets.get_mut(&id)) else {
        return;
    };
    if sheet.page.name == 0 {
        return;
    }
    if sheet.page.draw(ui, rect, link) {
        // A press takes the keys from whichever field had them.
        if let Some(field) = ui.memory(egui::Memory::focused) {
            ui.memory_mut(|m| m.surrender_focus(field));
        }
        pool.keys = Some(sheet.page.name);
        draw.out.push(Msg::WindowFocus(window));
        draw.out
            .push(Msg::Focus(tsumugi_core::content::Area::Console));
    }
    over(ui.ctx(), &mut sheet.page, rect, link);
    ui.advance_cursor_after_rect(room);
}

/// The windows scripts opened, over the tab of the page that opened each.
pub(super) fn popups(pool: &mut Pool, ctx: &egui::Context, draw: &mut Draw<'_>) {
    let Some(link) = pool.link.take() else {
        return;
    };
    let mut popups = std::mem::take(&mut pool.popups);
    for popup in &mut popups {
        let owner = pool.sheets.values().find(|s| s.page.name == popup.owner);
        if !owner.is_some_and(|sheet| sheet.seen) {
            popup.page.show(&link, false);
            continue;
        }
        let page = &mut popup.page;
        let mut open = true;
        let screen = ctx.content_rect();
        let size = page.size.map(|n| n as f32 / page.scale.max(1) as f32);
        let size = vec2(size[0], size[1]).min(screen.size() - vec2(60., 100.));
        egui::Window::new(toolbar::popup_title(&page.address, draw.theme))
            .id(egui::Id::unique(("page-popup", page.name)))
            .open(&mut open)
            .collapsible(false)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .default_size(size)
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                if page.draw(ui, rect, &link) {
                    pool.keys = Some(page.name);
                }
                ui.advance_cursor_after_rect(rect);
                over(ctx, page, rect, &link);
            });
        if !open {
            link.ask(&Ask::Close { page: page.name });
        }
    }
    pool.popups = popups;
    pool.link = Some(link);
}

/// The menu and the dialog of a page.
fn over(ctx: &egui::Context, page: &mut super::Page, rect: Rect, link: &Link) {
    if let Some(menu) = &page.menu {
        let mut chosen = None;
        let at = rect.min + vec2(menu.at[0] as f32, menu.at[1] as f32);
        let shown = Area::new(egui::Id::unique(("page-menu", page.name)))
            .order(Order::Foreground)
            .fixed_pos(at)
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(180.);
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                        for (command, text, enabled) in &menu.items {
                            if text.is_empty() {
                                ui.separator();
                                continue;
                            }
                            // Chromium only knows its private clipboard.
                            let on = *enabled || matches!(command, 114 | 115);
                            let item = egui::Button::new(text.replace('&', "")).frame(false);
                            if ui.add_enabled(on, item).clicked() {
                                chosen = Some(Some(*command));
                            }
                        }
                    });
                });
            });
        if shown.response.clicked_elsewhere() || ctx.input(|i| i.key_pressed(Key::Escape)) {
            chosen = chosen.or(Some(None));
        }
        if let Some(command) = chosen {
            let id = menu.id;
            page.menu = None;
            page.reply(link, id, Reply::Command(command));
        }
    }
    let Some(dialog) = &mut page.dialog else {
        return;
    };
    let mut answer = None;
    egui::Modal::new(egui::Id::unique(("page-dialog", page.name))).show(ctx, |ui| {
        ui.set_width(380.);
        ui.weak(&dialog.origin);
        ui.label(&dialog.message);
        if let Some(text) = &mut dialog.text {
            ui.add(TextEdit::singleline(text).desired_width(f32::INFINITY))
                .request_focus();
        }
        ui.add_space(8.);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (enter, escape) =
                ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
            if ui.button("OK").clicked() || enter {
                answer = Some(true);
            }
            if !dialog.alert && ui.button("Cancel").clicked() || escape {
                answer = Some(false);
            }
        });
    });
    if let Some(yes) = answer {
        let text = yes.then(|| dialog.text.take().unwrap_or_default());
        let id = dialog.id;
        page.dialog = None;
        page.reply(link, id, Reply::Text(text));
    }
}

/// Asks the desktop for the files a page wants.
pub fn choose(
    state: &State,
    link: &Link,
    page: PageId,
    id: u64,
    event: Surface,
    ctx: &egui::Context,
) {
    // The page goes on without a file until this window can choose one.
    let _ = (state, event, ctx, keys::CTRL);
    link.ask(&Ask::Input {
        page,
        event: Input::Reply {
            id,
            reply: Reply::Files(Vec::new()),
        },
    });
}
