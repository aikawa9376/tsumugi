use super::*;
use crate::content::{Content, Opening};
use crate::testing::here;

#[test]
fn a_mixed_tab_keeps_its_split_focus_and_relative_paths() {
    let mut windows = Content::default();
    let shell = Tab::Terminal(here(), 1);
    windows.open_tab(shell.clone());
    windows.open_in(Tab::Terminal(here(), 2), Opening::Split(Axis::Row));
    windows.open_in(
        Tab::Viewer(here(), "/p/file".into()),
        Opening::Split(Axis::Column),
    );
    let mut tab = windows.current().unwrap().clone();
    let Node::Split(_, parts) = &mut tab.root else {
        panic!()
    };
    parts[0].0 = 0.3;
    parts[1].0 = 0.7;
    let mut signals = TerminalSignals::default();
    signals.set_cwd(&shell, "file:///p/src", None);
    let terminals = [
        TerminalSession {
            id: 1,
            cwd: "/p".into(),
            ..Default::default()
        },
        TerminalSession {
            id: 2,
            cwd: "/p".into(),
            program: TerminalProgram::Neovim,
            file: Some("/p/src/main.rs".into()),
            ..Default::default()
        },
    ];
    let (body, skipped) = capture(&tab, &Place::at(&here(), "/p"), &terminals, &signals).unwrap();
    assert!(skipped.is_empty());
    let kept = &body.tabs[0];
    assert_eq!(kept.focus, 1);
    let TemplateNode::Split(TemplateAxis::Row, parts) = &kept.root else {
        panic!()
    };
    assert_eq!(parts[0].0, 0.3);
    let panes = kept.root.panes();
    assert_eq!(panes[0].cwd, Path::new("src"));
    assert_eq!(panes[1].file.as_deref(), Some(Path::new("src/main.rs")));
    assert!(capture(&tab, &Place::at(&here(), "/else"), &terminals, &signals).is_err());
}

#[test]
fn a_command_must_be_a_whole_shell_line_or_is_reported_and_left_out() {
    let mut windows = Content::default();
    windows.open_tab(Tab::Session(here(), "s".into()));
    let place = Place::at(&here(), "/p");
    let signals = TerminalSignals::default();
    assert!(capture(windows.current().unwrap(), &place, &[], &signals).is_err());
    windows.open_in(Tab::Terminal(here(), 1), Opening::Split(Axis::Column));
    windows.open_in(Tab::Terminal(here(), 2), Opening::Split(Axis::Row));
    let script = "cd 'a b'\necho 日本語";
    let good = TerminalSession {
        id: 1,
        program: TerminalProgram::Command,
        cwd: "/p".into(),
        command: tsumugi_model::shell_line("pwsh", script),
        ..Default::default()
    };
    let other = TerminalSession {
        id: 2,
        name: "custom".into(),
        command: vec!["make".into()],
        ..good.clone()
    };
    let (body, skipped) =
        capture(windows.current().unwrap(), &place, &[good, other], &signals).unwrap();
    assert_eq!(skipped, ["custom"]);
    assert_eq!(body.tabs[0].root.panes()[0].script.as_deref(), Some(script));
}
