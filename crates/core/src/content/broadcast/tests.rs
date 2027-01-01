use super::*;
use crate::content::{Axis, Content};
use crate::scenario::Scenario;
use crate::testing::{here, listed, shell, snapshot};

fn terminal(id: u128) -> Tab {
    Tab::Terminal(here(), id)
}

fn pair() -> ViewState {
    let mut listing = listed();
    for id in 1..=6 {
        let mut t = shell(id, "/r");
        match id {
            3 => t.program = TerminalProgram::Neovim,
            4 => t.exit = Some(0),
            5 => t.program = TerminalProgram::Command,
            _ => {}
        }
        listing = listing.terminal(t);
    }
    let mut v = Scenario::new()
        .event(snapshot().listed(listing))
        .state()
        .clone();
    let w = &mut v.content.windows;
    *w = Content::default();
    w.open_tab(terminal(6));
    w.open_tab(terminal(1));
    w.split(Axis::Row, terminal(2));
    v.content.focus = Area::Console;
    toggle(&mut v);
    assert!(enabled(&v));
    v
}

#[test]
fn broadcast_only_between_visible_running_shells_never_from_an_agent_or_editor() {
    let mut v = pair();
    for other in [
        terminal(3),
        terminal(4),
        terminal(5),
        Tab::Session(here(), "a".into()),
    ] {
        v.content.windows.split(Axis::Row, other);
        assert_eq!(targets(&v), [&terminal(1), &terminal(2)]);
        assert!(!accepts_input(&v));
    }
    v.content.windows.reveal(&terminal(1));
    assert!(accepts_input(&v));
    v.console.reading = true;
    assert!(!accepts_input(&v));
    v.console.reading = false;
    v.floating.focused = true;
    assert!(!accepts_input(&v));
    v.floating.focused = false;
    v.content.focus = Area::Prompt;
    assert!(!accepts_input(&v));
}

#[test]
fn broadcast_disarms_once_on_zoom_tab_change_or_loss_of_a_shell() {
    for change in [
        Content::toggle_zoom,
        Content::close_window,
        Content::only,
        Content::to_new_tab,
    ] {
        let mut v = pair();
        change(&mut v.content.windows);
        assert!(!settle(&mut v).is_empty());
        assert!(!enabled(&v));
        assert!(settle(&mut v).is_empty());
        toggle(&mut v);
        assert!(!enabled(&v));
    }
}

#[test]
fn broadcast_does_not_follow_another_group_or_tab_even_with_two_shells() {
    let mut v = pair();
    v.content.layouts.shown_of = Some(TabGroup::Scratch("another".into()));
    settle(&mut v);
    assert!(!enabled(&v));
    let mut v = pair();
    v.content.windows.reveal(&terminal(6));
    v.content.windows.split(Axis::Row, terminal(1));
    settle(&mut v);
    assert!(!enabled(&v));
}

#[test]
fn broadcast_pauses_under_an_overlay_and_disarms_when_a_shell_exits_or_the_host_disappears() {
    let mut v = pair();
    v.overlays.adding = true;
    assert!(!accepts_input(&v));
    v.overlays.adding = false;
    assert!(accepts_input(&v));
    let work = v.hosts.own_mut().work.as_mut().unwrap();
    let listed = work.tree.listed.as_mut().unwrap();
    listed
        .terminals
        .iter_mut()
        .find(|t| t.id == 2)
        .unwrap()
        .exit = Some(0);
    assert_eq!(targets(&v), [&terminal(1)]);
    settle(&mut v);
    assert!(!enabled(&v));

    let mut v = pair();
    v.hosts.own_mut().work = None;
    settle(&mut v);
    assert!(!enabled(&v));
}
