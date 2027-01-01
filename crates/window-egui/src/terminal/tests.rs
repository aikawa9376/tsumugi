use super::*;

#[test]
fn a_split_never_requests_an_empty_or_unbounded_grid() {
    let s = dimensions([2, 100000], [16, 32], 2.);
    assert_eq!((s.cols, s.rows), (1, 1000));
    assert_eq!((s.cell_width, s.cell_height), (8., 16.));
}

fn text_grid(rows: u16, cols: u16, text: &[u8]) -> felis_grid::Grid {
    let mut grid = felis_grid::Grid::new(rows, cols);
    felis_vt::Parser::new().advance(&mut grid, text);
    grid
}

#[test]
fn dragging_backwards_keeps_both_endpoints() {
    let grid = text_grid(2, 4, b"abcd\r\nefgh");
    let mut mark = selection::Mark::new((1, 1), 0, false);
    mark.extend((0, 2), 0);
    assert_eq!(mark.text(grid.screen(), 0), "cd\nef");
}

#[test]
fn double_click_stops_at_punctuation_and_triple_click_joins_soft_wraps() {
    let grid = text_grid(3, 6, b"one.twenty\r\nnext");
    let word = selection::Mark::click(grid.screen(), 0, (0, 1), false).unwrap();
    assert_eq!(word.text(grid.screen(), 0), "one");
    let line = selection::Mark::click(grid.screen(), 0, (1, 1), true).unwrap();
    assert_eq!(line.text(grid.screen(), 0), "one.twenty");
}

#[test]
fn a_block_keeps_its_columns_when_extended_into_history() {
    let bottom = text_grid(2, 4, b"abcd\r\nefgh");
    let top = text_grid(2, 4, b"0123\r\nabcd");
    let mut mark = selection::Mark::new((1, 2), 0, true);
    mark.remember(bottom.screen(), 0, 1);
    mark.extend((0, 1), 1);
    let range = mark.visible(top.screen(), 1).unwrap();
    assert!(range.rectangle);
    assert_eq!((range.start, range.end), ((0, 1), (1, 2)));
    assert_eq!(mark.text(top.screen(), 1), "12\nbc\nfg");
}

#[test]
fn mouse_uses_one_based_cells_and_physical_pixels_inside_the_inset() {
    use felis_protocol::messages::{InputMods, MouseAction, MouseButton};
    let rect = Rect::from_min_size(egui::pos2(12., 12.), vec2(120., 80.));
    let size = dimensions([180, 120], [12, 24], 1.5);
    let event = mouse::event(
        rect,
        size,
        1.5,
        rect.min + vec2(8., 17.),
        egui::Modifiers::ALT | egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        Some(MouseButton::Right),
        MouseAction::Drag,
    );
    assert_eq!((event.x, event.y, event.px, event.py), (2, 2, 13, 26));
    assert_eq!(
        event.mods,
        InputMods::SHIFT | InputMods::CTRL | InputMods::ALT
    );
    assert_eq!(event.button, Some(MouseButton::Right));
    assert_eq!(event.action, MouseAction::Drag);
}

#[test]
fn a_drag_follows_the_programs_requested_tracking_level() {
    use felis_protocol::messages::MouseProtocol::*;
    assert!(!mouse::drags(Off));
    assert!(!mouse::drags(ButtonEvents));
    assert!(mouse::drags(ButtonAndDrag));
    assert!(mouse::drags(AnyMotion));
}

#[test]
fn session_and_shell_resolve_different_namespaces() {
    let env = ViewState::default().hosts.environment;
    assert_eq!(number(&Tab::Terminal(env.clone(), 42)), Some(42));
    assert_eq!(
        number(&Tab::Session(env.clone(), tsumugi_model::daemon::hex(42))),
        Some(42)
    );
    assert_eq!(number(&Tab::Session(env, "external".into())), None);
}

#[test]
#[cfg(not(target_os = "macos"))]
fn vim_control_letters_stay_keys_and_shift_uses_clipboard() {
    use egui::{Key, Modifiers};
    for key in [Key::C, Key::V, Key::X] {
        assert!(keys::clipboard(key, Modifiers::CTRL, true).is_none());
        assert!(keys::clipboard(key, Modifiers::CTRL | Modifiers::SHIFT, true).is_some());
        assert!(keys::clipboard(key, Modifiers::CTRL, false).is_some());
    }
}

#[test]
fn one_terminal_keystroke_consumes_its_text_without_selecting_a_tab() {
    let mut state = State::default();
    let env = state.view.hosts.environment.clone();
    state
        .view
        .content
        .windows
        .open_tab(Tab::Terminal(env.clone(), 1));
    let shown = Tab::Terminal(env, 2);
    state.view.content.windows.open_tab(shown.clone());
    state.view.content.focus = Area::Console;
    let mut events = vec![
        egui::Event::Key {
            key: egui::Key::Num1,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        },
        egui::Event::Text("1".into()),
    ];
    let mut router = pane_router::Router::default();
    let mut out = Vec::new();
    events.retain(|event| !router.input(&state, event, &mut out));
    assert!(events.is_empty());
    assert!(matches!(out.as_slice(),[Msg::Key{key,..}] if key.key=="1"));
    assert_eq!(state.view.content.active(), Some(&shown));
}

