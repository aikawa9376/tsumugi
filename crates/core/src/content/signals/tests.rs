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
