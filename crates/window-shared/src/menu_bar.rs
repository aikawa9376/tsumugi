use tsumugi_core::actions::Action;
use tsumugi_core::keymap::{Chord, Context, Keymap, Step};

/// An entry macOS draws and runs itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    About,
    Services,
    Hide,
    HideOthers,
    ShowAll,
    Quit,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    FullScreen,
    Minimize,
    Zoom,
    BringAllToFront,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// An action, under what its row in the table of actions calls it.
    Action(Action),
    System(System),
    Separator,
}

/// One menu of the bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub entries: Vec<Entry>,
}

/// The key macOS gives the full screen entry.
pub const FULL_SCREEN: &str = "Cmd+Ctrl+f";

/// The menus of the bar, in order.
pub fn sections() -> Vec<Section> {
    use Entry::{Action as Run, Separator, System as Sys};
    vec![
        Section {
            title: "Tsumugi",
            entries: vec![
                Sys(System::About),
                Run(Action::SettingsOpen),
                Run(Action::ProjectNew),
                Run(Action::MachineAdd),
                Run(Action::DaemonRestart),
                Separator,
                Sys(System::Services),
                Separator,
                Sys(System::Hide),
                Sys(System::HideOthers),
                Sys(System::ShowAll),
                Separator,
                Sys(System::Quit),
            ],
        },
        Section {
            title: "Session",
            entries: vec![
                Run(Action::SessionNew),
                Run(Action::SessionScratch),
                Run(Action::SessionProfileNext),
                Run(Action::SessionProfilePrev),
                Run(Action::SessionPick),
                Run(Action::WorktreeBranch),
                Run(Action::WorkspaceAdd),
                Run(Action::LocalIssues),
                Run(Action::SavedCommands),
                Run(Action::ResourceAdd),
                Run(Action::MemoAdd),
                Run(Action::SessionResume),
                Run(Action::SessionBringBack),
                Run(Action::NoticesOpen),
                Run(Action::CatchUpOpen),
                Separator,
                Run(Action::PromptSend),
                Run(Action::PromptImages),
                Run(Action::AttachMenu),
                Separator,
                Run(Action::ShellOpen),
                Run(Action::ShellVsplit),
                Run(Action::ShellSplit),
                Run(Action::NeovimOpen),
                Run(Action::BrowserOpen),
                Run(Action::TerminalStop),
                Run(Action::TabClose),
                Run(Action::WindowOpen),
                Run(Action::WindowClose),
                Separator,
                Run(Action::SessionRename),
                Run(Action::SessionStop),
            ],
        },
        Section {
            title: "Edit",
            entries: vec![
                Sys(System::Undo),
                Sys(System::Redo),
                Separator,
                Sys(System::Cut),
                Sys(System::Copy),
                Sys(System::Paste),
                Sys(System::SelectAll),
            ],
        },
        Section {
            title: "View",
            entries: vec![
                Run(Action::TreeToggle),
                Run(Action::DetailsToggle),
                Separator,
                Run(Action::Filter),
                Run(Action::WorktreesToggle),
                Run(Action::Refresh),
                Separator,
                Run(Action::ZoomIn),
                Run(Action::ZoomOut),
                Run(Action::ZoomReset),
                Separator,
                Sys(System::FullScreen),
            ],
        },
        Section {
            title: "Go",
            entries: vec![
                Run(Action::TabNext),
                Run(Action::TabPrev),
                Run(Action::TabLast),
                Separator,
                Run(Action::SessionNext),
                Run(Action::SessionPrev),
                Run(Action::WorkspaceNext),
                Run(Action::WorkspacePrev),
                Run(Action::PlaceNext),
                Run(Action::PlacePrev),
                Run(Action::PlaceLast),
                Run(Action::WaitingNext),
                Run(Action::WaitingPrev),
                Separator,
                Run(Action::WindowLeft),
                Run(Action::WindowDown),
                Run(Action::WindowUp),
                Run(Action::WindowRight),
                Run(Action::WindowNext),
                Run(Action::WindowPrev),
                Run(Action::WindowTop),
                Run(Action::WindowBottom),
                Run(Action::WindowBack),
                Run(Action::PromptFocus),
            ],
        },
        Section {
            title: "Layout",
            entries: vec![
                Run(Action::WindowVsplit),
                Run(Action::WindowSplit),
                Run(Action::WindowNew),
                Run(Action::WindowQuit),
                Run(Action::WindowOnly),
                Run(Action::WindowZoomToggle),
                Separator,
                Run(Action::WindowMoveLeft),
                Run(Action::WindowMoveDown),
                Run(Action::WindowMoveUp),
                Run(Action::WindowMoveRight),
                Run(Action::WindowExchange),
                Run(Action::WindowRotate),
                Run(Action::WindowToTab),
                Separator,
                Run(Action::WindowEqualize),
                Run(Action::WindowWider),
                Run(Action::WindowNarrower),
                Run(Action::WindowTaller),
                Run(Action::WindowShorter),
                Run(Action::WindowMaximizeWidth),
                Run(Action::WindowMaximizeHeight),
            ],
        },
        Section {
            title: "Window",
            entries: vec![
                Sys(System::Minimize),
                Sys(System::Zoom),
                Separator,
                Sys(System::BringAllToFront),
            ],
        },
        Section {
            title: "Help",
            entries: vec![Run(Action::KeysHelp)],
        },
    ]
}

