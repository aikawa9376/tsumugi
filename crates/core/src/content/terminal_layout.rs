//! Commands addressed to panes in this window, including layouts put away.

use super::{Area, Content, Dir, Preset, Tab, broadcast};
use crate::{effect::Effect, floating, state::ViewState};
use tsumugi_model::{EnvironmentId, TerminalResourceId};
use tsumugi_protocol::{LayoutAction, LayoutPane, LayoutPreset, SplitDirection};

#[cfg(test)]
mod tests;

pub(crate) fn run(
    state: &mut ViewState,
    environment: EnvironmentId,
    call: u64,
    terminal: TerminalResourceId,
    action: LayoutAction,
) -> Vec<Effect> {
    let recipients = broadcast::enabled(state).then(|| {
        broadcast::targets(state)
            .into_iter()
            .cloned()
            .collect::<Vec<_>>()
    });
    let result = apply(state, &environment, terminal, action);
    let mut effects = vec![Effect::LayoutResult {
        environment,
        call,
        result,
    }];
    if let Some(before) = recipients {
        let after = broadcast::targets(state);
        if after.len() != before.len() || after.iter().any(|t| !before.contains(t)) {
            effects.extend(broadcast::disarm(state));
        }
    }
    effects
}

fn lookup(
    state: &ViewState,
    env: &EnvironmentId,
    resource: TerminalResourceId,
) -> Result<(Tab, bool), String> {
    let terminal = crate::tree::terminals(state.hosts.work(env))
        .iter()
        .find(|t| t.resource_id == resource)
        .ok_or_else(|| format!("no terminal resource {resource}"))?;
    Ok((
        Tab::Terminal(env.clone(), terminal.id),
        state.floating.is_floating(env, terminal),
    ))
}

fn apply(
    state: &mut ViewState,
    env: &EnvironmentId,
    terminal: TerminalResourceId,
    action: LayoutAction,
) -> Result<(), String> {
    let (tab, floating) = lookup(state, env, terminal)?;
    if let LayoutAction::Show { focus } = action {
        return show(state, tab, floating, focus);
    }
    if floating {
        return Err("a floating terminal has no split layout".into());
    }
    let target = match &action {
        LayoutAction::Split { beside, .. } => {
            if state.content.shows_in_any_layout(&tab) {
                return Err("the new terminal is already open".into());
            }
            match beside {
                Some(LayoutPane::Terminal(id)) => {
                    let (anchor, floating) = lookup(state, env, *id)?;
                    if floating {
                        return Err("cannot split beside a floating terminal".into());
                    }
                    anchor
                }
                Some(LayoutPane::Session(id)) => Tab::Session(env.clone(), id.clone()),
                None => state
                    .content
                    .active()
                    .cloned()
                    .ok_or("no pane is selected")?,
            }
        }
        _ => tab.clone(),
    };
    let view = &mut state.content;
    if !view.shows_in_any_layout(&target) {
        return Err("the requested pane is not open in this window".into());
    }
    if matches!(action, LayoutAction::Zoom { on: true })
        && view.marked_window().is_some()
        && view.active() != Some(&target)
        && view
            .windows
            .current()
            .is_some_and(|t| t.windows().iter().any(|w| w.shows == target))
    {
        return Err("zoom would hide the pane receiving input".into());
    }

    let edit = |windows: &mut Content<Tab>| {
        if !windows.shows_anywhere(&target) {
            return;
        }
        match &action {
            LayoutAction::Split { direction, .. } => {
                let side = match direction {
                    SplitDirection::Right => Dir::Right,
                    SplitDirection::Down => Dir::Down,
                };
                windows.split_at(&target, side, tab.clone());
            }
            LayoutAction::Zoom { on } => windows.zoom_at(&target, *on),
            LayoutAction::Arrange { preset } => windows.arrange_at(
                &target,
                match preset {
                    LayoutPreset::Tall => Some(Preset::Tall),
                    LayoutPreset::Fat => Some(Preset::Fat),
                    LayoutPreset::Grid => Some(Preset::Grid),
                    LayoutPreset::Equal => None,
                },
            ),
            LayoutAction::Show { .. } => unreachable!(),
        }
    };
    if view.windows.shows_anywhere(&target) {
        edit(&mut view.windows);
    } else {
        view.layouts.edit(edit);
    }
    Ok(())
}

fn show(state: &mut ViewState, tab: Tab, floating: bool, focus: bool) -> Result<(), String> {
    if focus && state.content.focus == Area::Prompt && !state.floating.focused {
        return Err("the prompt is receiving input".into());
    }
    if floating {
        let Tab::Terminal(env, id) = &tab else {
            unreachable!()
        };
        if floating::environment(state) != *env {
            return Err("the floating panel shows another environment".into());
        }
        if !focus && state.floating.focused && floating::shown(state).as_ref() != Some(&tab) {
            return Err("another floating shell is receiving input".into());
        }
        floating::show_shell(state, env.clone(), *id, focus);
        return Ok(());
    }
    if focus {
        floating::blur(state);
    }
    let view = &mut state.content;
    if !focus
        && (view.marked_window().is_some() || view.focus == Area::Prompt || state.floating.focused)
    {
        if !view.shows_in_any_layout(&tab) {
            view.windows.open_behind(tab);
        } else if view.active() != Some(&tab) {
            view.windows.zoom_at(&tab, false);
        }
        return Ok(());
    }
    view.find_live(&tab);
    view.windows.open(tab);
    if focus {
        super::focus(view, Area::Console);
    }
    Ok(())
}
