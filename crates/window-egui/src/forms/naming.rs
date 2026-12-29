//! Naming a new file or directory of a worktree. Drawn inline in the tree
//! when the tree shows its parent row, and as a fallback sheet otherwise.
use super::parts::{self, Weight};
use crate::{client::State, sidebar::Draw};
use eframe::egui::{self, Ui};
use tsumugi_core::{
    effect::Effect,
    msg::Msg,
    overlay::naming::{Kind, Naming},
    sidebar::Panel,
    state::ViewState,
};
use tsumugi_protocol::{Answer, Ask};

/// Whether the tree panel is showing the parent row so the naming field
/// sits inline below it.
pub(crate) fn inline_in_tree(view: &ViewState) -> bool {
    view.chrome.panels.layout.show_sidebar
        && view.sidebar.panel == Panel::Tree
        && view
            .overlays
            .naming
            .as_ref()
            .is_some_and(|n| view.tree.rows().contains(&n.under()))
}

#[derive(Default)]
pub struct Form {
    /// The directory whose field was given the keys.
    focused: Option<(std::path::PathBuf, Kind)>,
}

impl Form {
    pub fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>, editing: &mut bool) {
        let Some(naming) = draw.state.view.overlays.naming.clone() else {
            self.focused = None;
            return;
        };
        if inline_in_tree(&draw.state.view) {
            self.focused = None;
            return;
        }
        let focus = self.focused.as_ref() != Some(&(naming.dir.clone(), naming.kind));
        self.focused = Some((naming.dir.clone(), naming.kind));
        let (title, label) = match naming.kind {
            Kind::Directory => ("New directory", "New directory name"),
            Kind::File => ("New file", "New file name"),
        };
        let mut commit = None;
        let mut pressed = None;
        let closed = parts::Sheet::new("naming-sheet", title).width(420.).show(
            ctx,
            draw,
            |ui, draw| commit = field(ui, draw, editing, &naming, label, focus),
            |ui, draw| {
                let theme = draw.theme;
                let ready = !naming.text.trim().is_empty();
                if parts::button(ui, theme, Weight::Primary, "Make", ready) {
                    pressed = Some(true);
                }
                if parts::button(ui, theme, Weight::Plain, "Cancel", true) {
                    pressed = Some(false);
                }
            },
        );
        // A press elsewhere is no reason to make a file.
        if let Some(commit) = commit.or(pressed).or(closed.then_some(false)) {
            draw.out.push(Msg::NamingEnd { commit });
        }
    }
}

fn field(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    editing: &mut bool,
    naming: &Naming,
    label: &str,
    focus: bool,
) -> Option<bool> {
    let theme = draw.theme;
    parts::note(ui, theme, &format!("in {}", naming.dir.display()));
    let mut text = naming.text.clone();
    let response = parts::field(ui, theme, editing, label, &mut text, 1);
    parts::note(ui, theme, "A name, or a/path.");
    if focus {
        response.request_focus();
    }
    if text != naming.text {
        draw.out.push(Msg::NamingText(text));
    }
    let entered = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    entered.then_some(true)
}

/// Asks the host to make the entry named.
pub fn effect(state: &State, effect: Effect) -> Option<Effect> {
    match effect {
        Effect::MakeEntry {
            environment,
            worktree,
            path,
            dir,
        } if state.reaches(&environment) => {
            let ask = Ask::MakeEntry {
                path: path.clone(),
                dir,
            };
            let env = environment.clone();
            state.ask_in(&env, ask, move |answer| {
                vec![match answer {
                    Answer::Done => Msg::EntryMade {
                        environment,
                        worktree,
                        path,
                        dir,
                    },
                    Answer::Failed { text } => Msg::Notice(text),
                    answer => Msg::Notice(format!("the work host answered {answer:?}")),
                }]
            });
            None
        }
        other => Some(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tsumugi_core::tree::nav::{Heading, Item};
    use tsumugi_model::EnvironmentId;

    #[test]
    fn inline_in_tree_requires_visible_tree_panel_and_parent_row() {
        let mut view = ViewState::default();
        let env = EnvironmentId::new("local");
        let heading = Item::Heading(env.clone(), PathBuf::from("/r"), Heading::Files);
        view.overlays.naming = Naming::at(&heading, Kind::File);
        assert!(!inline_in_tree(&view));
        view.chrome.panels.layout.show_sidebar = false;
        assert!(!inline_in_tree(&view));
    }
}
