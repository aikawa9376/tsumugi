use super::*;
use crate::content::{Axis, Content};
use tsumugi_model::EnvironmentId;

#[test]
fn osc7_distinguishes_remote_hosts_and_decodes_utf8_once() {
    for host in ["", "localhost", "BOX"] {
        let uri = format!("file://{host}/a%20b/%E7%8C%AB+%2520");
        assert_eq!(
            Directory::parse(&uri, Some("box")),
            Some(Directory::Local("/a b/猫+%20".into()))
        );
    }
    assert_eq!(
        Directory::parse("file://box.example/a%20b", Some("box")),
        Some(Directory::Remote {
            host: "box.example".into(),
            path: "/a b".into()
        })
    );
    assert!(matches!(
        Directory::parse("file://box/a", None),
        Some(Directory::Remote { .. })
    ));
    for bad in [
        "https://box/a",
        "file://box",
        "file:///a%00b",
        "file:///%ff",
        "file:///%2",
        "file:////server/share",
    ] {
        assert_eq!(Directory::parse(bad, None), None);
    }
}

#[test]
fn attention_belongs_to_the_unfocused_terminal_even_under_zoom() {
    let env = EnvironmentId::new("here");
    let a = Tab::Terminal(env.clone(), 1);
    let b = Tab::Terminal(env.clone(), 2);
    let agent = Tab::Session(env, "agent".into());
    let mut windows = Content::default();
    windows.open(a.clone());
    windows.split(Axis::Row, b.clone());
    windows.toggle_zoom();
    let mut signals = TerminalSignals::default();
    signals.alert(&agent);
    signals.alert(&a);
    signals.alert(&b);
    signals.focus(&b);
    assert!(signals.marked(windows.current().unwrap()));
    windows.open_tab(agent);
    assert!(!signals.marked(windows.current().unwrap()));
    let split = windows.tabs().iter().find(|t| t.zoomed()).unwrap();
    signals.focus(&a);
    assert!(!signals.marked(split));
    signals.alert(&b);
    assert!(signals.marked(split));
    signals.focus(&b);
    assert!(!signals.marked(split));
}

#[test]
fn a_background_window_keeps_the_selected_terminal_unread_until_focus_returns() {
    let mut view = crate::state::ViewState::default();
    let tab = Tab::Terminal(view.hosts.environment.clone(), 1);
    view.content.windows.open(tab.clone());
    view.content.focus = crate::content::Area::Console;
    view.chrome.focused = false;
    view.content.terminal_signals.alert(&tab);
    clear_focused(&mut view);
    assert!(
        view.content
            .terminal_signals
            .marked(view.content.windows.current().unwrap())
    );
    view.chrome.focused = true;
    clear_focused(&mut view);
    assert!(
        !view
            .content
            .terminal_signals
            .marked(view.content.windows.current().unwrap())
    );
}

#[test]
fn only_independent_terminals_follow_titles_and_short_folders() {
    let env = EnvironmentId::new("here");
    let tab = Tab::Terminal(env.clone(), 1);
    let mut signals = TerminalSignals::default();
    let shell = tsumugi_model::testing::shell(1, "/r");
    assert_eq!(signals.name(&env, &shell), shell.name);
    signals.set_cwd(&tab, "file://box/home/me/src", None);
    assert_eq!(signals.name(&env, &shell), "box:~/src");
    signals.set_title(&Tab::Session(env.clone(), "a".into()), "spinner".into());
    assert!(signals.titles.is_empty());
    signals.set_title(&tab, "build".into());
    assert_eq!(signals.name(&env, &shell), "build");
    let mut named = shell.clone();
    named.name_given = true;
    assert_eq!(signals.name(&env, &named), named.name);
    signals.set_cwd(&tab, "file:///work/project/src", None);
    signals.set_title(&tab, String::new());
    assert_eq!(signals.name(&env, &shell), "project/src");
}
