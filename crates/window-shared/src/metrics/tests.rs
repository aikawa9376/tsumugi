use super::*;
use tsumugi_core::chrome::panels::layout::Side;
use tsumugi_core::update::step;
use tsumugi_model::{EnvironmentId, Key};

fn dispatch(state: &mut ViewState, msg: Msg) -> Option<Kind> {
    let start = Start::new(&msg, state);
    let effects = step(state, msg);
    start.and_then(|s| s.kind(state, &effects))
}

#[test]
fn dismissing_the_picker_does_not_open_the_session_behind_it() {
    let mut state = ViewState::default();
    state
        .content
        .windows
        .open_tab(Tab::Session(EnvironmentId::default(), "private".into()));
    assert_eq!(
        dispatch(&mut state, Msg::PickerOpen),
        Some(Kind::PickerOpen)
    );
    assert_eq!(
        dispatch(&mut state, Msg::PickerKey(Key::new("Escape"))),
        None
    );
    assert!(state.picker.open.is_none());
}

#[test]
fn switching_tabs_and_opening_sessions_are_distinct() {
    let mut state = ViewState::default();
    let session = |name: &str| Tab::Session(EnvironmentId::default(), name.into());
    state.content.windows.open_tab(session("first"));
    let start = Start::new(
        &Msg::Perform {
            action: Action::CursorGo,
            key: None,
            probe: Default::default(),
        },
        &state,
    )
    .unwrap();
    state.content.windows.open_tab(session("second"));
    assert_eq!(start.kind(&state, &[]), Some(Kind::SessionOpen));
    assert_eq!(dispatch(&mut state, Msg::TabShow(0)), Some(Kind::TabSwitch));
    assert_eq!(dispatch(&mut state, Msg::TabShow(0)), None);
}

#[test]
fn panel_switches_and_dragging_only_measure_user_changes() {
    let mut state = ViewState::default();
    assert_eq!(dispatch(&mut state, Msg::BodyResized(1400.)), None);
    assert_eq!(
        dispatch(&mut state, Msg::PanelToggle(Side::Details)),
        Some(Kind::DetailsToggle)
    );
    assert_eq!(dispatch(&mut state, Msg::PanelDragMove { x: 80. }), None);
    dispatch(
        &mut state,
        Msg::PanelDragStart {
            side: Side::Sidebar,
            x: 300.,
        },
    );
    assert_eq!(
        dispatch(&mut state, Msg::PanelDragMove { x: 330. }),
        Some(Kind::PanelDrag)
    );
    dispatch(&mut state, Msg::PanelDragEnd);
    assert_eq!(
        dispatch(&mut state, Msg::PanelToggle(Side::Sidebar)),
        Some(Kind::SidebarToggle)
    );
}
