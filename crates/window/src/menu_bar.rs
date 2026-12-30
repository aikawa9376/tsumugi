//! The menu bar: every action a key can run that is not only a key, under the
//! menu a Mac app keeps it in, each showing the Command key bound to it.

use std::cell::RefCell;

use dioxus::desktop::muda::accelerator::Accelerator;
use dioxus::desktop::muda::{
    AboutMetadata, Icon as MenuIcon, IconMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu,
};

use crate::actions::Action;
use crate::keymap::{Chord, Context, Keymap, Step, menu_letters};
pub use tsumugi_window_shared::menu_bar::{
    Entry, FULL_SCREEN, ICON_PX, Section, System, action_of, label, sections,
};
pub fn shortcut(keymap: &Keymap, action: &Action) -> Option<Chord> {
    tsumugi_window_shared::menu_bar::shortcut::<Accelerator>(keymap, action)
}
pub fn accelerator(chord: &Chord) -> Option<Accelerator> {
    tsumugi_window_shared::menu_bar::accelerator(chord)
}
/// The keys the window leaves to the menu rather than taking itself, as it
/// names them: a letter for Command with it whatever else is held, which
/// macOS's own entries answer to, and each Command key the entries show.
/// Linux's entries answer none of the letters, which the window takes.
pub fn left_to_menu(keymap: &Keymap) -> Vec<String> {
    let full_screen = Chord::parse(FULL_SCREEN).expect("the full screen key reads");
    let bound = keymap.resolve(&Context::ALL, &[], &full_screen.key()) != Step::Nothing;
    let shortcuts = sections()
        .into_iter()
        .flat_map(|s| s.entries)
        .filter_map(|e| match e {
            Entry::Action(a) => shortcut(keymap, &a),
            _ => None,
        });
    menu_letters()
        .iter()
        .map(|k| k.to_string())
        .chain((!bound).then(|| full_screen.to_string()))
        .chain(shortcuts.map(|c| c.to_string()))
        .collect()
}

thread_local! {
    /// The entries that run actions, to show the keys in force on.
    static ITEMS: RefCell<Vec<(Action, IconMenuItem)>> = const { RefCell::new(Vec::new()) };
    // Keep the full menu available as a popup when Linux hides its native bar.
    static BAR: RefCell<Option<Menu>> = const { RefCell::new(None) };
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
        #[cfg(target_os = "macos")]
        if section.title == "Window" {
            menu.set_as_windows_menu_for_nsapp();
        }
        #[cfg(target_os = "macos")]
        if section.title == "Help" {
            menu.set_as_help_menu_for_nsapp();
        }
        let _ = bar.append(&menu);
    }
    // The menu dioxus would have drawn offers its developer tools in a debug
    // build; this one keeps them.
    if cfg!(debug_assertions) {
        let develop = Submenu::new("Develop", true);
        let _ = develop.append(&MenuItem::with_id(
            "dioxus-toggle-dev-tools",
            "Toggle Developer Tools",
            true,
            None,
        ));
        let _ = bar.append(&develop);
    }
    ITEMS.with(|i| *i.borrow_mut() = items);
    BAR.with(|stored| *stored.borrow_mut() = Some(bar.clone()));
    #[cfg(target_os = "macos")]
    as_templates(&bar);
    bar
}

/// The Linux header replaces the native bar; its full menu stays attached
/// so the same actions, shortcuts and system entries continue to work.
pub(crate) fn hide_native_bar() {
    #[cfg(target_os = "linux")]
    {
        use dioxus::desktop::tao::platform::unix::WindowExtUnix;
        use gtk::glib::object::ObjectExt;
        use gtk::prelude::{ContainerExt, WidgetExt};
        let desktop = dioxus::desktop::window();
        BAR.with(|stored| {
            if let Some(bar) = stored.borrow().as_ref() {
                let _ = bar.hide_for_gtk_window(desktop.gtk_window());
            }
        });
        // tao shows everything in the window when it shows the window, which
        // can come after this.
        for child in desktop
            .default_vbox()
            .into_iter()
            .flat_map(|b| b.children())
        {
            if child.is::<gtk::MenuBar>() {
                child.set_no_show_all(true);
            }
        }
    }
}

