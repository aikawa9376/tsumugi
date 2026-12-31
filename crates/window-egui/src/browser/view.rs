//! A page under its toolbar, and what lies over it.
use super::{Pool, chromium::Link, notes, toolbar};
use crate::{
    forms::parts::{self, Weight},
    sidebar::Draw,
    theme::Theme,
};
use eframe::egui::{self, Align2, Area, Key, Order, Rect, TextEdit, Ui, vec2};
use std::sync::mpsc;
use tsumugi_cef::{Ask, PageId, Reply, Surface};
use tsumugi_core::{
    content::{BrowserId, WindowId},
    msg::Msg,
};
use tsumugi_window_shared::browser::{reach, viewport};

pub(super) fn sheet(
    pool: &mut Pool,
    ui: &mut Ui,
    window: WindowId,
    id: BrowserId,
    draw: &mut Draw<'_>,
) {
    toolbar::show(pool, ui, window, id, draw);
    notes::banner(pool, id, ui, draw);
    notes::tray(pool, window, id, ui, draw);
    notes::take_in(pool, id, draw, ui.ctx());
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
    let away_host = sheet.environment.as_ref().and_then(|env| {
        let status = draw.state.remote_status(env);
        let url = if sheet.home.is_empty() {
            &sheet.page.address
        } else {
            &sheet.home
        };
        match reach::route(status.as_ref(), url) {
            reach::Route::Through {
                host,
                connected: false,
            } => Some(host),
            _ => None,
        }
    });
    if let Some(host) = away_host {
        if sheet.page.name != 0 {
            sheet.page.show(link, false);
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "This page loads through {host}, which isn't connected right now. It loads again when the connection returns."
                    ))
                    .color(draw.theme.var("--text-2")),
                );
            });
        });
        ui.advance_cursor_after_rect(room);
        return;
    }
    if sheet.page.name == 0 {
        return;
    }
    if sheet.feedback.drawing.is_some() {
        // The still stands in for the page, which need not be drawn.
        sheet.page.show(link, false);
        notes::drawing(pool, id, ui, rect, draw);
        ui.advance_cursor_after_rect(room);
        return;
    }
    sheet.page.blocked = sheet.feedback.covers();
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
    over(ui.ctx(), draw.theme, &mut sheet.page, rect, link);
    notes::card(pool, id, ui, rect, draw);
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
                over(ctx, draw.theme, page, rect, &link);
            });
        if !open {
            link.ask(&Ask::Close { page: page.name });
        }
    }
    pool.popups = popups;
    pool.link = Some(link);
}

/// The menu and the dialog of a page.
fn over(ctx: &egui::Context, theme: &Theme, page: &mut super::Page, rect: Rect, link: &Link) {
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
    parts::modal(theme, ("page-dialog", page.name)).show(ctx, |ui| {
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
            if parts::button(ui, theme, Weight::Primary, "OK", true) || enter {
                answer = Some(true);
            }
            if !dialog.alert && parts::button(ui, theme, Weight::Plain, "Cancel", true) || escape {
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

/// Files chosen for the page that asked, under the number of its question.
pub type Chosen = (PageId, u64, Vec<String>);

/// Asks the desktop for the files a page wants.
pub(super) fn choose(to: &mpsc::Sender<Chosen>, page: PageId, ask: Surface, ctx: &egui::Context) {
    let Surface::Files {
        id,
        title,
        default,
        folder,
        save,
        multiple,
        filters,
    } = ask
    else {
        return;
    };
    let (to, ctx) = (to.clone(), ctx.clone());
    std::thread::spawn(move || {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        let name = std::path::Path::new(&default);
        if let Some(name) = name.file_name() {
            dialog = dialog.set_file_name(name.to_string_lossy());
        }
        let endings = endings(&filters);
        if !endings.is_empty() && !folder {
            dialog = dialog.add_filter(filters.join(", "), &endings);
        }
        let one = |path: Option<std::path::PathBuf>| path.into_iter().collect();
        let paths: Vec<_> = if save {
            one(dialog.save_file())
        } else if folder {
            one(dialog.pick_folder())
        } else if multiple {
            dialog.pick_files().unwrap_or_default()
        } else {
            one(dialog.pick_file())
        };
        let paths = paths.iter().map(|p| p.to_string_lossy().into_owned());
        let _ = to.send((page, id, paths.collect()));
        ctx.request_repaint();
    });
}

/// The endings of names `filters` takes; none when one is a type, which says
/// nothing of names.
fn endings(filters: &[String]) -> Vec<&str> {
    let ending = |f: &'_ String| -> Option<usize> { f.rfind('.').filter(|_| !f.contains('/')) };
    let all: Option<Vec<&str>> = filters
        .iter()
        .map(|f| ending(f).map(|dot| &f[dot + 1..]))
        .collect();
    all.unwrap_or_default()
}

#[test]
fn only_endings_narrow_the_files_offered() {
    let list = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    assert_eq!(endings(&list(&[".pdf", "*.txt"])), ["pdf", "txt"]);
    assert!(endings(&list(&[".pdf", "image/*"])).is_empty());
}