#[test]
fn a_conversation_keeps_its_keys() {
    let mut state = State::default();
    let tab = Tab::Session(
        state.view.hosts.environment.clone(),
        tsumugi_model::daemon::hex(1),
    );
    state.view.content.windows.open_tab(tab.clone());
    state.dispatch(Msg::SessionConversation { tab, shown: true });
    state.view.content.focus = Area::Console;
    let mut pane = Viewer::default();
    let tab = state.view.content.active().unwrap();
    assert!(!pane_router::Pane::input(
        &mut pane,
        &state,
        tab,
        &egui::Event::Text("x".into()),
        &mut Vec::new()
    ));
}

#[test]
fn background_extends_to_split_padding_below_the_focus_rule() {
    let clip = Rect::from_min_size(egui::pos2(10., 20.), vec2(400., 300.));
    let pane = clip.shrink(4.);
    let fill = background_bounds(clip, pane, 2.);
    assert_eq!(fill.left(), clip.left());
    assert_eq!(fill.bottom(), clip.bottom());
    assert_eq!(fill.top(), 20.5);
}

#[test]
fn a_prompt_shortens_the_grid_without_moving_its_origin() {
    let full = Rect::from_min_size(egui::pos2(2., 4.), vec2(600., 500.));
    let above = Rect::from_min_max(full.min, full.max - vec2(0., 100.));
    let rect = grid_rect(above, 1.5);
    assert_eq!(rect.min, grid_rect(full, 1.5).min);
    assert_eq!(rect, above.shrink(crate::tokens::space::LG));
}

#[test]
fn console_grid_and_clicks_share_the_snapped_inset_at_fractional_scale() {
    let area = Rect::from_min_size(egui::pos2(0.25, 0.25), vec2(144., 104.));
    let rect = grid_rect(area, 1.5);
    assert_eq!(rect.min, egui::pos2(12., 12.));
    assert_eq!(rect.max, egui::pos2(132., 92.));
    let size = dimensions([180, 120], [12, 24], 1.5);
    assert_eq!((size.cols, size.rows), (15, 5));
    assert_eq!(cell_at(rect, &size, rect.min), (0, 0));
    assert_eq!(cell_at(rect, &size, rect.min + vec2(8., 16.)), (1, 1));
    assert_eq!(cell_at(rect, &size, area.max), (4, 14));
}

#[test]
fn preedit_ranges_are_character_offsets_in_egui_and_bytes_in_felis() {
    let text = "a😀変換";
    assert_eq!(preedit_bytes(text, 2..4), Some((5, 11)));
    assert_eq!(preedit_bytes(text, 1..1), Some((1, 1)));
    assert_eq!(preedit_bytes(text, 1..5), None);
}

#[test]
fn reader_pictures_follow_the_live_tail_and_horizontal_scroll() {
    assert_eq!(reader::offset(100, 24, 70, 3), vec2(-3., 6.));
    assert_eq!(reader::offset(101, 24, 70, 3), vec2(-3., 7.));
    assert_eq!(reader::offset(24, 24, 2, 0), vec2(0., -2.));
}

#[test]
fn only_hibernation_wakes_without_an_explicit_restart() {
    use tsumugi_model::Rest;
    assert!(wake::automatic(Some(Rest::Hibernated)));
    assert!(!wake::automatic(Some(Rest::Exited)));
    assert!(!wake::automatic(None));
}

#[test]
fn prompt_keys_do_not_start_a_terminal_for_unknown_sessions() {
    let hub = super::Hub::default();
    let tab = tsumugi_core::content::Tab::Session(Default::default(), "invalid".into());
    assert!(!hub.prompt_key(&tab, &tsumugi_model::Key::new("Tab")));
}

#[test]
fn returning_to_live_needs_no_visible_terminal() {
    assert!(Hub::default().effect(&ViewState::default(), &Effect::ConsoleLive));
}

#[cfg(target_os = "macos")]
#[test]
fn mac_clipboard_shortcuts_leave_control_letters_to_vim() {
    for key in [egui::Key::C, egui::Key::X, egui::Key::V] {
        for grid in [true, false] {
            assert!(keys::clipboard(key, egui::Modifiers::CTRL, grid).is_none());
            assert!(keys::clipboard(key, egui::Modifiers::MAC_CMD, grid).is_some());
        }
    }
}

#[test]
fn floating_shell_fits_the_window_up_to_its_panel_limits() {
    use eframe::egui::vec2;
    assert_eq!(floating::panel_size(vec2(1920., 1080.)), vec2(900., 520.));
    assert_eq!(floating::panel_size(vec2(800., 500.)), vec2(640., 310.));
}

