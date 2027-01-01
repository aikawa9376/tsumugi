use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use super::{Axis, ContentTab, Node};
use crate::content::{Directory, Tab, TerminalSignals};
use crate::tree::Place;
use tsumugi_model::{
    LayoutBody, TemplateAxis, TemplateNode, TemplatePane, TemplateTab, TerminalProgram,
    TerminalSession,
};

#[cfg(test)]
mod tests;

fn relative(root: &Path, path: &Path) -> Result<PathBuf, String> {
    if let Ok(relative) = path.strip_prefix(root)
        && !relative
            .components()
            .any(|p| matches!(p, Component::ParentDir))
    {
        return Ok(relative.to_owned());
    }
    Err(format!("{} is outside {}", path.display(), root.display()))
}

fn saved(node: &Node<Tab>, panes: &mut HashMap<u64, TemplatePane>) -> TemplateNode {
    match node {
        Node::Window(w) => TemplateNode::Pane(panes.remove(&w.id).expect("kept pane")),
        Node::Split(axis, parts) => TemplateNode::Split(
            match axis {
                Axis::Row => TemplateAxis::Row,
                Axis::Column => TemplateAxis::Column,
            },
            parts.iter().map(|(s, n)| (*s, saved(n, panes))).collect(),
        ),
    }
}

pub(crate) fn capture(
    tab: &ContentTab<Tab>,
    place: &Place,
    terminals: &[TerminalSession],
    signals: &TerminalSignals,
) -> Result<(LayoutBody, Vec<String>), String> {
    let mut panes = HashMap::new();
    let mut skipped = vec![];
    for w in tab.windows() {
        let Tab::Terminal(env, id) = &w.shows else {
            continue;
        };
        if *env != place.environment {
            return Err("Choose a tab on this work machine".into());
        }
        let t = terminals
            .iter()
            .find(|t| t.id == *id)
            .ok_or("Wait for the terminals to be listed")?;
        let script = if t.program == TerminalProgram::Command {
            let [shell, _, script] = t.command.as_slice() else {
                skipped.push(t.name.clone());
                continue;
            };
            if t.command != tsumugi_model::shell_line(shell, script) {
                skipped.push(t.name.clone());
                continue;
            }
            Some(script.clone())
        } else {
            None
        };
        let cwd = match signals.cwd(&w.shows) {
            // One that has left the worktree, or gone on to another machine, is
            // kept with the folder it started in.
            Some(Directory::Local(path) | Directory::Remote { path, .. })
                if Path::new(path).starts_with(&place.worktree) =>
            {
                Path::new(path)
            }
            _ => &t.cwd,
        };
        panes.insert(
            w.id,
            TemplatePane {
                // A number given to tell two shells apart means nothing in a layout.
                name: (t.name_given || t.program == TerminalProgram::Command)
                    .then(|| t.name.clone()),
                name_given: t.name_given,
                program: t.program,
                script,
                cwd: relative(&place.worktree, cwd)?,
                file: t
                    .file
                    .as_ref()
                    .map(|p| relative(&place.worktree, p))
                    .transpose()?,
            },
        );
    }
    if panes.is_empty() {
        return Err(if skipped.is_empty() {
            "This tab has no terminals to save".into()
        } else {
            format!("Cannot reproduce commands: {}", skipped.join(", "))
        });
    }
    let mut kept = tab.clone();
    for w in tab.windows() {
        if !panes.contains_key(&w.id) {
            kept.remove(w.id);
        }
    }
    let focus = kept
        .windows()
        .iter()
        .position(|w| w.id == kept.focus)
        .unwrap_or_default();
    let body = LayoutBody {
        version: 1,
        tabs: vec![TemplateTab {
            title: tab.title.clone(),
            root: saved(&kept.root, &mut panes),
            focus,
        }],
    };
    body.validate()?;
    Ok((body, skipped))
}

use super::Content;
use crate::content::worktrees::TabGroup;
use crate::state::ViewState;

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutBatch {
    pub place: Place,
    pub tab: TemplateTab,
    group: TabGroup,
    origin: Option<TabGroup>,
}

impl LayoutBatch {
    pub(crate) fn new(state: &ViewState, place: Place, tab: TemplateTab) -> Self {
        let layouts = &state.content.layouts;
        Self {
            group: layouts.group(&place),
            origin: layouts.shown_of.clone(),
            place,
            tab,
        }
    }

    pub fn starts(&self, state: &ViewState) -> Vec<TemplatePane> {
        starts(
            &self.tab,
            crate::tree::terminals(state.hosts.work(&self.place.environment)),
        )
    }

    pub(crate) fn finish(self, state: &mut ViewState, ids: &[Option<u128>]) {
        if ids.iter().all(Option::is_none) {
            return;
        }
        let view = &mut state.content;
        if view.layouts.shown_of != self.origin
            && view.layouts.shown_of.as_ref() != Some(&self.group)
        {
            view.layouts
                .away_for(self.group)
                .add_layout(&self.place, &self.tab, ids);
            return;
        }
        view.layouts.go_to(&mut view.windows, &self.group);
        view.windows.add_layout(&self.place, &self.tab, ids);
        view.place = Some(self.place);
        crate::floating::blur(state);
        crate::content::focus(&mut state.content, crate::content::Area::Console);
    }
}

fn starts(tab: &TemplateTab, terminals: &[TerminalSession]) -> Vec<TemplatePane> {
    let mut taken = terminals.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
    tab.root
        .panes()
        .into_iter()
        .cloned()
        .map(|mut p| {
            let base = p
                .name
                .take()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| tsumugi_model::base_name(p.program, &[]));
            let name = crate::content::fresh_name(
                &base,
                &taken.iter().map(String::as_str).collect::<Vec<_>>(),
            );
            taken.push(name.clone());
            p.name = Some(name);
            p
        })
        .collect()
}

impl Content<Tab> {
    fn add_layout(&mut self, place: &Place, tab: &TemplateTab, ids: &[Option<u128>]) {
        let mut answers = ids.iter().enumerate();
        let mut focus = None;
        let root = restore(&tab.root, &mut || {
            let (index, id) = answers.next()?;
            let window = self.window(Tab::Terminal(place.environment.clone(), (*id)?));
            if index == tab.focus {
                focus = Some(window.id)
            }
            Some(window)
        });
        let Some(root) = root else { return };
        self.insert_layout(root, focus, tab.title.clone());
    }
}

fn restore(
    node: &TemplateNode,
    next: &mut impl FnMut() -> Option<super::Window<Tab>>,
) -> Option<Node<Tab>> {
    match node {
        TemplateNode::Pane(_) => next().map(Node::Window),
        TemplateNode::Split(axis, parts) => {
            let axis = match axis {
                TemplateAxis::Row => Axis::Row,
                TemplateAxis::Column => Axis::Column,
            };
            let children = parts
                .iter()
                .filter_map(|(size, n)| Some((*size, restore(n, next)?)))
                .collect::<Vec<_>>();
            (!children.is_empty()).then(|| Node::Split(axis, children).normalized())
        }
    }
}
