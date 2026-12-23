//! Resolve the row once, before asking. A listing can change under the dialog.
use super::{Ask, ask};
use crate::{
    content::{self, Tab},
    effect::Effect,
    msg::Msg,
    state::ViewState,
    tree::{
        self,
        nav::{self, Heading, Item},
    },
    update::step,
};
use tsumugi_model::{EnvironmentId, TerminalProgram, TerminalSession};

fn may_end_without_asking(terminal: &TerminalSession, busy: Option<bool>) -> bool {
    match terminal.program {
        TerminalProgram::Shell => busy == Some(false),
        TerminalProgram::Command => !terminal.running(),
        TerminalProgram::Neovim => false,
    }
}

pub(super) fn end_terminal(
    state: &mut ViewState,
    environment: EnvironmentId,
    id: u128,
) -> Vec<Effect> {
    let row = Item::Terminal(environment.clone(), id);
    let mut effects = Vec::new();
    if state.content.focus == content::Area::Sidebar
        && let Some(current) = crate::sidebar::selected(state)
        && current.own() == &row
    {
        let above = nav::row_above(state.tree.rows(), &current);
        effects = step(state, Msg::TreeSelect(above));
    }
    effects.push(Effect::EndShell { environment, id });
    effects
}

pub(crate) fn ask_stop(state: &mut ViewState, selection: bool) -> Vec<Effect> {
    let target = if selection {
        let Some(row) = tree::close_target(state) else {
            return Vec::new();
        };
        match row.own() {
            Item::Heading(_, _, heading) | Item::Across(_, _, heading) => {
                let tabs = group(state, row.own(), *heading);
                if tabs.is_empty() {
                    return Vec::new();
                }
                return ask(state, Ask::EndAll(*heading, tabs));
            }
            Item::Pending(_, _, id) => return step(state, Msg::WorktreeDismiss(*id)),
            Item::Session(e, id) | Item::Waiting(e, id) => Tab::Session(e.clone(), id.clone()),
            Item::Terminal(e, id) => Tab::Terminal(e.clone(), *id),
            Item::Browser(..) | Item::GitHubItem(..) | Item::File { dir: false, .. } => {
                return step(state, Msg::Window(crate::actions::Action::CursorClose));
            }
            _ => return Vec::new(),
        }
    } else {
        let Some(tab) = state.content.active().cloned() else {
            return Vec::new();
        };
        tab
    };
    match target {
        Tab::Session(environment, id) => {
            let Some((_, session)) = state.hosts.session(&environment, &id) else {
                return Vec::new();
            };
            ask(state, Ask::Stop(environment, session.clone()))
        }
        Tab::Terminal(environment, id) => {
            let work = state.hosts.work(&environment);
            let terminal = tree::terminals(work).iter().find(|t| t.id == id);
            let busy = work
                .and_then(|w| w.tree.shell_busy.get(&tsumugi_model::daemon::hex(id)))
                .copied();
            if let Some(t) = terminal
                && may_end_without_asking(t, busy)
            {
                if t.program == TerminalProgram::Shell {
                    return vec![Effect::Host {
                        environment,
                        request: tsumugi_protocol::Request::EndIdleShell { id },
                    }];
                }
                return end_terminal(state, environment, id);
            }
            let question = match terminal {
                Some(t) if t.program == TerminalProgram::Neovim => Ask::EndNeovim(environment, id),
                _ => Ask::EndTerminal(
                    environment,
                    id,
                    terminal.map_or_else(|| "terminal".into(), |t| t.name.clone()),
                ),
            };
            ask(state, question)
        }
        Tab::Browser { .. }
        | Tab::Viewer(..)
        | Tab::Diff { .. }
        | Tab::GitHub { .. }
        | Tab::CheckLog { .. }
        | Tab::Drawn { .. } => {
            content::close_showing(&mut state.content, |t| t == &target, None);
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn group(state: &ViewState, row: &Item, heading: Heading) -> Vec<Tab> {
    let environment = row.environment();
    let work = state.hosts.work(environment);
    let listed = tree::listed(work);
    let includes = |path: &std::path::Path| match row {
        Item::Heading(_, dir, _) => dir == path,
        Item::Across(_, root, _) => listed.workspace_of(path).is_some_and(|ws| ws.root == *root),
        _ => false,
    };
    if heading == Heading::Browser {
        return state
            .content
            .pages()
            .into_iter()
            .filter(|(e, p)| e == environment && includes(&p.worktree))
            .map(|(environment, p)| Tab::Browser {
                environment,
                worktree: p.worktree,
                id: p.id,
            })
            .collect();
    }
    listed
        .worktrees()
        .filter(|w| includes(&w.worktree.path))
        .flat_map(|w| nav::under(environment, w, heading, &[]))
        .flat_map(|row| nav::stands_for(&row, &[]))
        .collect()
}