#[test]
fn osc52_disabled_discards_a_live_write() {
    use tsumugi_core::settings::Osc52;
    let text = Some("hello".to_owned());
    assert_eq!(signals::clipboard(Osc52::Disabled, text.clone()), None);
    assert_eq!(signals::clipboard(Osc52::Write, text.clone()), text);
}

#[test]
fn physical_grid_matches_mouse_pixels_even_in_a_partial_margin() {
    let size = dimensions([185, 123], [12, 24], 1.5);
    let physical = physical_size(size, 1.5);
    assert_eq!((physical.cell_width, physical.cell_height), (12., 24.));
    let rect = Rect::from_min_size(egui::Pos2::ZERO, vec2(123., 82.));
    let mouse = mouse::event(
        rect,
        size,
        1.5,
        rect.max,
        egui::Modifiers::NONE,
        None,
        felis_protocol::messages::MouseAction::Motion,
    );
    assert_eq!((mouse.px, mouse.py), (180, 120));
}

#[test]
fn extending_into_history_keeps_a_wrapped_space_and_a_final_wide_glyph() {
    let bottom = text_grid(2, 4, "abc d界".as_bytes());
    let top = text_grid(2, 4, b"1234\r\nabc ");
    let mut mark = selection::Mark::new((1, 2), 0, false);
    mark.remember(bottom.screen(), 0, 1);
    mark.extend((1, 0), 1);
    assert_eq!(mark.text(top.screen(), 1), "abc d界");
    let mut block = selection::Mark::new((1, 2), 0, true);
    block.remember(bottom.screen(), 0, 1);
    block.extend((1, 2), 1);
    assert_eq!(block.text(top.screen(), 1), "c\n界");
}

#[test]
fn shift_reserves_selection_and_only_primary_clicks_activate_links() {
    use felis_protocol::messages::MouseButton::*;
    for button in [Left, Middle, Right] {
        assert!(!mouse::forward(false, button, false, false));
        assert!(!mouse::forward(true, button, true, false));
        assert!(mouse::forward(true, button, false, false));
        assert_eq!(mouse::forward(true, button, false, true), button != Left);
    }
}

#[test]
fn a_movement_burst_keeps_button_transitions_in_order() {
    use egui::Event::*;
    let a = egui::pos2(1., 2.);
    let b = egui::pos2(3., 4.);
    let button = |pressed| PointerButton {
        pos: a,
        button: egui::PointerButton::Middle,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let events = [
        PointerMoved(a),
        button(true),
        PointerMoved(a),
        PointerMoved(b),
        button(false),
    ];
    assert_eq!(mouse::events(&events, true), events);
    assert_eq!(mouse::events(&events, false), [button(true), button(false)]);
}

#[test]
fn motion_requires_a_new_cell_or_reentry_even_with_pixel_coordinates() {
    use felis_protocol::messages::MouseAction;
    let mut pointer = mouse::Pointer::default();
    let rect = Rect::from_min_size(egui::Pos2::ZERO, vec2(120., 80.));
    let size = dimensions([180, 120], [12, 24], 1.5);
    let moved = |x| {
        mouse::event(
            rect,
            size,
            1.5,
            egui::pos2(x, 1.),
            egui::Modifiers::NONE,
            None,
            MouseAction::Motion,
        )
    };
    assert!(pointer.update(moved(1.)));
    assert!(!pointer.update(moved(7.)));
    assert!(pointer.update(moved(8.)));
    pointer.leave();
    assert!(pointer.update(moved(9.)));
    assert_eq!(moved(9.).px, 14);
}

#[test]
fn osc133_missing_marks_leave_the_clipboard_alone() {
    let ctx = egui::Context::default();
    let mut out = Vec::new();
    super::shell::copy(&ctx, String::new(), &mut out);
    assert!(matches!(out.as_slice(), [super::Msg::Notice(_)]));
    assert!(ctx.output(|o| o.commands.is_empty()));
}

#[test]
fn the_corner_of_a_panel_is_not_the_terminal_behind_it() {
    let ctx = egui::Context::default();
    let corner = egui::pos2(298., 298.);
    let mut seen = (false, false);
    for _ in 0..3 {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600., 600.))),
            events: vec![egui::Event::PointerMoved(corner)],
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let sense = egui::Sense::click_and_drag();
            let behind = ui.interact(ui.max_rect(), egui::Id::unique("behind"), sense);
            seen = (behind.contains_pointer(), mouse::under(ui, &behind));
            egui::Area::new(egui::Id::unique("panel"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::pos2(100., 100.))
                .show(ui.ctx(), |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(200., 200.), egui::Sense::hover());
                    let grip = Rect::from_min_max(rect.max - vec2(10., 10.), rect.max);
                    ui.interact(grip, egui::Id::unique("grip"), sense);
                });
        });
        output.textures_delta.clear();
    }
    assert_eq!(
        seen,
        (true, false),
        "egui counts both, the terminal must not"
    );
}
