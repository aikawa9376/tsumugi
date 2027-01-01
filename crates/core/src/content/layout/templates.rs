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
            Some(Directory::Local(path) | Directory::Remote { path, .. }) => Path::new(path),
            None => &t.cwd,
        };
        panes.insert(
            w.id,
            TemplatePane {
                name: Some(t.name.clone()),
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
            title: None,
            root: saved(&kept.root, &mut panes),
            focus,
        }],
    };
    body.validate()?;
    Ok((body, skipped))
}