/// Open the retained application menu at the header's menu button.
pub(crate) fn popup() {
    #[cfg(target_os = "linux")]
    {
        use dioxus::desktop::muda::ContextMenu;
        use dioxus::desktop::tao::platform::unix::WindowExtUnix;
        let desktop = dioxus::desktop::window();
        let _input = dioxus::prelude::try_consume_context::<crate::input_context::Publisher>()
            .map(|publisher| publisher.suspend());
        BAR.with(|stored| {
            if let Some(bar) = stored.borrow().as_ref() {
                // Without a position Muda anchors to the screen's root window,
                // which has no popup parent under native Wayland.
                let scale = crate::scaling::current();
                let position =
                    dioxus::desktop::muda::dpi::LogicalPosition::new(12.0 * scale, 36.0 * scale);
                bar.show_context_menu_for_gtk_window(
                    desktop.gtk_window().as_ref(),
                    Some(position.into()),
                );
            }
        });
    }
}

/// The icon an entry running `action` shows.
pub fn icon(action: &Action) -> Option<MenuIcon> {
    let icon = action.icon()?;
    MenuIcon::from_rgba(crate::icons::rgba(icon, ICON_PX)?, ICON_PX, ICON_PX).ok()
}

/// Mark every entry's icon a template image, which macOS draws in the menu's
/// text colour, light or dark and highlighted; muda leaves them as drawn,
/// black on a dark menu.
#[cfg(target_os = "macos")]
fn as_templates(bar: &Menu) {
    use dioxus::desktop::muda::ContextMenu;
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
            let accel = shortcut(keymap, action).as_ref().and_then(accelerator);
            let _ = item.set_accelerator(accel);
        }
    });
}

#[cfg(test)]
mod tests {
    use dioxus::desktop::muda::accelerator::{Code, Modifiers};

    use super::*;
    use crate::actions::ACTIONS;
    use crate::keymap::MENU_KEYS;

    fn offered() -> Vec<Action> {
        sections()
            .into_iter()
            .flat_map(|s| s.entries)
            .filter_map(|e| match e {
                Entry::Action(a) => Some(a),
                _ => None,
            })
            .collect()
    }

    fn shown(keymap: &Keymap, action: Action) -> Option<String> {
        shortcut(keymap, &action).map(|c| c.to_string())
    }

    #[test]
    fn every_action_that_is_not_only_a_key_is_in_the_menu_bar_once() {
        let offered = offered();
        for spec in ACTIONS {
            let times = offered.iter().filter(|a| **a == spec.action).count();
            if spec.bar.is_none() {
                assert_eq!(times, 0, "{} is only a key", spec.name);
            } else {
                assert_eq!(times, 1, "{}", spec.name);
            }
        }
    }

    #[test]
    fn every_entry_of_the_menu_bar_is_called_what_the_table_of_actions_says() {
        for action in offered() {
            assert_eq!(Some(label(&action)), action.spec().bar, "{action}");
        }
        assert_eq!(label(&Action::SessionNew), "New Session");
        assert_eq!(label(&Action::ZoomReset), "Actual Size");
    }

    #[test]
    fn every_entry_that_runs_an_action_shows_its_icon() {
        for action in offered() {
            assert!(icon(&action).is_some(), "{action}");
        }
    }

    #[test]
    fn no_two_entries_of_the_menu_bar_share_an_icon() {
        let mut seen = std::collections::HashMap::new();
        for action in offered() {
            let icon = action.icon().unwrap();
            if let Some(other) = seen.insert(icon, action.clone()) {
                panic!("{action} and {other} both show {}", icon.name());
            }
        }
    }