/// The Command key the menu shows for `action` and runs it by: the first
/// chord with Command bound to it in `global` that every area leaves to it.
pub fn shortcut<A: std::str::FromStr>(keymap: &Keymap, action: &Action) -> Option<Chord> {
    let full_screen = Chord::parse(FULL_SCREEN).ok();
    // A menu's key works wherever the keys are, so an area's own binding, or
    // an area's other meaning for the key, cannot be one.
    keymap
        .sequences_for(Context::Global, action)
        .into_iter()
        .filter_map(|seq| match seq {
            [chord] => Some(chord),
            _ => None,
        })
        .find(|chord| {
            let key = chord.key();
            key.meta
                && Some(*chord) != full_screen.as_ref()
                && accelerator::<A>(chord).is_some()
                && Context::ALL.into_iter().all(|ctx| {
                    keymap.resolve(&[ctx, Context::Global], &[], &key) == Step::Run(action.clone())
                })
        })
        .cloned()
}

/// `chord` as the menu takes it: by the key it is on, which a character typed
/// with Shift, such as `}`, does not name.
pub fn accelerator<Accelerator: std::str::FromStr>(chord: &Chord) -> Option<Accelerator> {
    let key = chord.key();
    let mut text = String::new();
    for (on, m) in [
        (key.meta, "super+"),
        (key.ctrl, "control+"),
        (key.alt, "alt+"),
        (key.shift, "shift+"),
    ] {
        if on {
            text.push_str(m);
        }
    }
    text.push_str(match key.key.as_str() {
        " " => "Space",
        k => k,
    });
    text.parse().ok()
}
/// The action a menu entry runs, by the entry's id: the action's name.
pub fn action_of(id: &str) -> Option<Action> {
    id.parse().ok()
}

/// How many pixels square an entry's icon is drawn: macOS shows it 18
/// points tall, twice that on a Retina display.
pub const ICON_PX: u32 = 36;

/// What the entry running `action` is called.
pub fn label(action: &Action) -> &'static str {
    action.spec().bar.unwrap_or(action.spec().name)
}

use tsumugi_core::icons::Icon;
/// How thick every icon's lines are drawn, in the 24-unit grid Tabler draws
/// in.
pub const STROKE: &str = "1.5";

/// `icon` drawn `px` pixels square as RGBA, black on clear: the shape alone,
/// for macOS to colour as its menus are.
pub fn rgba(icon: Icon, px: u32) -> Option<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let svg = icon
        .svg()
        .replace("stroke-width=\"2\"", &format!("stroke-width=\"{STROKE}\""));
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(px, px)?;
    let scale = px as f32 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(pixmap.take())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_core::actions::ACTIONS;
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
            assert!(
                action.icon().and_then(|icon| rgba(icon, ICON_PX)).is_some(),
                "{action}"
            );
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
        assert_eq!(action_of("unknown-action"), None);
        assert_eq!(action_of("7"), None);
    }
}
