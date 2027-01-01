use crate::{MAX_COMMAND, MAX_COMMAND_LABEL, TerminalProgram};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutTemplate {
    pub id: String,
    pub project: PathBuf,
    pub label: String,
    pub body: LayoutBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutBody {
    pub version: u32,
    pub tabs: Vec<TemplateTab>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplateTab {
    pub title: Option<String>,
    pub root: TemplateNode,
    pub focus: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TemplateNode {
    Pane(TemplatePane),
    Split(TemplateAxis, Vec<(f64, TemplateNode)>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TemplateAxis {
    Row,
    Column,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplatePane {
    pub program: TerminalProgram,
    pub cwd: PathBuf,
    pub file: Option<PathBuf>,
    pub script: Option<String>,
    pub name: Option<String>,
    /// The user gave the name, so it goes before the program's title.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub name_given: bool,
}

impl TemplatePane {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self
            .name
            .as_ref()
            .is_some_and(|n| n.len() > MAX_COMMAND_LABEL || n.contains(['\0', '\r', '\n']))
            || self.file.is_some() && self.program != TerminalProgram::Neovim
            || (self.program == TerminalProgram::Command) != self.script.is_some()
            || self
                .script
                .as_ref()
                .is_some_and(|s| s.trim().is_empty() || s.contains('\0') || s.len() > MAX_COMMAND)
        {
            return Err("Invalid layout program or name");
        }
        Ok(())
    }
}

impl TemplateNode {
    pub fn panes(&self) -> Vec<&TemplatePane> {
        fn visit<'a>(node: &'a TemplateNode, out: &mut Vec<&'a TemplatePane>) {
            match node {
                TemplateNode::Pane(p) => out.push(p),
                TemplateNode::Split(_, parts) => {
                    for (_, child) in parts {
                        visit(child, out)
                    }
                }
            }
        }
        let mut out = vec![];
        visit(self, &mut out);
        out
    }

    fn valid_shares(&self) -> bool {
        match self {
            Self::Pane(_) => true,
            Self::Split(_, parts) => {
                parts.len() >= 2
                    && parts.iter().all(|(s, n)| *s > 0.0 && n.valid_shares())
                    && (parts.iter().map(|p| p.0).sum::<f64>() - 1.0).abs() < 1e-6
            }
        }
    }
}

impl LayoutBody {
    pub fn validate(&self) -> Result<(), &'static str> {
        let [tab] = self.tabs.as_slice() else {
            return Err("A layout needs one tab");
        };
        if self.version != 1 || !tab.root.valid_shares() {
            return Err("Unsupported terminal layout");
        }
        if tab
            .title
            .as_ref()
            .is_some_and(|t| t.len() > MAX_COMMAND_LABEL || t.contains(['\n', '\r', '\0']))
        {
            return Err("Give the tab a shorter name");
        }
        let panes = tab.root.panes();
        if panes.len() > 16 || tab.focus >= panes.len() {
            return Err("A layout needs a focused pane and at most 16 panes");
        }
        for p in panes {
            p.validate()?;
        }
        let json = serde_json::to_string(self).map_err(|_| "Cannot encode this layout")?;
        if json.len() > MAX_COMMAND {
            return Err("A layout is at most 16384 bytes");
        }
        Ok(())
    }
}

impl LayoutTemplate {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.label.trim().is_empty()
            || self.label.len() > MAX_COMMAND_LABEL
            || self.label.contains(['\n', '\r', '\0'])
        {
            return Err("Give the layout a single-line name of at most 256 bytes");
        }
        self.body.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_template_round_trips_with_shares_focus_and_script() {
        let pane = TemplatePane {
            program: TerminalProgram::Command,
            script: Some("echo 'a b'\nls".into()),
            ..Default::default()
        };
        let mut body = LayoutBody {
            version: 1,
            tabs: vec![TemplateTab {
                title: None,
                focus: 1,
                root: TemplateNode::Split(
                    TemplateAxis::Row,
                    vec![
                        (0.3, TemplateNode::Pane(pane)),
                        (0.7, TemplateNode::Pane(Default::default())),
                    ],
                ),
            }],
        };
        assert!(body.validate().is_ok());
        let json = serde_json::to_string(&body).unwrap();
        assert_eq!(serde_json::from_str::<LayoutBody>(&json).unwrap(), body);
        body.tabs[0].focus = 2;
        assert!(body.validate().is_err());
        body.tabs[0].root = TemplateNode::Split(
            TemplateAxis::Row,
            vec![(1.0 / 17.0, TemplateNode::Pane(Default::default())); 17],
        );
        assert!(body.validate().is_err());
    }
}
