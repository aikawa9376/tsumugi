use super::*;
use crate::content::{Axis, broadcast, worktrees::TabGroup};
use crate::msg::Msg;
use crate::scenario::Scenario;
use crate::testing::{here, listed, session, shell, snapshot};
use tsumugi_protocol::{Event, LayoutPreset};

fn command(terminal: TerminalResourceId, action: LayoutAction) -> Event {
    Event::Layout {
        call: 7,
        terminal,
        action,
    }
}

fn tab(id: u128) -> Tab {
    Tab::Terminal(here(), id)
}

#[test]
fn split_after_listing_keeps_the_prompt_and_opens_the_terminal_only_once() {
    let t = shell(1, "/r");
    let id = t.resource_id;
    let request = command(
        id,
        LayoutAction::Split {
            direction: SplitDirection::Right,
            beside: Some(LayoutPane::Session("a".into())),
        },
    );
    let run = Scenario::new()
        .event(snapshot().listed(listed().session(session("a")).terminal(t)))
        .send(Msg::ShowSession(here(), "a".into()))
        .send(Msg::Focus(Area::Prompt))
        .event(request.clone());
    assert!(run.last_effects().contains(&Effect::LayoutResult {
        environment: here(),
        call: 7,
        result: Ok(())
    }));
    let run = run.event(request);
    let view = &run.state().content;
    assert_eq!(view.focus, Area::Prompt);
    assert_eq!(view.active(), Some(&Tab::Session(here(), "a".into())));
    assert_eq!(view.windows.current().unwrap().windows().len(), 2);
    assert_eq!(view.windows.tabs_showing(&tab(1)).len(), 1);
}

#[test]
fn show_behind_the_prompt_and_refuse_a_missing_terminal() {
    let t = shell(1, "/r");
    let id = t.resource_id;
    let run = Scenario::new()
        .event(snapshot().listed(listed().session(session("a")).terminal(t)))
        .send(Msg::ShowSession(here(), "a".into()))
        .send(Msg::Focus(Area::Prompt))
        .event(command(id, LayoutAction::Show { focus: false }));
    assert_eq!(run.state().content.focus, Area::Prompt);
    assert_eq!(
        run.state().content.active(),
        Some(&Tab::Session(here(), "a".into()))
    );
    assert!(run.state().content.windows.shows_anywhere(&tab(1)));
    let run = run.event(command(
        TerminalResourceId::new(),
        LayoutAction::Zoom { on: true },
    ));
    assert!(
        run.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::LayoutResult { result: Err(_), .. }))
    );
}

#[test]
fn floating_show_selects_the_shell_and_only_focus_takes_the_keys() {
    let mut t = shell(2, "/r");
    t.floating = true;
    let id = t.resource_id;
    let mut other = shell(1, "/r");
    other.floating = true;
    let run = Scenario::new()
        .event(snapshot().listed(listed().terminal(other).terminal(t)))
        .with_state(|v| v.content.focus = Area::Sidebar)
        .event(command(id, LayoutAction::Show { focus: false }));
    assert_eq!(floating::shown(run.state()), Some(tab(2)));
    assert!(run.state().floating.open && !run.state().floating.focused);
    for action in [
        LayoutAction::Zoom { on: true },
        LayoutAction::Arrange {
            preset: LayoutPreset::Tall,
        },
    ] {
        let mut state = run.state().clone();
        assert!(apply(&mut state, &here(), id, action).is_err());
    }
    let run = run.event(command(id, LayoutAction::Show { focus: true }));
    assert!(run.state().floating.focused);
}

#[test]
fn splits_and_arrangements_in_a_parked_group_do_not_switch_groups() {
    let a = shell(1, "/r");
    let b = shell(2, "/r");
    let (first, second) = (a.resource_id, b.resource_id);
    let mut state = Scenario::new()
        .event(snapshot().listed(listed().terminal(a).terminal(b)))
        .state()
        .clone();
    let group = TabGroup::Scratch("away".into());
    state
        .content
        .layouts
        .away_for(group.clone())
        .open_tab(tab(1));
    let before = state.content.windows.clone();
    apply(
        &mut state,
        &here(),
        second,
        LayoutAction::Split {
            direction: SplitDirection::Down,
            beside: Some(LayoutPane::Terminal(first)),
        },
    )
    .unwrap();
    apply(
        &mut state,
        &here(),
        second,
        LayoutAction::Arrange {
            preset: LayoutPreset::Tall,
        },
    )
    .unwrap();
    assert_eq!(state.content.windows, before);
    let away = state.content.layouts.away_for(group);
    assert_eq!(away.focused(), Some(&tab(1)));
    assert_eq!(away.current().unwrap().windows()[0].shows, tab(2));
}

#[test]
fn layout_zoom_disarms_broadcast_and_zoom_off_is_idempotent() {
    let a = shell(1, "/r");
    let b = shell(2, "/r");
    let id = b.resource_id;
    let run = Scenario::new()
        .event(snapshot().listed(listed().terminal(a).terminal(b)))
        .with_state(|v| {
            v.content.windows.open_tab(tab(1));
            v.content.windows.split(Axis::Row, tab(2));
            v.content.focus = Area::Console;
            broadcast::toggle(v);
        });
    assert!(broadcast::enabled(run.state()));
    let run = run.event(command(id, LayoutAction::Zoom { on: true }));
    assert!(!broadcast::enabled(run.state()));
    let mut run = run;
    for on in [true, false, false] {
        run = run.event(command(id, LayoutAction::Zoom { on }));
        assert_eq!(run.state().content.windows.current().unwrap().zoomed(), on);
    }
}

#[test]
fn a_split_never_adds_a_recipient_to_armed_broadcast() {
    let third = shell(3, "/r");
    let id = third.resource_id;
    let run = Scenario::new()
        .event(
            snapshot().listed(
                listed()
                    .terminal(shell(1, "/r"))
                    .terminal(shell(2, "/r"))
                    .terminal(third),
            ),
        )
        .with_state(|v| {
            v.content.windows.open_tab(tab(1));
            v.content.windows.split(Axis::Row, tab(2));
            v.content.focus = Area::Console;
            broadcast::toggle(v);
        })
        .event(command(
            id,
            LayoutAction::Split {
                direction: SplitDirection::Right,
                beside: None,
            },
        ));
    assert!(!broadcast::enabled(run.state()));
    assert_eq!(run.state().content.active(), Some(&tab(2)));
}

#[test]
fn show_in_the_sidebar_reveals_an_existing_tab_and_focus_hands_it_the_keys() {
    let t = shell(1, "/r");
    let id = t.resource_id;
    let run = Scenario::new()
        .event(snapshot().listed(listed().terminal(t).terminal(shell(2, "/r"))))
        .with_state(|v| {
            v.content.windows.open_tab(tab(1));
            v.content.windows.open_tab(tab(2));
            v.content.focus = Area::Sidebar;
        })
        .event(command(id, LayoutAction::Show { focus: false }));
    assert_eq!(run.state().content.active(), Some(&tab(1)));
    assert_eq!(run.state().content.focus, Area::Sidebar);
    let run = run.event(command(id, LayoutAction::Show { focus: true }));
    assert_eq!(run.state().content.focus, Area::Console);
    assert_eq!(run.state().content.windows.tabs_showing(&tab(1)).len(), 1);
}