    #[test]
    fn a_menu_entry_runs_the_action_it_names() {
        for action in offered() {
            assert_eq!(action_of(&action.to_string()), Some(action.clone()));
        }
        assert_eq!(action_of("dioxus-toggle-dev-tools"), None);
        assert_eq!(action_of("7"), None);
    }

    /// What the menu shows for `text` where the tests run: `Mod` is
    /// Command on macOS, and the menu shows only Command keys.
    fn written(text: &str) -> Option<String> {
        let chord = Chord::parse(text).unwrap();
        chord.key().meta.then(|| chord.to_string())
    }

    #[test]
    fn an_entry_shows_the_mod_key_bound_to_its_action_everywhere() {
        let map = Keymap::defaults();
        assert_eq!(shown(&map, Action::SessionNew), written("Mod+t"));
        assert_eq!(shown(&map, Action::WindowOpen), written("Mod+n"));
        assert_eq!(shown(&map, Action::SessionResume), written("Mod+o"));
        assert_eq!(shown(&map, Action::WaitingNext), written("Mod+j"));
        assert_eq!(shown(&map, Action::SessionPick), written("Mod+p"));
        assert_eq!(shown(&map, Action::DetailsToggle), written("Mod+d"));
        assert_eq!(shown(&map, Action::SessionStop), written("Mod+Backspace"));
        assert_eq!(shown(&map, Action::TabClose), written("Mod+w"));
        assert_eq!(shown(&map, Action::NeovimOpen), written("Mod+e"));
        assert_eq!(shown(&map, Action::WindowClose), Some("Cmd+W".into()));
    }

    #[test]
    fn an_entry_whose_action_has_no_default_key_shows_none() {
        let map = Keymap::defaults();
        assert_eq!(shown(&map, Action::SessionScratch), None);
        assert_eq!(shown(&map, Action::WorktreesToggle), None);
    }

    #[test]
    fn a_sequence_shows_no_shortcut_in_the_menu() {
        let map = Keymap::defaults();
        assert_eq!(shown(&map, Action::WorkspaceNext), None);
        assert_eq!(shown(&map, Action::WindowLeft), None);
    }

    #[test]
    fn a_key_without_command_shows_no_shortcut_in_the_menu() {
        let map =
            Keymap::with_user("[global]\n\"Cmd+r\" = \"none\"\n\"Ctrl+Alt+r\" = \"refresh\"\n")
                .unwrap();
        assert_eq!(shown(&map, Action::Refresh), None);
        // The sidebar's `R` is no shortcut either.
        assert_eq!(shown(&map, Action::SessionRename), None);
    }

    #[test]
    fn the_shortcut_follows_the_bindings_in_force() {
        let map =
            Keymap::with_user("[global]\n\"Cmd+r\" = \"none\"\n\"Cmd+j\" = \"refresh\"\n").unwrap();
        assert_eq!(shown(&map, Action::Refresh), Some("Cmd+j".into()));
    }

    #[test]
    fn a_command_key_that_means_something_else_in_an_area_shows_no_shortcut() {
        let only_there =
            Keymap::with_user("[global]\n\"Cmd+r\" = \"none\"\n[tree]\n\"Cmd+j\" = \"refresh\"\n")
                .unwrap();
        assert_eq!(shown(&only_there, Action::Refresh), None);
        let overridden = Keymap::with_user("[console]\n\"Cmd+r\" = \"console.send\"\n").unwrap();
        assert_eq!(shown(&overridden, Action::Refresh), None);
    }

    #[test]
    fn a_key_the_menu_cannot_draw_as_it_is_typed_shows_no_shortcut() {
        // A brace is typed with Shift; the menu would show the bracket.
        let map = Keymap::with_user("[global]\n\"Cmd+}\" = \"session.next\"\n").unwrap();
        assert_eq!(shown(&map, Action::SessionNext), None);
        // `Mod+Plus` is passed over for `Mod+=`.
        assert_eq!(shown(&Keymap::defaults(), Action::ZoomIn), written("Mod+="));
    }

