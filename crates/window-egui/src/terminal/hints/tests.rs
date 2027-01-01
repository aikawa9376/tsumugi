use super::*;
use tsumugi_model::Key;

fn grid(text: &[u8]) -> felis_grid::Grid {
    let mut grid = felis_grid::Grid::new(4, 40);
    felis_vt::Parser::new().advance(&mut grid, text);
    grid
}

fn mode(grid: &felis_grid::Grid, action: HintAction) -> Mode {
    Mode {
        tab: Tab::Terminal(EnvironmentId::default(), 1),
        action,
        items: items(grid.screen(), action, |text| {
            links::resolve(text, Some(Path::new("/w")), |path| {
                path != Path::new("/w/gone.rs")
            })
        }),
        typed: String::new(),
    }
}

#[test]
fn home_row_labels_are_short_and_prefix_free() {
    assert_eq!(labels(4), ["a", "s", "d", "f"]);
    assert_eq!(labels(0).len(), 0);
    assert_eq!(labels(27)[24..], ["n", "ma", "ms"]);
    for n in [26, 27, 52, 100, 676] {
        let mut keys = labels(n);
        assert_eq!(keys.len(), n);
        keys.sort();
        assert!(keys.iter().all(|key| key.len() <= 2));
        assert!(keys.windows(2).all(|pair| !pair[1].starts_with(&pair[0])));
    }
    assert_eq!(labels(1000).len(), 676);
}

#[test]
fn the_lowest_hit_has_the_first_label_and_the_same_text_shares_one() {
    let grid = grid(b"a.rs:3 b.rs\r\ngone.rs a.rs:3\r\nhttps://x.org");
    let mode = mode(&grid, HintAction::Open);
    let found = mode
        .items
        .iter()
        .map(|i| (i.hit.text.as_str(), i.label.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        found,
        [
            ("https://x.org", "a"),
            ("a.rs:3", "s"),
            ("b.rs", "d"),
            ("a.rs:3", "s")
        ]
    );
}

#[test]
fn a_remote_path_is_no_target_to_open() {
    let grid = grid(b"src/a.rs:3 58115fc4 1234567");
    let found = |action| {
        items(grid.screen(), action, |text| {
            links::resolve(text, None, |_| panic!())
        })
        .into_iter()
        .map(|i| i.hit.text)
        .collect::<Vec<_>>()
    };
    assert_eq!(found(HintAction::Open), ["58115fc4"]);
    assert_eq!(found(HintAction::Copy), ["58115fc4", "src/a.rs:3"]);
}

#[test]
fn a_label_is_chosen_and_any_other_key_ends_the_choice() {
    let grid = grid(b"a.rs b.rs");
    let shown = || mode(&grid, HintAction::Copy);
    assert_eq!(shown().press(&Key::new("s")), Step::Choose(1));
    for key in ["Escape", "x", "A", "1", "ArrowUp"] {
        assert_eq!(shown().press(&Key::new(key)), Step::End, "{key}");
    }
    assert_eq!(shown().press(&Key::new("a").ctrl()), Step::End);
    let mut two = shown();
    two.items[0].label = "ma".into();
    assert_eq!(two.press(&Key::new("m")), Step::Wait);
    assert_eq!(two.press(&Key::new("a")), Step::Choose(0));
}

#[test]
fn a_label_lasts_as_long_as_its_text() {
    let mut grid = grid(b"a.rs\r\nb.rs\r\nworking");
    let mut mode = mode(&grid, HintAction::Open);
    let mut parser = felis_vt::Parser::new();
    parser.advance(&mut grid, b"\rwaiting");
    assert!(mode.keep(grid.screen()));
    assert_eq!(mode.items.len(), 2);
    parser.advance(&mut grid, b"\x1b[2;1Hnone");
    assert!(mode.keep(grid.screen()));
    assert_eq!(mode.items.len(), 1);
    parser.advance(&mut grid, b"\x1b[4;1H\n");
    assert!(!mode.keep(grid.screen()));
}

#[test]
fn nothing_typed_or_pasted_passes_the_labels() {
    let grid = grid(b"a.rs b.rs");
    let hub = Hub::default();
    let key = |name| Msg::Key {
        key: Key::new(name),
        probe: Box::default(),
    };
    assert!(hub.hint_key(&key("a")).is_none());
    let show = || hub.0.borrow_mut().hints = Some(mode(&grid, HintAction::Insert));
    show();
    assert_eq!(hub.hint_key(&key("x")).map(|m| m.len()), Some(0));
    assert!(hub.hint_key(&key("a")).is_none());
    show();
    assert!(matches!(
        hub.hint_key(&key("s")).as_deref(),
        Some([Msg::Text { text, pasted: true }]) if text == "a.rs"
    ));
    show();
    let mut events = vec![Event::Paste("rm".into()), Event::PointerGone];
    hub.hint_events(&mut events);
    assert_eq!(events, [Event::PointerGone]);
    assert!(hub.0.borrow().hints.is_none());
}
