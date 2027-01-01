use super::*;
use crate::picker::filer::Filer;
use crate::picker::resume::Resume;
use crate::picker::{GoPicker, Purpose};

fn shown(hints: &[Hint]) -> Vec<(&str, &str)> {
    hints.iter().map(|h| (h.keys.as_str(), h.does)).collect()
}

fn go(purpose: Purpose, mode: Mode) -> Picking {
    let mut picker = GoPicker {
        purpose,
        ..GoPicker::new(Filer::new(["/home/me"]))
    };
    if mode == Mode::Tree {
        picker.toggle_mode();
    }
    Picking::Go(Box::new(picker))
}

#[test]
fn the_picker_going_to_a_session_hints_at_the_keys_bound_over_the_window_and_its_own() {
    let hints = picker(&Keymap::defaults(), &go(Purpose::Go, Mode::List));
    assert_eq!(
        shown(&hints),
        [
            ("Ctrl+n/p", "move"),
            ("Enter", "choose"),
            ("Ctrl+s", "shell"),
            ("Ctrl+Shift+E", "Neovim"),
            ("Ctrl+t", "add to tree"),
            ("Ctrl+g", "next scope"),
            ("Ctrl+Shift+F", "file tree"),
            ("Esc", "close"),
        ]
    );
}

#[test]
fn the_picker_adding_to_the_tree_adds_what_is_chosen_and_offers_no_adding_beside() {
    let hints = picker(&Keymap::defaults(), &go(Purpose::Add, Mode::List));
    assert!(shown(&hints).contains(&("Enter", "add")));
    assert!(!hints.iter().any(|h| h.does == "add to tree"));
}

#[test]
fn the_picker_s_file_tree_hints_at_the_filer_s_keys() {
    let hints = picker(&Keymap::defaults(), &go(Purpose::Go, Mode::Tree));
    let shown = shown(&hints);
    for hint in [
        ("j", "down"),
        ("k", "up"),
        ("l", "open"),
        ("h", "close"),
        ("!", "hidden"),
        ("Enter", "choose"),
        ("Ctrl+Shift+F", "list"),
        ("Esc", "close"),
    ] {
        assert!(shown.contains(&hint), "{hint:?} in {shown:?}");
    }
}

#[test]
fn the_list_of_past_conversations_hints_at_its_row_actions() {
    let hints = picker(&Keymap::defaults(), &Picking::Resume(Resume::default()));
    assert_eq!(
        shown(&hints),
        [
            ("Ctrl+n/p", "move"),
            ("Enter", "resume"),
            ("Ctrl+Shift+L", "this directory or every one"),
            ("Ctrl+g", "group"),
            ("Ctrl+Shift+F", "fork"),
            ("Ctrl+Shift+Y", "copy command"),
            ("Ctrl+s", "copy ID"),
            ("Ctrl+l", "copy log path"),
            ("Ctrl+o", "open log"),
            ("Esc", "close"),
        ]
    );
}

#[test]
fn the_keys_help_hints_at_scrolling_and_closing() {
    assert_eq!(
        shown(&keys_help(&Keymap::defaults())),
        [("Ctrl+n/p", "scroll"), ("Esc", "close")]
    );
}

#[test]
fn a_question_s_buttons_show_its_answering_keys() {
    assert_eq!(
        answers(&Keymap::defaults()),
        (Some("n".to_string()), Some("y".to_string()))
    );
}

#[test]
fn a_hint_shows_the_keys_rebound_in_place_of_tsumugi_s() {
    let text =
        "[overlay]\n\"Escape\" = \"none\"\n\"Ctrl+n\" = \"none\"\n\n[confirm]\n\"n\" = \"none\"\n";
    let keymap = Keymap::with_user(text).unwrap();
    assert_eq!(
        shown(&keys_help(&keymap)),
        [("Ctrl+j/p", "scroll"), ("Ctrl+c", "close")]
    );
    assert_eq!(answers(&keymap).0, Some("Ctrl+c".to_string()));
}

#[test]
fn keys_alike_but_their_last_character_share_what_comes_before_it() {
    assert_eq!(pair("Ctrl+n", "Ctrl+p"), "Ctrl+n/p");
    assert_eq!(pair("j", "k"), "j/k");
    assert_eq!(pair("ArrowDown", "ArrowUp"), "ArrowDown/ArrowUp");
    assert_eq!(pair("Ctrl+g", "Alt+p"), "Ctrl+g/Alt+p");
}

#[test]
fn a_hint_names_the_escape_key_short_wherever_it_stands() {
    assert_eq!(Hint::new("Escape", "close").keys, "Esc");
    assert_eq!(Hint::new("Ctrl+Escape", "x").keys, "Ctrl+Esc");
    assert_eq!(Hint::new("Escape/q", "x").keys, "Esc/q");
    assert_eq!(Hint::new("Ctrl+e", "x").keys, "Ctrl+e");
}

#[test]
fn the_selected_row_controls_the_picker_shortcuts() {
    use crate::picker::{BranchOffer, Choice, ProjectOffer};
    let hints = |row| {
        picker_for_choice(
            &Keymap::defaults(),
            &go(Purpose::Go, Mode::List),
            Some(&row),
        )
    };
    let project = hints(Choice::Project(ProjectOffer {
        environment: crate::testing::here(),
        id: "id".into(),
        name: "name".into(),
    }));
    assert!(shown(&project).contains(&("Enter", "go to project")));
    assert!(shown(&project).contains(&("Ctrl+Enter", "new task")));
    let branch = hints(Choice::Branch(BranchOffer {
        environment: crate::testing::here(),
        worktree: "/r".into(),
        point: tsumugi_model::StartPoint::Local {
            branch: "main".into(),
        },
        subject: String::new(),
        checked_out: None,
    }));
    assert!(shown(&branch).contains(&("Ctrl+o", "switch branch")));
    for rows in [project, branch, hints(Choice::Pair)] {
        assert!(
            !rows
                .iter()
                .any(|h| matches!(h.keys.as_str(), "Ctrl+s" | "Ctrl+Shift+E" | "Ctrl+t"))
        );
    }
    assert!(shown(&hints(Choice::Scratch)).contains(&("Ctrl+t", "add to tree")));
}

#[test]
fn the_saved_commands_the_notices_and_catch_up_name_their_shifted_keys() {
    let keymap = Keymap::defaults();
    let mut state = crate::state::ViewState::default();
    crate::update::step(&mut state, crate::msg::Msg::NoticesOpen);
    let notices = picker(&keymap, state.picker.open.as_ref().unwrap());
    assert!(shown(&notices).contains(&("Ctrl+Shift+M", "read or unread")));
    assert!(shown(&notices).contains(&("Ctrl+Shift+L", "all read")));
    crate::update::step(&mut state, crate::msg::Msg::CatchUpOpen);
    let catch_up = picker(&keymap, state.picker.open.as_ref().unwrap());
    assert!(shown(&catch_up).contains(&("Ctrl+Shift+L", "acknowledge all projects")));
    crate::update::step(&mut state, crate::msg::Msg::CommandsOpen);
    let commands = picker(&keymap, state.picker.open.as_ref().unwrap());
    for hint in [
        ("Ctrl+Shift+N", "add"),
        ("Ctrl+Shift+E", "edit"),
        ("Ctrl+Shift+D", "delete"),
    ] {
        assert!(shown(&commands).contains(&hint), "{hint:?}");
    }
}
