use super::*;

fn tab() -> Tab {
    Tab::Terminal(EnvironmentId::default(), 1)
}

fn press(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// A bar whose text was looked for.
fn asked() -> Bar {
    let mut bar = Bar::new(tab());
    bar.asked = Some(bar.query.clone());
    bar
}

/// A console with the keys and the bar open over it.
fn open() -> State {
    let mut state = State::default();
    assert_eq!(tab().environment(), &state.view.hosts.environment);
    state.view.content.windows.open_tab(tab());
    state.view.content.focus = Area::Console;
    state.terminals.0.borrow_mut().search = Some(Bar::new(tab()));
    state
}

#[test]
fn what_is_typed_composed_or_pasted_goes_to_the_field_alone() {
    let state = open();
    let ctx = egui::Context::default();
    let typed = vec![
        press(Key::A, Modifiers::NONE),
        Event::Text("a".into()),
        Event::Ime(egui::ImeEvent::Commit("検索".into())),
        Event::Paste("rm -rf".into()),
        press(Key::Q, Modifiers::CTRL),
    ];
    let mut events = typed.clone();
    let hub = &state.terminals;
    assert!(hub.search_events(&ctx, &state.view, &mut events));
    assert_eq!(
        events, typed,
        "left for egui, and for nothing of the window"
    );
    assert!(ctx.memory(|m| m.has_focus(field())));
}

#[test]
fn escape_closes_the_bar_and_what_follows_it_reaches_nothing() {
    let state = open();
    let ctx = egui::Context::default();
    let mut events = vec![
        press(Key::Escape, Modifiers::NONE),
        press(Key::X, Modifiers::NONE),
        Event::Text("x".into()),
    ];
    let hub = &state.terminals;
    assert!(hub.search_events(&ctx, &state.view, &mut events));
    assert!(events.is_empty());
    assert!(hub.0.borrow().search.is_none());
    assert!(!ctx.memory(|m| m.has_focus(field())));
    assert!(!hub.search_events(&ctx, &state.view, &mut vec![]));
}

#[test]
fn the_field_gives_the_keys_up_when_something_else_has_them() {
    let mut state = open();
    state.view.content.focus = Area::Sidebar;
    let ctx = egui::Context::default();
    ctx.memory_mut(|m| m.request_focus(field()));
    let mut events = vec![press(Key::J, Modifiers::NONE)];
    let hub = &state.terminals;
    assert!(!hub.search_events(&ctx, &state.view, &mut events));
    assert_eq!(events.len(), 1);
    assert!(!ctx.memory(|m| m.has_focus(field())));
    assert!(hub.0.borrow().search.is_some(), "the matches stay marked");
}

#[test]
fn enter_steps_once_the_text_was_looked_for() {
    let now = Instant::now();
    let mut events = vec![
        press(Key::Enter, Modifiers::NONE),
        press(Key::Enter, Modifiers::SHIFT),
        press(Key::Tab, Modifiers::NONE),
    ];
    let mut bar = asked();
    let (_, steps, _) = bar.keys(&mut events, now);
    assert_eq!(steps, [true, false]);
    assert!(events.is_empty());
    bar.query.text = "new".into();
    let (_, steps, _) = bar.keys(&mut vec![press(Key::Enter, Modifiers::NONE)], now);
    assert!(steps.is_empty());
    assert_eq!(bar.due, Some(now));
}

#[test]
fn alt_turns_the_options_and_types_no_letter() {
    let mut bar = asked();
    let mut events = vec![
        press(Key::C, Modifiers::ALT),
        Event::Text("c".into()),
        press(Key::R, Modifiers::ALT),
        Event::Text("r".into()),
        Event::Text("c".into()),
    ];
    bar.keys(&mut events, Instant::now());
    assert_eq!(events, [Event::Text("c".into())]);
    assert!(bar.query.regex && !bar.query.ignore_case);
    assert!(bar.written());
}

#[test]
fn the_count_says_where_the_match_is_and_when_there_are_more() {
    let found = |count, at, more, done| Found {
        count,
        at,
        more,
        done,
        ..Found::default()
    };
    for (found, text, said) in [
        (found(0, None, false, true), "", ""),
        (found(0, None, false, false), "x", "…"),
        (found(0, None, false, true), "x", "No matches"),
        (found(12, Some(3), false, true), "x", "3/12"),
        (found(10_000, Some(1), true, true), "x", "1/10000+"),
    ] {
        assert_eq!(count(&found, text), said);
    }
    let failed = Found {
        error: Some("Unclosed group".into()),
        done: true,
        ..Found::default()
    };
    assert_eq!(count(&failed, "("), "");
    assert_eq!(said(&failed), Some(("Unclosed group", true)));
}
