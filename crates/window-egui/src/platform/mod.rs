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

use egui::{Event, Key};
use tsumugi_core::settings::OptionAsAlt;

pub fn as_alt(setting: OptionAsAlt, side: Option<Key>) -> bool {
    match setting {
        OptionAsAlt::Both => true,
        OptionAsAlt::Left => side == Some(Key::AltLeft),
        OptionAsAlt::Right => side == Some(Key::AltRight),
        OptionAsAlt::None => false,
    }
}

pub fn option(events: &mut Vec<Event>, setting: OptionAsAlt, grid: bool) {
    thread_local! { static SIDE: std::cell::Cell<Option<Key>> = const { std::cell::Cell::new(None) }; }
    let mut skip_text = false;
    events.retain_mut(|event| {
        if std::mem::take(&mut skip_text) && matches!(event, Event::Text(_)) {
            return false;
        }
        match event {
            Event::WindowFocused(false) => SIDE.set(None),
            Event::Key {
                key,
                physical_key,
                pressed,
                modifiers,
                ..
            } => {
                let code = physical_key.unwrap_or(*key);
                if matches!(code, Key::AltLeft | Key::AltRight) {
                    if *pressed {
                        SIDE.set(Some(code));
                    } else if SIDE.get() == Some(code) {
                        SIDE.set(None);
                    }
                    return false;
                }
                if grid && modifiers.alt {
                    modifiers.alt = as_alt(setting, SIDE.get());
                    if modifiers.alt && *pressed {
                        // The following text contains the character composed with Option.
                        *key = code;
                        skip_text = true;
                    }
                }
            }
            _ => {}
        }
        true
    });
}

pub fn open_command(args: &[std::ffi::OsString]) -> Option<std::process::Command> {
    let mut command = std::process::Command::new("/usr/bin/open");
    command.args(args);
    Some(command)
}

pub enum Clip {
    Text(String),
    Image { mime: String, bytes: Vec<u8> },
}

pub fn read_clipboard() -> Result<Option<Clip>, arboard::Error> {
    let mut clipboard = arboard::Clipboard::new()?;
    if let Ok(text) = clipboard.get_text()
        && !text.is_empty()
    {
        return Ok(Some(Clip::Text(text)));
    }
    let pixels = clipboard.get_image()?;
    let mut png = std::io::Cursor::new(Vec::new());
    if image::write_buffer_with_format(
        &mut png,
        &pixels.bytes,
        pixels.width as u32,
        pixels.height as u32,
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .is_err()
    {
        return Ok(None);
    }
    Ok(Some(Clip::Image {
        mime: "image/png".into(),
        bytes: png.into_inner(),
    }))
}

pub const DIALOG: &str = "File dialogs are unavailable in the macOS egui preview.";
