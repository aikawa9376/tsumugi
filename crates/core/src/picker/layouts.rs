//! Saved terminal layouts in the worktree selected when the list opens.
use super::{ListState, Picking, close, commands, either};
use crate::actions::Action;
use crate::content::{self, LayoutBatch};
use crate::effect::Effect;
use crate::host::{Hosts, Link};
use crate::state::ViewState;
use crate::tree::{self, Place};
use tsumugi_model::{Key, LayoutTemplate, SessionId, TerminalProgram};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq)]
pub struct Layouts {
    pub place: Place,
    pub list: ListState,
    pub stage: Stage,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    List,
    Name {
        layout: LayoutTemplate,
        source: Place,
        error: Option<String>,
    },
    Delete(LayoutTemplate),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    Open(Box<LayoutBatch>),
    Save {
        place: Place,
        layout: LayoutTemplate,
    },
    Delete {
        place: Place,
        id: String,
    },
}

pub fn preview(layout: &LayoutTemplate) -> String {
    layout
        .body
        .tabs
        .iter()
        .flat_map(|tab| tab.root.panes())
        .map(|p| {
            let program = match p.program {
                TerminalProgram::Shell => "Shell".to_owned(),
                TerminalProgram::Neovim => p.file.as_ref().map_or_else(
                    || "Neovim".into(),
                    |file| format!("Neovim  {}", file.display()),
                ),
                TerminalProgram::Command => {
                    format!("Command\n{}", p.script.as_deref().unwrap_or_default())
                }
            };
            format!("./{}  ·  {program}", p.cwd.display())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn rows<'a>(list: &Layouts, hosts: &'a Hosts) -> Vec<&'a LayoutTemplate> {
    let project = commands::project(hosts, &list.place);
    let query = list.list.query.to_lowercase();
    let Some(work) = hosts.work(&list.place.environment) else {
        return vec![];
    };
    work.tree
        .layout_templates
        .iter()
        .filter(|layout| {
            if layout.project != project || layout.validate().is_err() {
                return false;
            }
            let text = format!("{}\n{}", layout.label, preview(layout)).to_lowercase();
            query.split_whitespace().all(|w| text.contains(w))
        })
        .collect()
}

fn worktree(hosts: &Hosts, mut place: Place) -> Place {
    let listed = tree::listed(hosts.work(&place.environment));
    if let Some(root) = tsumugi_model::innermost(
        listed.worktrees().map(|w| &w.worktree.path),
        &place.worktree,
    ) {
        place.worktree = root.clone();
    }
    place
}

pub(crate) fn open(state: &mut ViewState) -> Vec<Effect> {
    state.overlays.menu = None;
    let place = worktree(&state.hosts, crate::local_issues::chosen_place(state));
    if !matches!(state.hosts.get(&place.environment).map(|h|&h.link),Some(Link::Ready{version}) if *version>=tsumugi_protocol::LAYOUT_TEMPLATES)
    {
        return vec![Effect::Notice(
            "Update the work machine to use saved layouts".into(),
        )];
    }
    state.picker.open = Some(Picking::Layouts(Layouts {
        place,
        list: ListState::default(),
        stage: Stage::List,
    }));
    vec![]
}

pub(super) fn choose(state: &mut ViewState, at: usize) -> Vec<Effect> {
    let Some(Picking::Layouts(list)) = &state.picker.open else {
        return vec![];
    };
    if list.stage != Stage::List {
        return vec![];
    }
    let Some(layout) = rows(list, &state.hosts).get(at).copied() else {
        return vec![];
    };
    let batch = LayoutBatch::new(state, list.place.clone(), layout.body.tabs[0].clone());
    close(&mut state.picker);
    vec![Effect::Layout(Do::Open(Box::new(batch)))]
}

pub(crate) fn name(state: &mut ViewState, text: String) -> Vec<Effect> {
    if let Some(Picking::Layouts(Layouts {
        stage: Stage::Name { layout, error, .. },
        ..
    })) = &mut state.picker.open
    {
        layout.label = text;
        *error = None;
    }
    vec![]
}

pub(super) fn press(state: &mut ViewState, key: &Key) -> Vec<Effect> {
    let action = commands::overlay_action(state, key);
    let Some(Picking::Layouts(list)) = &mut state.picker.open else {
        return vec![];
    };
    let place = list.place.clone();
    if action == Some(Action::OverlayClose) || either(key, "c", "c") {
        if list.stage == Stage::List {
            return close(&mut state.picker);
        }
        list.stage = Stage::List;
        return vec![];
    }
    match &mut list.stage {
        Stage::Delete(layout) => {
            if action == Some(Action::OverlayChoose) {
                let id = layout.id.clone();
                list.stage = Stage::List;
                return vec![Effect::Layout(Do::Delete { place, id })];
            }
        }
        Stage::Name {
            layout,
            source,
            error,
        } => {
            if key.ctrl
                && !key.shift
                && !key.meta
                && !key.alt
                && matches!(key.key.as_str(), "s" | "Enter")
            {
                if let Err(e) = layout.validate() {
                    *error = Some(e.into());
                    return vec![];
                }
                let save = Do::Save {
                    place: source.clone(),
                    layout: layout.clone(),
                };
                list.stage = Stage::List;
                return vec![Effect::Layout(save)];
            }
        }
        Stage::List => {
            let rows = rows(list, &state.hosts);
            let len = rows.len();
            let at = list.list.cursor.min(len.saturating_sub(1));
            let selected = rows.get(at).copied();
            match action {
                Some(Action::OverlayChoose) => return choose(state, at),
                Some(Action::OverlayDown) => list.list.step(1, len),
                Some(Action::OverlayUp) => list.list.step(-1, len),
                _ if either(key, "a", "n") => {
                    let source = worktree(
                        &state.hosts,
                        state.content.place.clone().unwrap_or_else(|| place.clone()),
                    );
                    let project = commands::project(&state.hosts, &place);
                    if source.environment != place.environment
                        || commands::project(&state.hosts, &source) != project
                    {
                        return vec![Effect::Notice(
                            "Open saved layouts in the current tab's project".into(),
                        )];
                    }
                    let Some(tab) = state.content.windows.current() else {
                        return vec![Effect::Notice("Open a terminal to save a layout".into())];
                    };
                    let terminals = tree::terminals(state.hosts.work(&source.environment));
                    let (body, skipped) = match content::capture(
                        tab,
                        &source,
                        terminals,
                        &state.content.terminal_signals,
                    ) {
                        Ok(saved) => saved,
                        Err(e) => return vec![Effect::Notice(e)],
                    };
                    let layout = LayoutTemplate {
                        id: SessionId::new().to_string(),
                        project,
                        label: String::new(),
                        body,
                    };
                    list.stage = Stage::Name {
                        source,
                        layout,
                        error: None,
                    };
                    if !skipped.is_empty() {
                        return vec![Effect::Notice(format!(
                            "Skipped commands: {}",
                            skipped.join(", ")
                        ))];
                    }
                }
                _ if either(key, "e", "e") => {
                    if let Some(layout) = selected {
                        list.stage = Stage::Name {
                            source: place,
                            layout: layout.clone(),
                            error: None,
                        }
                    }
                }
                _ if either(key, "d", "d") => {
                    if let Some(layout) = selected {
                        list.stage = Stage::Delete(layout.clone())
                    }
                }
                _ => {}
            }
        }
    }
    vec![]
}
