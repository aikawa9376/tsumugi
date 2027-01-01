use super::*;
use egui::{Event, ImeEvent, Key, Modifiers};
use std::time::Duration;

fn press(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
    }
}

#[test]
fn confirmation_is_consumed_even_when_enter_arrives_before_commit() {
    let mut events = vec![
        press(Key::Enter),
        Event::Ime(ImeEvent::Commit("日本語".into())),
    ];
    let mut input = input::Input::default();
    input.guard(&mut events, Instant::now());
    assert!(matches!(
        events.as_slice(),
        [Event::Ime(ImeEvent::Commit(_))]
    ));
}

#[test]
fn a_late_confirmation_does_not_swallow_a_subsequent_enter() {
    let now = Instant::now();
    let mut input = input::Input::default();
    let mut events = vec![Event::Ime(ImeEvent::Commit("文".into()))];
    input.guard(&mut events, now);
    let mut late = vec![press(Key::Enter)];
    input.guard(&mut late, now + Duration::from_millis(30));
    assert!(late.is_empty());
    let mut next = vec![press(Key::Enter)];
    input.guard(&mut next, now + Duration::from_millis(80));
    assert_eq!(next.len(), 1);
}

#[test]
fn vim_keys_keep_case_modifiers_and_dom_arrow_names() {
    let m = Modifiers::default();
    assert_eq!(input::key(Key::J, m), tsumugi_model::Key::new("j"));
    assert_eq!(
        input::key(Key::K, Modifiers { shift: true, ..m }),
        tsumugi_model::Key::new("K").shift()
    );
    assert_eq!(
        input::key(Key::ArrowLeft, Modifiers { ctrl: true, ..m }),
        tsumugi_model::Key::new("ArrowLeft").ctrl()
    );
}

#[test]
fn snapshot_publishes_work_and_details_separately() {
    let mut client = client::State::default();
    let snapshot = tsumugi_protocol::testing::snapshot().build();
    let id = client.view.hosts.environment.clone();
    client.dispatch(tsumugi_core::msg::Msg::Host {
        environment: id.clone(),
        event: tsumugi_protocol::Event::Snapshot(Box::new(snapshot.clone())),
    });
    client.publish();
    assert_eq!(client.readings.get(&id), Some(&snapshot.details));
    assert_eq!(client.hosts.work(&id), Some(&snapshot.without_details()));
}

use tsumugi_core::{content::Tab, msg::Msg, sidebar::Panel};

