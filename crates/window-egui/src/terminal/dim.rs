//! Lets the console without the keys step back where a tab shows several panes.
use super::*;

/// Whether the pane `id` lies beside the one that has the keys.
pub(super) fn steps_back(view: &ViewState, id: WindowId, broadcasting: bool) -> bool {
    let content = &view.content;
    // Only among panes: while the sidebar, the details or an overlay has the
    // keys, no pane is the one to set off.
    view.config.settings.console.dim_unfocused
        && !broadcasting
        && matches!(content.focus, Area::Console | Area::Prompt)
        && !view.floating.focused
        && tsumugi_core::overlay::holder(view).is_none()
        && content.windows.focused_window() != Some(id)
        && content
            .windows
            .current()
            .is_some_and(|tab| tab.visible_windows().len() > 1)
}

/// Drawn over the console rather than into it, so a change of focus paints no
/// grid anew. In the console's own background, it leaves that as it is, light
/// or dark, and only quiets what is written on it.
pub(super) fn scrim(ui: &egui::Ui, bounds: Rect, background: egui::Color32) {
    ui.painter().rect_filled(
        bounds,
        0.,
        background.gamma_multiply(crate::tokens::opacity::UNFOCUSED),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_core::content::Axis;

    fn split() -> (State, WindowId, WindowId) {
        let mut state = State::default();
        let env = state.view.hosts.environment.clone();
        let windows = &mut state.view.content.windows;
        windows.open_tab(Tab::Terminal(env.clone(), 1));
        let first = windows.focused_window().unwrap();
        windows.split(Axis::Row, Tab::Terminal(env, 2));
        let second = windows.focused_window().unwrap();
        state.view.content.focus = Area::Console;
        (state, first, second)
    }

    #[test]
    fn broadcast_recipients_remain_bright_without_focus() {
        let (state, first, _) = split();
        assert!(!steps_back(&state.view, first, true));
    }

    #[test]
    fn of_two_panes_the_one_without_the_keys_steps_back() {
        let (mut state, first, second) = split();
        assert!(steps_back(&state.view, first, false));
        assert!(!steps_back(&state.view, second, false));
        state.view.content.focus = Area::Prompt;
        assert!(steps_back(&state.view, first, false));
    }

    #[test]
    fn no_pane_steps_back_while_the_keys_are_outside_the_panes() {
        let (mut state, first, second) = split();
        for area in [Area::Sidebar, Area::Details] {
            state.view.content.focus = area;
            assert!(!steps_back(&state.view, first, false));
            assert!(!steps_back(&state.view, second, false));
        }
        state.view.content.focus = Area::Console;
        state.view.floating.focused = true;
        assert!(!steps_back(&state.view, first, false));
    }

    #[test]
    fn no_pane_steps_back_under_zoom_or_with_the_setting_off() {
        let (mut state, first, second) = split();
        state.view.content.windows.toggle_zoom();
        assert!(!steps_back(&state.view, first, false));
        assert!(!steps_back(&state.view, second, false));
        state.view.content.windows.toggle_zoom();
        assert!(steps_back(&state.view, first, false));
        state.view.config.settings.console.dim_unfocused = false;
        assert!(!steps_back(&state.view, first, false));
    }

    #[test]
    fn a_pane_alone_in_its_tab_never_steps_back() {
        let (mut state, _, _) = split();
        let env = state.view.hosts.environment.clone();
        state.view.content.windows.open_tab(Tab::Terminal(env, 3));
        let alone = state.view.content.windows.focused_window().unwrap();
        for area in [Area::Console, Area::Sidebar] {
            state.view.content.focus = area;
            assert!(!steps_back(&state.view, alone, false));
        }
    }
}