    #[test]
    fn a_command_key_the_full_screen_entry_shows_is_not_taken_from_it() {
        let map =
            Keymap::with_user("[global]\n\"Cmd+Ctrl+f\" = \"refresh\"\n\"Cmd+r\" = \"none\"\n")
                .unwrap();
        assert_eq!(shown(&map, Action::Refresh), None);
    }

    #[test]
    fn a_chord_is_given_to_the_menu_by_the_key_it_is_on() {
        let accel = |text: &str| accelerator(&Chord::parse(text).unwrap());
        assert_eq!(
            accel("Cmd+n"),
            Some(Accelerator::new(Some(Modifiers::SUPER), Code::KeyN))
        );
        assert_eq!(
            accel("Cmd+N"),
            Some(Accelerator::new(
                Some(Modifiers::SUPER | Modifiers::SHIFT),
                Code::KeyN
            ))
        );
        assert_eq!(
            accel("Cmd+Ctrl+Alt+1"),
            Some(Accelerator::new(
                Some(Modifiers::SUPER | Modifiers::CONTROL | Modifiers::ALT),
                Code::Digit1
            ))
        );
        assert_eq!(
            accel("Cmd+Backspace"),
            Some(Accelerator::new(Some(Modifiers::SUPER), Code::Backspace))
        );
        assert_eq!(
            accel("Cmd+Space"),
            Some(Accelerator::new(Some(Modifiers::SUPER), Code::Space))
        );
        assert_eq!(accel("Cmd+}"), None);
        assert_eq!(accel("Cmd+Plus"), None);
    }

    #[test]
    fn the_window_leaves_the_system_s_letters_and_every_shortcut_to_the_menu() {
        let held = left_to_menu(&Keymap::defaults());
        for letter in menu_letters() {
            assert!(held.contains(&letter.to_string()), "{letter}");
        }
        // Linux's menu answers no Super key: the window pastes and copies.
        for letter in MENU_KEYS {
            assert_eq!(
                held.contains(&letter.to_string()),
                !cfg!(target_os = "linux"),
                "{letter}"
            );
        }
        for chord in ["Mod+n", "Mod+p", "Mod+,", "Mod+w"] {
            if let Some(shown) = written(chord) {
                assert!(held.contains(&shown), "{chord}");
            }
        }
        for chord in ["Cmd+Ctrl+f", "Cmd+W"] {
            assert!(held.contains(&chord.to_string()), "{chord}");
        }
        // The window takes what the menu does not show.
        assert!(!held.contains(&"Cmd+}".to_string()));
        assert!(!held.contains(&"Cmd+Plus".to_string()));
    }

    #[test]
    fn a_held_key_is_written_as_the_window_reports_it() {
        let held = left_to_menu(
            &Keymap::with_user(
                "[global]\n\"Cmd+k\" = \"session.scratch\"\n\"Cmd+Alt+j\" = \"worktrees.toggle\"\n\"Cmd+J\" = \"session.next\"\n",
            )
            .unwrap(),
        );
        for (key, shift, alt) in [("k", false, false), ("j", false, true), ("J", true, false)] {
            let pressed = Chord::pressed(key, false, alt, shift, true).unwrap();
            assert!(held.contains(&pressed), "{pressed}");
        }
    }

    #[test]
    fn the_keys_left_to_the_menu_follow_the_bindings_in_force() {
        let held = left_to_menu(
            &Keymap::with_user(
                "[global]\n\"Cmd+n\" = \"none\"\n\"Cmd+j\" = \"session.scratch\"\n\"Cmd+Ctrl+f\" = \"filter\"\n",
            )
            .unwrap(),
        );
        assert!(held.contains(&"Cmd+j".to_string()));
        assert!(!held.contains(&"Cmd+n".to_string()));
        // Bound, the full screen entry's key is the window's.
        assert!(!held.contains(&"Cmd+Ctrl+f".to_string()));
    }
}