#[test]
fn snapshot_keeps_parents_first_and_folded_counts_survive_filtering() {
    use tsumugi_model::{SessionId, State, testing::session};
    use tsumugi_protocol::testing::{listed, snapshot};
    let parent = SessionId::new();
    let work = snapshot()
        .listed(
            listed()
                .session(
                    session("child")
                        .name("needle")
                        .cwd("/repo")
                        .parent(parent)
                        .state(State::Working),
                )
                .session(
                    session("parent")
                        .cwd("/repo")
                        .delegation(parent)
                        .state(State::Idle),
                ),
        )
        .build();
    let mut state = client::State::default();
    let env = state.view.hosts.environment.clone();
    state.dispatch(Msg::Host {
        environment: env.clone(),
        event: tsumugi_protocol::Event::Snapshot(Box::new(work)),
    });
    state.dispatch(Msg::SidebarPanel(Panel::Agents));
    let names = |s: &client::State| {
        s.view
            .sidebar
            .rows()
            .iter()
            .filter_map(|r| r.session.as_ref().map(|s| s.id.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&state), ["parent", "child"]);
    state.dispatch(Msg::SidebarFold(tsumugi_core::sidebar::NodeKey::session(
        env.clone(),
        "parent",
    )));
    assert_eq!(names(&state), ["parent"]);
    state.dispatch(Msg::SidebarFilter("needle".into()));
    assert_eq!(names(&state), ["parent", "child"]);
    assert_eq!(state.view.sidebar.totals.working, 1);
    let tab = Tab::Session(env, "child".into());
    assert!(pane_router::placeholder(&state.view, &tab).contains("needle"));
    assert!(pane_router::placeholder(&state.view, &tab).contains("working"));
}

#[test]
fn dragging_a_tab_uses_the_target_slot_and_keeps_the_shown_session() {
    let mut state = client::State::default();
    let env = state.view.hosts.environment.clone();
    let windows = &mut state.view.content.windows;
    for name in ["one", "two"] {
        windows.open_tab(Tab::Session(env.clone(), name.into()));
    }
    let first = windows.tabs()[0].focused().clone();
    let shown = windows.focused().cloned();
    state.dispatch(Msg::WindowMoveStart {
        window: first.id,
        tab: Some(0),
        x: 0.,
        y: 0.,
    });
    state.dispatch(Msg::WindowMoveOver {
        x: 120.,
        y: 0.,
        over: Some(tsumugi_core::content::DropAt::Tab(1)),
    });
    state.dispatch(Msg::WindowMoveEnd);
    let windows = &state.view.content.windows;
    assert_eq!(windows.tabs()[1].focused().shows, first.shows);
    assert_eq!(windows.focused(), shown.as_ref());
}

#[test]
fn number_keys_select_zero_based_tab_slots() {
    assert!(matches!(
        input::message(Key::Num2, Modifiers::default()),
        Msg::TabShow(1)
    ));
    assert!(
        matches!(input::message(Key::J,Modifiers::default()), Msg::Key{key,..} if key.key=="j")
    );
}

#[test]
fn agents_mode_yields_to_the_filter_and_returns_after_editing() {
    let mut state = client::State::default();
    state.dispatch(Msg::SidebarPanel(Panel::Agents));
    assert_eq!(chrome::status_bar::mode(&state.view), "AGENTS");
    state.dispatch(input::message(Key::Slash, Modifiers::default()));
    assert_eq!(chrome::status_bar::mode(&state.view), "FIND");
    state.dispatch(Msg::SidebarFiltering(false));
    assert_eq!(chrome::status_bar::mode(&state.view), "AGENTS");
}

#[test]
fn desktop_matches_the_installed_launcher_and_preview_stays_separate() {
    let desktop = viewport(true);
    assert_eq!(desktop.app_id.as_deref(), Some("tsumugi"));
    assert_eq!(desktop.inner_size, Some(egui::vec2(1440., 900.)));
    assert_eq!(desktop.icon.unwrap().rgba.len(), 128 * 128 * 4);
    assert_eq!(viewport(false).app_id.as_deref(), Some("tsumugi-egui"));
}

#[cfg(target_os = "macos")]
#[test]
fn native_menu_ids_dispatch_the_actions_they_name() {
    use tsumugi_window_shared::menu_bar::{Entry, action_of, sections};
    for entry in sections().into_iter().flat_map(|s| s.entries) {
        if let Entry::Action(action) = entry {
            assert_eq!(action_of(&action.to_string()), Some(action));
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn only_the_selected_option_key_sends_alt() {
    use tsumugi_core::settings::OptionAsAlt::*;
    assert!(platform::as_alt(Left, Some(Key::AltLeft)));
    assert!(!platform::as_alt(Left, Some(Key::AltRight)));
    assert!(platform::as_alt(Right, Some(Key::AltRight)));
    assert!(!platform::as_alt(None, Some(Key::AltLeft)));
    assert!(platform::as_alt(Both, Option::None));
}

#[cfg(target_os = "macos")]
#[test]
fn finder_reveal_keeps_the_path_as_one_argument() {
    let cmd = platform::open_command(&["-R".into(), "/a b".into()]).unwrap();
    assert_eq!(cmd.get_program(), "/usr/bin/open");
    assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["-R", "/a b"]);
}

#[cfg(target_os = "macos")]
#[test]
fn unavailable_file_dialog_and_browser_explain_the_platform() {
    use tsumugi_core::effect::Effect;
    let mut out = Vec::new();
    let state = client::State::default();
    let mut part = browser::part();
    assert!(
        part.effect(
            &state,
            Effect::ReopenPage {
                environment: tsumugi_model::EnvironmentId::default(),
                worktree: Default::default()
            },
            &mut out
        )
        .is_none()
    );
    assert!(matches!(&out[..],[Msg::Notice(text)] if text.contains("macOS")));
    assert!(platform::DIALOG.contains("macOS"));
}

#[test]
fn a_modifier_pressed_alone_is_no_input_but_a_key_pressed_with_one_is() {
    for key in [Key::ControlLeft, Key::ShiftRight, Key::CapsLock] {
        assert!(input::modifier(&press(key)));
    }
    assert!(!input::modifier(&press(Key::Escape)));
    assert!(!input::modifier(&Event::Text("a".into())));
}

#[test]
fn reopening_keeps_tree_and_agent_folds_separate() {
    use tsumugi_core::{
        sidebar::{Identity, NodeKey},
        tree::nav::Item,
    };
    let mut state = client::State::default();
    let project = Item::Project(Default::default(), "one".into());
    state.view.tree.folds.set(&project, false);
    let group = NodeKey {
        environment: tsumugi_model::EnvironmentId::new("remote"),
        identity: Identity::Project(Some("two".into())),
    };
    state.view.sidebar.collapsed.insert(group.clone());
    let saved = sidebar::folds(&state.view).unwrap();
    let mut reopened = client::State::default();
    sidebar::restore_folds(&mut reopened.view, &saved);
    assert!(!reopened.view.tree.folds.is_open(&project));
    assert!(reopened.view.sidebar.collapsed.contains(&group));
    assert!(
        reopened
            .view
            .tree
            .folds
            .is_open(&Item::Project(Default::default(), "two".into()))
    );
}

#[test]
fn ctrl_q_in_a_text_field_leaves_the_window_open() {
    let ctx = egui::Context::default();
    own_keys(&ctx);
    let input = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Q,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }],
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |_| {});
    output.textures_delta.clear();
    assert!(
        output
            .viewport_output
            .values()
            .all(|v| !v.commands.contains(&egui::ViewportCommand::Close))
    );
}

#[test]
fn composition_keeps_alt_prefixes() {
    let map =
        tsumugi_core::keymap::Keymap::with_user("[global]\n'Alt+Space n' = 'shell.open'").unwrap();
    let mut events = vec![
        Event::Ime(ImeEvent::Preedit {
            text: "a".into(),
            active_range_chars: None,
        }),
        press(Key::Space),
    ];
    if let Event::Key { modifiers, .. } = &mut events[1] {
        modifiers.alt = true;
    }
    input::Input::default().guard_keys(&mut events, Instant::now(), Some(&map));
    assert_eq!(events.len(), 1);
}
