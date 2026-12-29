use std::cell::RefCell;

use eframe::egui;
use muda::accelerator::Accelerator;
use muda::{AboutMetadata, Icon as MenuIcon, IconMenuItem, Menu, PredefinedMenuItem, Submenu};
use tsumugi_core::{actions::Action, keymap::Keymap, msg::Msg};
use tsumugi_window_shared::menu_bar::*;
thread_local! {
    /// The entries that run actions, to show the keys in force on.
    static ITEMS: RefCell<Vec<(Action, IconMenuItem)>> = const { RefCell::new(Vec::new()) };
static ACTIVE: RefCell<Option<(Menu,Keymap,std::sync::mpsc::Receiver<Action>)>> = const { RefCell::new(None) };
}
pub fn menu(ctx: &egui::Context, state: &mut crate::client::State) {
    ACTIVE.with_borrow_mut(|active| {
        let keys = &state.view.chrome.keymap;
        let (_, current, rx) = active.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ctx.clone();
            muda::MenuEvent::set_event_handler(Some(move |event: muda::MenuEvent| {
                if let Some(action) = action_of(&event.id.0) {
                    let _ = tx.send(action);
                    ctx.request_repaint();
                }
            }));
            let bar = build();
            bar.init_for_nsapp();
            show_shortcuts(keys);
            (bar, keys.clone(), rx)
        });
        if current != keys {
            show_shortcuts(keys);
            current.clone_from(keys);
        }
        for action in rx.try_iter() {
            state.dispatch(Msg::Perform {
                action,
                key: None,
                probe: Box::default(),
            });
        }
    });
}
/// The menu bar, its entries showing no keys until [`show_shortcuts`].
pub fn build() -> Menu {
    let bar = Menu::new();
    let mut items = Vec::new();
    for section in sections() {
        let menu = Submenu::new(section.title, true);
        for entry in section.entries {
            let _ = match entry {
                Entry::Action(action) => {
                    let item = IconMenuItem::with_id(
                        action.to_string(),
                        label(&action),
                        true,
                        icon(&action),
                        None,
                    );
                    let appended = menu.append(&item);
                    items.push((action, item));
                    appended
                }
                Entry::System(s) => menu.append(&system(s)),
                Entry::Separator => menu.append(&PredefinedMenuItem::separator()),
            };
        }

        if section.title == "Window" {
            menu.set_as_windows_menu_for_nsapp();
        }

        if section.title == "Help" {
            menu.set_as_help_menu_for_nsapp();
        }
        let _ = bar.append(&menu);
    }
    ITEMS.with(|i| *i.borrow_mut() = items);
    as_templates(&bar);
    bar
}
/// The icon an entry running `action` shows.
pub fn icon(action: &Action) -> Option<MenuIcon> {
    let icon = action.icon()?;
    MenuIcon::from_rgba(rgba(icon, ICON_PX)?, ICON_PX, ICON_PX).ok()
}

/// Mark every entry's icon a template image, which macOS draws in the menu's
/// text colour, light or dark and highlighted; muda leaves them as drawn,
/// black on a dark menu.

fn as_templates(bar: &Menu) {
    use muda::ContextMenu;
    use objc2_app_kit::NSMenu;

    fn mark(menu: &NSMenu) {
        for item in menu.itemArray() {
            if let Some(image) = item.image() {
                image.setTemplate(true);
            }
            if let Some(sub) = item.submenu() {
                mark(&sub);
            }
        }
    }
    // SAFETY: muda hands out the bar's NSMenu, alive as long as `bar`.
    let menu = unsafe { &*(bar.ns_menu() as *const NSMenu) };
    mark(menu);
}

fn system(s: System) -> PredefinedMenuItem {
    match s {
        System::About => PredefinedMenuItem::about(
            None,
            Some(AboutMetadata {
                name: Some("Tsumugi".into()),
                version: Some(env!("CARGO_PKG_VERSION").into()),
                ..Default::default()
            }),
        ),
        System::Services => PredefinedMenuItem::services(None),
        System::Hide => PredefinedMenuItem::hide(None),
        System::HideOthers => PredefinedMenuItem::hide_others(None),
        System::ShowAll => PredefinedMenuItem::show_all(None),
        System::Quit => PredefinedMenuItem::quit(None),
        System::Undo => PredefinedMenuItem::undo(None),
        System::Redo => PredefinedMenuItem::redo(None),
        System::Cut => PredefinedMenuItem::cut(None),
        System::Copy => PredefinedMenuItem::copy(None),
        System::Paste => PredefinedMenuItem::paste(None),
        System::SelectAll => PredefinedMenuItem::select_all(None),
        System::FullScreen => PredefinedMenuItem::fullscreen(None),
        System::Minimize => PredefinedMenuItem::minimize(None),
        System::Zoom => PredefinedMenuItem::maximize(None),
        System::BringAllToFront => PredefinedMenuItem::bring_all_to_front(None),
    }
}

/// Show on each entry the key [`shortcut`] gives it in `keymap`.
pub fn show_shortcuts(keymap: &Keymap) {
    ITEMS.with(|items| {
        for (action, item) in items.borrow().iter() {
            let accel = shortcut::<Accelerator>(keymap, action)
                .as_ref()
                .and_then(accelerator::<Accelerator>);
            let _ = item.set_accelerator(accel);
        }
    });
}
