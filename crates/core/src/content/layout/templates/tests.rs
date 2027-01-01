use super::*;
use crate::content::Opening;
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
    tab.title = Some("work".into());
    let mut signals = TerminalSignals::default();
    signals.set_cwd(&shell, "file:///p/src", None);
    let terminals = [
        TerminalSession {
            id: 1,
            cwd: "/p".into(),
            name: "server".into(),
            name_given: true,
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
    assert_eq!(kept.title.as_deref(), Some("work"));
    let TemplateNode::Split(TemplateAxis::Row, parts) = &kept.root else {
        panic!()
    };
    assert_eq!(parts[0].0, 0.3);
    let panes = kept.root.panes();
    assert_eq!(panes[0].cwd, Path::new("src"));
    assert!(panes[0].name_given && !panes[1].name_given);
    assert_eq!(panes[0].name.as_deref(), Some("server"));
    assert!(panes[1].name.is_none());
    assert_eq!(panes[1].file.as_deref(), Some(Path::new("src/main.rs")));
    assert!(capture(&tab, &Place::at(&here(), "/else"), &terminals, &signals).is_err());
    for away in ["file://elsewhere/srv", "file:///tmp"] {
        signals.set_cwd(&shell, away, None);
        let (body, _) = capture(&tab, &Place::at(&here(), "/p"), &terminals, &signals).unwrap();
        assert_eq!(body.tabs[0].root.panes()[0].cwd, Path::new(""));
    }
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

fn three() -> TemplateTab {
    let pane = TemplateNode::Pane(Default::default());
    TemplateTab {
        title: Some("work".into()),
        focus: 2,
        root: TemplateNode::Split(
            TemplateAxis::Row,
            vec![
                (0.3, pane.clone()),
                (
                    0.7,
                    TemplateNode::Split(
                        TemplateAxis::Column,
                        vec![(0.6, pane.clone()), (0.4, pane)],
                    ),
                ),
            ],
        ),
    }
}

#[test]
fn a_batch_reserves_each_name_before_the_next() {
    let panes = starts(
        &three(),
        &[TerminalSession {
            name: "shell".into(),
            ..Default::default()
        }],
    );
    assert_eq!(
        panes
            .iter()
            .map(|p| p.name.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["shell-2", "shell-3", "shell-4"]
    );
}

#[test]
fn a_layout_opens_once_with_shares_and_focus_and_closes_around_failed_panes() {
    let mut windows = Content::default();
    let place = Place::at(&here(), "/p");
    windows.add_layout(&place, &three(), &[None, None, None]);
    assert!(windows.is_empty());
    windows.add_layout(&place, &three(), &[Some(9), Some(7), Some(3)]);
    assert_eq!(windows.tabs().len(), 1);
    let tab = windows.current().unwrap();
    assert_eq!(tab.focused().shows, Tab::Terminal(here(), 3));
    assert_eq!(tab.rects()[1].1.height, 0.6);
    assert_eq!(tab.shown_title(), Some("work"));
    windows.add_layout(&place, &three(), &[Some(8), None, Some(1)]);
    let tab = windows.current().unwrap();
    assert_eq!(tab.windows().len(), 2);
    assert_eq!(tab.rects()[0].1.width, 0.3);
    assert_eq!(tab.focused().shows, Tab::Terminal(here(), 1));
}

#[test]
fn leaving_the_group_during_startup_keeps_the_new_tab_in_its_own_group() {
    let mut state = crate::state::ViewState::default();
    let place = Place::at(&here(), "/p");
    state.content.go_to_place(place.clone());
    let batch = LayoutBatch::new(&state, place.clone(), three());
    state.content.go_to_place(Place::at(&here(), "/else"));
    state
        .content
        .windows
        .open_tab(Tab::Session(here(), "active".into()));
    batch.finish(&mut state, &[Some(7), None, None]);
    assert_eq!(
        state.content.windows.focused(),
        Some(&Tab::Session(here(), "active".into()))
    );
    state.content.go_to_place(place);
    assert_eq!(
        state.content.windows.focused(),
        Some(&Tab::Terminal(here(), 7))
    );
}
